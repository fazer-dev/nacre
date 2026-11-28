//! Every action Files can take, from the keyboard, the command bar and the menus.
use super::*;
use dialogs::Dialog;

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// Give the selected items one of Glass's icons.
    ChangeIcon,
    Print,
    Open,
    /// With this application, once.
    OpenWith(String),
    /// Choose any application, once / for good.
    OpenOther,
    AlwaysWith,
    OpenAsText,
    RunProgram(PathBuf),
    OpenInTab,
    OpenWindow,
    Terminal,
    Up,
    Back,
    Forward,
    Refresh,
    /// Go to the folder holding a search result.
    ShowInFolder,
    Cut,
    Copy,
    Paste,
    PasteInto(PathBuf),
    CopyPath,
    Duplicate,
    MakeLink,
    Rename,
    NewFolder,
    NewTextFile,
    NewScript,
    /// To the Trash (in the Trash: delete for good, after asking).
    Delete,
    DeleteForever,
    Restore,
    RestoreAll,
    EmptyTrash,
    Compress,
    ExtractHere,
    SelectAll,
    SelectNone,
    InvertSelection,
    SortBy(SortKey),
    SortDirection(bool),
    SetView(View),
    ToggleHidden,
    TogglePreview,
    NewTab,
    CloseTab,
    Undo,
    Properties,
    Pin(PathBuf),
    Unpin(PathBuf),
    OpenDrive(String),
    Unmount(String),
    Eject(String),
    /// Choose a Bluetooth device for the selected files, then send them.
    BluetoothMenu,
    SendTo(bluetooth::Target),
}

impl Files {
    /// The folder new things go into (none in the Trash or in search results).
    pub fn here(&self) -> Option<PathBuf> {
        (self.b().kind == Kind::Folder).then(|| self.b().dir.clone())
    }
    /// Do `cmd` with the current selection.
    pub fn run(&mut self, cmd: Cmd) {
        let sel = self.b().selection();
        let paths: Vec<PathBuf> = sel.iter().map(|e| e.path.clone()).collect();
        let in_trash = self.b().kind == Kind::Trash;
        match cmd {
            Cmd::Open => match sel.as_slice() {
                [] => {
                    let i = self.b().sel;
                    self.activate(i);
                }
                [_] => {
                    let i = self.b().visible().iter().position(|e| e.path == paths[0]).unwrap_or(0);
                    self.activate(i);
                }
                many if !in_trash => {
                    let (dirs, files): (Vec<&Entry>, Vec<&Entry>) = many.iter().partition(|e| e.is_dir);
                    for f in files.into_iter().take(20) {
                        self.open_file(&f.path);
                    }
                    let here = self.tab;
                    for d in dirs.into_iter().take(10) {
                        self.new_tab(d.path.clone());
                    }
                    self.tab = here;
                }
                _ => {}
            },
            Cmd::OpenWith(app) => {
                for p in paths.iter().take(20) {
                    self.run_with(&app, p);
                }
            }
            Cmd::OpenOther => self.choose_application(false),
            Cmd::AlwaysWith => self.choose_application(true),
            Cmd::OpenAsText => {
                let apps = self.apps.clone();
                let a = glass_ui::mime::Associations::load().default_for("text/plain", &apps, &glass_ui::mime::browser_id(&self.browser, &apps)).map(|a| a.id.clone());
                match (a, paths.first()) {
                    (Some(a), Some(p)) => self.run_with(&a, p),
                    _ => self.status = Some("No application can open text".into()),
                }
            }
            Cmd::RunProgram(p) => {
                let desktop = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("desktop"));
                let result = if desktop {
                    match std::fs::read_to_string(&p).ok().and_then(|t| glass_ui::apps::parse_desktop(&t)) {
                        Some(a) => (self.runner)(&glass_ui::apps::launch_argv(&a)),
                        None => Err("this launcher cannot be read".into()),
                    }
                } else {
                    // a program runs from its own folder
                    let dir = p.parent().map(Path::to_path_buf).unwrap_or_else(|| "/".into());
                    let argv = vec!["sh".to_string(), "-c".into(), "cd \"$1\" && exec \"$2\"".into(), "sh".into(), dir.display().to_string(), p.display().to_string()];
                    (self.runner)(&argv)
                };
                self.status = Some(match result {
                    Ok(()) => format!("Started {}", name(&p)),
                    Err(e) => format!("Could not run it: {e}"),
                });
            }
            Cmd::OpenInTab => {
                for e in sel.iter().filter(|e| e.is_dir).take(10) {
                    self.new_tab(e.path.clone());
                }
            }
            Cmd::OpenWindow => {
                let d = sel.first().filter(|e| e.is_dir && sel.len() == 1).map(|e| e.path.clone()).unwrap_or_else(|| self.b().dir.clone());
                self.new_windows.push(d);
            }
            Cmd::Terminal => {
                let dir = sel.first().filter(|e| e.is_dir && sel.len() == 1).map(|e| e.path.clone()).unwrap_or_else(|| self.b().dir.clone());
                let term = std::env::var("TERMINAL").ok().filter(|t| !t.is_empty()).or_else(|| ["kitty", "foot", "alacritty", "wezterm", "konsole", "gnome-terminal", "xterm"].iter().find(|t| glass_ui::apps::in_path(t)).map(|t| t.to_string()));
                self.status = Some(match term {
                    Some(t) => {
                        let argv = vec!["sh".to_string(), "-c".into(), "cd \"$1\" && exec \"$2\"".into(), "sh".into(), dir.display().to_string(), t];
                        match (self.runner)(&argv) {
                            Ok(()) => format!("Opened a terminal in {}", name(&dir)),
                            Err(e) => format!("Could not open a terminal: {e}"),
                        }
                    }
                    None => "No terminal is installed".into(),
                });
            }
            Cmd::Up => {
                let t = self.t_mut();
                t.stop_search();
                t.b.up();
                t.scroll = 0.0;
                self.after_move();
                self.ensure_visible();
            }
            Cmd::Back => {
                let t = self.t_mut();
                t.stop_search();
                t.b.back();
                t.scroll = 0.0;
                self.after_move();
            }
            Cmd::Forward => {
                let t = self.t_mut();
                t.stop_search();
                t.b.forward();
                t.scroll = 0.0;
                self.after_move();
            }
            Cmd::Refresh => {
                if let Kind::Search(q) = self.b().kind.clone() {
                    let d = self.b().dir.clone();
                    self.navigate(d);
                    self.start_search(&q);
                } else {
                    self.b_mut().reload();
                }
                self.thumbs.clear();
                self.thumbs_pending = 0;
                self.preview_text = None;
            }
            Cmd::ShowInFolder => {
                if let Some(p) = paths.first().cloned() {
                    self.reveal(std::slice::from_ref(&p));
                }
            }
            Cmd::Cut | Cmd::Copy => {
                if paths.is_empty() || (in_trash && cmd == Cmd::Copy) {
                    return;
                }
                let f = clip::Files { paths: paths.clone(), cut: cmd == Cmd::Cut };
                match self.clipboard.set(&f) {
                    Ok(()) => {
                        glass_ui::sound::cue(glass_ui::sound::Sfx::Copy);
                        self.status = Some(format!("{} {}", if f.cut { "Cut" } else { "Copied" }, ops::count(f.paths.len())));
                        self.clip = Some(f);
                    }
                    Err(e) => self.status = Some(e),
                }
            }
            Cmd::Paste => {
                if let Some(d) = self.here() {
                    self.paste(d);
                } else {
                    self.status = Some("Paste into a folder".into());
                }
            }
            Cmd::PasteInto(d) => self.paste(d),
            Cmd::CopyPath => {
                let list = if paths.is_empty() { vec![self.b().dir.clone()] } else { paths };
                let text = list.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
                self.status = Some(match self.clipboard.set_text(&text) {
                    Ok(()) => "Copied the path".into(),
                    Err(e) => e,
                });
                self.clip = None;
            }
            Cmd::Duplicate => {
                if let (Some(d), false) = (self.here(), paths.is_empty()) {
                    let dest = d.clone();
                    self.start_job("Duplicating".into(), Some(d), true, move |o| ops::copy(&paths, &dest, o));
                }
            }
            Cmd::MakeLink => {
                if let Some(d) = self.here() {
                    let mut made = vec![];
                    for p in &paths {
                        match ops::link(p, &d) {
                            Ok(l) => made.push(l),
                            Err(e) => self.status = Some(e),
                        }
                    }
                    self.finish_change(ops::Done::Created(made.clone()), &made);
                }
            }
            Cmd::Rename => match sel.as_slice() {
                _ if in_trash => self.status = Some("Restore a file to rename it".into()),
                [e] => self.dialog = Some(Dialog::rename(e)),
                [_, ..] => self.dialog = Some(Dialog::rename_many(paths)),
                [] => {}
            },
            Cmd::NewFolder => {
                if self.here().is_some() {
                    self.dialog = Some(Dialog::new_folder());
                }
            }
            Cmd::NewTextFile => {
                if self.here().is_some() {
                    self.dialog = Some(Dialog::new_file("New text file.txt", false));
                }
            }
            Cmd::NewScript => {
                if self.here().is_some() {
                    self.dialog = Some(Dialog::new_file("New script.sh", true));
                }
            }
            Cmd::Delete => {
                if paths.is_empty() {
                } else if in_trash {
                    self.run(Cmd::DeleteForever);
                } else {
                    self.dialog = Some(Dialog::confirm_trash(&sel));
                }
            }
            Cmd::DeleteForever => {
                if !paths.is_empty() {
                    self.dialog = Some(Dialog::confirm_delete(&sel, in_trash));
                }
            }
            Cmd::Restore => {
                let items: Vec<trash::Item> = sel.iter().filter_map(|e| e.trashed.clone()).collect();
                self.restore_items(items);
            }
            Cmd::RestoreAll => {
                let items = trash::list();
                self.restore_items(items);
            }
            Cmd::EmptyTrash => {
                let n = trash::list().len();
                if n == 0 {
                    self.status = Some("The Trash is already empty".into());
                } else {
                    self.dialog = Some(Dialog::confirm_empty(n));
                }
            }
            Cmd::Compress => {
                if !paths.is_empty() && !in_trash {
                    if paths.iter().any(|p| p.parent() != paths[0].parent()) {
                        self.status = Some("Choose files from one folder to compress".into());
                    } else {
                        self.dialog = Some(Dialog::compress(&sel));
                    }
                }
            }
            Cmd::ExtractHere => {
                let archives: Vec<PathBuf> = if sel.is_empty() { self.b().cursor().map(|e| e.path.clone()).into_iter().collect() } else { paths };
                for a in archives.into_iter().filter(|p| archive::is_archive(p)) {
                    // a search result unpacks next to itself
                    let Some(dest) = self.here().or_else(|| a.parent().map(Path::to_path_buf)) else { continue };
                    self.extract(a, dest, None);
                }
            }
            Cmd::SelectAll => self.b_mut().select_all(),
            Cmd::SelectNone => self.b_mut().select_none(),
            Cmd::InvertSelection => {
                let b = self.b_mut();
                let all: std::collections::BTreeSet<PathBuf> = b.visible().iter().map(|e| e.path.clone()).collect();
                b.selected = all.difference(&b.selected).cloned().collect();
            }
            Cmd::SortBy(key) => {
                let mut s = self.b().sort;
                if s.key == key {
                    s.descending = !s.descending;
                } else {
                    // names go A to Z; sizes and dates biggest and newest first
                    s = Sort { key, descending: matches!(key, SortKey::Size | SortKey::Modified) };
                }
                for t in self.tabs.iter_mut() {
                    t.b.set_sort(s);
                }
                self.ensure_visible();
            }
            Cmd::SortDirection(descending) => {
                let s = Sort { descending, ..self.b().sort };
                for t in self.tabs.iter_mut() {
                    t.b.set_sort(s);
                }
            }
            Cmd::SetView(v) => {
                self.view = v;
                for t in self.tabs.iter_mut() {
                    t.scroll = 0.0;
                }
                self.ensure_visible();
            }
            Cmd::ToggleHidden => {
                let on = !self.b().show_hidden;
                for t in self.tabs.iter_mut() {
                    t.b.show_hidden = on;
                    t.b.reload();
                }
                self.clamp_scroll();
            }
            Cmd::TogglePreview => {
                self.preview = !self.preview;
                if self.preview && self.w < 860.0 {
                    self.status = Some("Widen the window to see the preview".into());
                }
            }
            Cmd::NewTab => {
                let d = if self.b().kind == Kind::Folder { self.b().dir.clone() } else { self.home.clone() };
                self.new_tab(d);
            }
            Cmd::CloseTab => self.close_tab(self.tab),
            Cmd::Undo => match self.undo.pop() {
                None => self.status = Some("Nothing to undo".into()),
                Some(done) => {
                    let result = ops::undo(&done, &mut ops::Fixed(ops::Resolve::Skip));
                    self.reload_all();
                    self.status = Some(match result {
                        Ok(m) => format!("Undone: {}", m.to_lowercase()),
                        Err(e) => format!("Could not undo: {e}"),
                    });
                }
            },
            Cmd::ChangeIcon => {
                if let Some(first) = sel.first() {
                    let current = glass_ui::glyphs::chosen(&first.path.display().to_string());
                    self.dialog = Some(Dialog::Icon { folder: first.is_dir, paths: sel.iter().map(|e| e.path.clone()).collect(), current });
                }
            }
            Cmd::Print => {
                for file in sel.iter().filter(|e| !e.is_dir).take(1) {
                    let argv = [glass_ui::beside_program("glass-print"), file.path.display().to_string()];
                    if let Err(e) = std::process::Command::new(&argv[0]).arg(&argv[1]).spawn() {
                        self.status = Some(format!("Could not open the print window: {e}"));
                    }
                }
            }
            Cmd::Properties => {
                let targets: Vec<Entry> = if sel.is_empty() { model::entry(self.b().dir.clone(), name(&self.b().dir)).into_iter().collect() } else { sel };
                if !targets.is_empty() {
                    self.dialog = Some(Dialog::properties(targets, self));
                }
            }
            Cmd::Pin(p) => self.pin(p),
            Cmd::Unpin(p) => self.unpin(&p),
            Cmd::OpenDrive(d) => self.open_drive(&d, false),
            Cmd::Unmount(dev) | Cmd::Eject(dev) => self.remove_drive(&dev),
            Cmd::BluetoothMenu => match bluetooth::targets() {
                Ok(t) if t.is_empty() => self.status = Some("Pair a phone or computer first (Settings › Bluetooth)".into()),
                Ok(t) => {
                    let items = t.into_iter().map(|t| menu::item(format!("Send to {}", t.name), Cmd::SendTo(t), "")).collect();
                    let (x, y) = (self.mx.max(0.0), self.my.max(0.0));
                    self.show_menu(items, x, y);
                }
                Err(e) => self.status = Some(e),
            },
            Cmd::SendTo(target) => {
                let files: Vec<PathBuf> = sel.iter().filter(|e| !e.is_dir).map(|e| e.path.clone()).collect();
                if !files.is_empty() {
                    self.start_job(format!("Sending {} to {}", ops::count(files.len()), target.name), None, false, move |o| bluetooth::send(&files, &target, o));
                }
            }
        }
        self.clamp_scroll();
    }

    pub fn paste(&mut self, dest: PathBuf) {
        let Some(f) = self.clipboard.get() else {
            self.status = Some("Nothing to paste".into());
            return;
        };
        if f.cut {
            // a cut is pasted once
            let _ = self.clipboard.set_text("");
            self.clip = None;
            self.transfer(f.paths, dest, true);
        } else {
            self.transfer(f.paths, dest, false);
        }
    }
    /// Copy or move `paths` into `dest` in the background.
    pub fn transfer(&mut self, paths: Vec<PathBuf>, dest: PathBuf, moving: bool) {
        if paths.is_empty() {
            return;
        }
        let title = format!("{} {} to {}", if moving { "Moving" } else { "Copying" }, ops::count(paths.len()), name(&dest));
        let d = dest.clone();
        self.start_job(title, Some(dest), true, move |o| if moving { ops::move_to(&paths, &d, o) } else { ops::copy(&paths, &d, o) });
    }
    pub fn trash_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let title = format!("Moving {} to the Trash", ops::count(paths.len()));
        self.start_job(title, None, true, move |o| trash::trash(&paths, o));
    }
    pub(crate) fn restore_items(&mut self, items: Vec<trash::Item>) {
        if items.is_empty() {
            return;
        }
        let title = format!("Restoring {}", ops::count(items.len()));
        self.start_job(title, None, false, move |o| {
            let back: Vec<(PathBuf, PathBuf)> = items.iter().map(|i| (i.path(), i.original.clone())).collect();
            let r = trash::restore(&items, o);
            (ops::Done::Moved(back), r)
        });
    }
    pub(crate) fn delete_forever(&mut self, entries: Vec<Entry>) {
        let items: Vec<trash::Item> = entries.iter().filter_map(|e| e.trashed.clone()).collect();
        let paths: Vec<PathBuf> = entries.iter().filter(|e| e.trashed.is_none()).map(|e| e.path.clone()).collect();
        let title = format!("Deleting {}", ops::count(entries.len()));
        self.start_job(title, None, false, move |o| {
            let mut r = trash::purge(&items, o);
            if !paths.is_empty() {
                let (_, more) = ops::delete(&paths, o);
                r.errors.extend(more.errors);
            }
            (ops::Done::Nothing, r)
        });
    }
    pub fn extract(&mut self, a: PathBuf, dest: PathBuf, password: Option<String>) {
        let title = format!("Unpacking {}", name(&a));
        let (ar, d) = (a.clone(), dest.clone());
        self.start_job(title, Some(dest.clone()), true, move |o| match archive::extract(&ar, &d, password.as_deref(), o) {
            Ok(r) => r,
            Err(archive::Fail::NeedsPassword) => (ops::Done::Nothing, ops::Report { needs_password: Some(ar.clone()), ..Default::default() }),
            Err(archive::Fail::Other(e)) => (ops::Done::Nothing, ops::Report { errors: vec![format!("{}: {e}", name(&ar))], ..Default::default() }),
        });
        if let Some(j) = self.jobs.last_mut() {
            j.archive = Some((a, dest));
        }
    }
    pub(crate) fn start_job(&mut self, title: String, dest: Option<PathBuf>, undoable: bool, work: impl FnOnce(&mut dyn ops::Observer) -> (ops::Done, ops::Report) + Send + 'static) {
        let job = ops::Job::start(title, work);
        self.jobs.push(Running { job, dest, undoable, archive: None, started: Instant::now() });
    }
    pub(crate) fn reload_all(&mut self) {
        for t in self.tabs.iter_mut() {
            t.b.reload();
            t.stamp = modified(&t.b.dir);
        }
        self.thumbs.retain(|p, v| v.is_some() && p.exists());
        self.thumbs_pending = 0;
        self.clamp_scroll();
    }
    /// After something changed the disk: reload, remember for Undo and select what appeared.
    pub(crate) fn finish_change(&mut self, done: ops::Done, show: &[PathBuf]) {
        let empty = match &done {
            ops::Done::Created(v) => v.is_empty(),
            ops::Done::Moved(v) => v.is_empty(),
            ops::Done::Trashed(v) => v.is_empty(),
            ops::Done::Nothing => true,
        };
        if !empty {
            self.undo.push(done);
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
        }
        self.reload_all();
        if !show.is_empty() {
            let list = show.to_vec();
            self.b_mut().select_paths(&list);
            self.ensure_visible();
        }
    }
    /// Questions and results of background operations.
    pub(crate) fn poll_jobs(&mut self) -> bool {
        let mut changed = false;
        let mut k = 0;
        while k < self.jobs.len() {
            let (question, finished) = {
                let mut s = self.jobs[k].job.shared.0.lock().unwrap();
                (s.question.clone(), s.finished.take())
            };
            if let Some((source, target)) = question {
                if self.dialog.is_none() {
                    self.dialog = Some(Dialog::conflict(self.jobs[k].job.clone(), source, target));
                }
            }
            changed = true; // progress moves
            let Some((done, report)) = finished else {
                k += 1;
                continue;
            };
            let j = self.jobs.remove(k);
            if let Some(a) = &report.needs_password {
                let dest = j.archive.as_ref().map(|x| x.1.clone()).or(j.dest.clone()).unwrap_or_default();
                // asking again means the last one was wrong
                self.dialog = Some(Dialog::password(a.clone(), dest, j.job.title.ends_with('\u{200b}')));
                continue;
            }
            let results: Vec<PathBuf> = match &done {
                ops::Done::Created(v) => v.clone(),
                ops::Done::Moved(v) => v.iter().map(|(_, to)| to.clone()).collect(),
                _ => vec![],
            };
            let n = match &done {
                ops::Done::Created(v) => v.len(),
                ops::Done::Moved(v) => v.len(),
                ops::Done::Trashed(v) => v.len(),
                ops::Done::Nothing => 0,
            };
            {
                use glass_ui::sound::{Sfx, cue};
                if !report.errors.is_empty() {
                    cue(Sfx::Error);
                } else if !report.cancelled {
                    cue(if matches!(done, ops::Done::Trashed(_)) || j.job.title.starts_with("Deleting") { Sfx::Trash } else if j.started.elapsed().as_secs() >= 2 { Sfx::Success } else { Sfx::Drop });
                }
            }
            let show: Vec<PathBuf> = if j.dest.as_ref() == Some(&self.b().dir) && self.b().kind == Kind::Folder { results } else { vec![] };
            self.finish_change(if j.undoable { done } else { ops::Done::Nothing }, &show);
            self.status = Some(if let Some(first) = report.errors.first() {
                if report.errors.len() > 1 { format!("{first} (and {} more problems)", report.errors.len() - 1) } else { first.clone() }
            } else if report.cancelled {
                "Stopped".into()
            } else {
                let what = j.job.title.trim_end_matches('\u{200b}');
                let past = [("Moving", "Moved"), ("Copying", "Copied"), ("Duplicating", "Duplicated"), ("Restoring", "Restored"), ("Deleting", "Deleted"), ("Unpacking", "Unpacked"), ("Compressing", "Compressed"), ("Sending", "Sent")].iter().find_map(|(a, b)| what.strip_prefix(a).map(|rest| format!("{b}{rest}"))).unwrap_or_else(|| format!("{n} done"));
                if report.skipped > 0 { format!("{past} ({} skipped)", report.skipped) } else if j.undoable && n > 0 { format!("{past} · Ctrl+Z undoes") } else { past }
            });
        }
        changed
    }
}

fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}
