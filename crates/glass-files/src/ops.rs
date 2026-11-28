//! File operations: copy, move, delete, rename, new folders and files, with progress, cancelling, conflict questions
//! and undo. Nothing is ever overwritten without an answer saying so; a move between disks removes the source only after
//! its copy succeeded; symbolic links are handled as links (never followed into deletion).
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// What to do when something with the same name is already there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resolve {
    Replace,
    Skip,
    /// Keep the old one; the new one gets a number.
    KeepBoth,
    /// Merge folder contents (only offered for folder over folder).
    Merge,
    Cancel,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub choice: Resolve,
    /// Use the same answer for every further conflict of this operation.
    pub all: bool,
}

/// How an operation talks to whoever started it.
pub trait Observer {
    fn conflict(&mut self, source: &Path, target: &Path) -> Answer;
    fn progress(&mut self, p: &Progress);
    fn cancelled(&self) -> bool;
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub done_items: u64,
    pub total_items: u64,
    pub current: String,
}

/// What an operation did, enough to undo it.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    /// Files and folders that did not exist before.
    Created(Vec<PathBuf>),
    /// (from, to) pairs.
    Moved(Vec<(PathBuf, PathBuf)>),
    /// Trash entries (see `trash`).
    Trashed(Vec<crate::trash::Item>),
    /// Cannot be undone (permanent deletion).
    Nothing,
}

#[derive(Debug, Default)]
pub struct Report {
    pub errors: Vec<String>,
    pub skipped: u64,
    pub cancelled: bool,
    /// An archive that needs a password before it can be unpacked.
    pub needs_password: Option<PathBuf>,
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}
pub fn describe(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "permission denied".into(),
        std::io::ErrorKind::NotFound => "no longer exists".into(),
        std::io::ErrorKind::StorageFull => "the disk is full".into(),
        std::io::ErrorKind::ReadOnlyFilesystem => "the disk is read-only".into(),
        _ => e.to_string(),
    }
}

/// `dir/name`, or `dir/name (2).ext`, `(3)`... : the first one that does not exist.
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !exists(&first) {
        return first;
    }
    // split off the extension (".tar.gz" stays together; a leading dot is not an extension)
    let lower = name.to_lowercase();
    let ext_at = [".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2"].iter().find(|e| lower.ends_with(*e)).map(|e| name.len() - e.len()).or_else(|| name.rfind('.').filter(|&i| i > 0));
    let (stem, ext) = match ext_at {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    // "name (2)" copied again becomes "name (3)", not "name (2) (2)"
    let (stem, start) = match stem.rfind(" (").filter(|_| stem.ends_with(')')) {
        Some(i) => match stem[i + 2..stem.len() - 1].parse::<u32>() {
            Ok(n) => (&stem[..i], n + 1),
            Err(_) => (stem, 2),
        },
        None => (stem, 2),
    };
    (start..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !exists(p)).expect("some number is free")
}
/// Is there anything at `p` (a broken link counts)?
pub fn exists(p: &Path) -> bool {
    p.symlink_metadata().is_ok()
}

/// Bytes and items under the paths (links count as themselves).
pub fn measure(paths: &[PathBuf], cancel: &dyn Fn() -> bool) -> (u64, u64) {
    let (mut bytes, mut items) = (0, 0);
    let mut queue: VecDeque<PathBuf> = paths.iter().cloned().collect();
    while let Some(p) = queue.pop_front() {
        if cancel() {
            break;
        }
        let Ok(m) = p.symlink_metadata() else { continue };
        items += 1;
        if m.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&p) {
                queue.extend(rd.flatten().map(|e| e.path()));
            }
        } else {
            bytes += m.len();
        }
    }
    (bytes, items)
}

/// A name that may be given to a file.
pub fn valid_name(n: &str) -> Result<(), &'static str> {
    if n.is_empty() {
        Err("The name cannot be empty")
    } else if n == "." || n == ".." {
        Err("That name is reserved")
    } else if n.contains('/') {
        Err("Names cannot contain /")
    } else if n.len() > 255 {
        Err("That name is too long")
    } else if n.contains('\0') {
        Err("That name has a character that is not allowed")
    } else {
        Ok(())
    }
}

pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    valid_name(new_name)?;
    let to = path.parent().ok_or("This cannot be renamed")?.join(new_name);
    if to == path {
        return Ok(to);
    }
    // a change of case only is fine on case-insensitive disks: the "existing" file is itself
    let same = exists(&to) && std::fs::symlink_metadata(&to).ok().map(|m| (m.dev(), m.ino())) == std::fs::symlink_metadata(path).ok().map(|m| (m.dev(), m.ino()));
    if exists(&to) && !same {
        return Err(format!("\"{new_name}\" already exists here"));
    }
    std::fs::rename(path, &to).map_err(|e| format!("Could not rename: {}", describe(&e)))?;
    glass_ui::glyphs::moved(path, &to);
    Ok(to)
}
pub fn new_folder(dir: &Path, name: &str) -> Result<PathBuf, String> {
    valid_name(name)?;
    let p = free_name(dir, name);
    std::fs::create_dir(&p).map_err(|e| format!("Could not create the folder: {}", describe(&e)))?;
    Ok(p)
}
pub fn new_file(dir: &Path, name: &str, contents: &[u8]) -> Result<PathBuf, String> {
    valid_name(name)?;
    let p = free_name(dir, name);
    std::fs::OpenOptions::new().write(true).create_new(true).open(&p).and_then(|mut f| f.write_all(contents)).map_err(|e| format!("Could not create the file: {}", describe(&e)))?;
    Ok(p)
}
/// A symbolic link to `target` in `dir`.
pub fn link(target: &Path, dir: &Path) -> Result<PathBuf, String> {
    let p = free_name(dir, &format!("Link to {}", name_of(target)));
    std::os::unix::fs::symlink(target, &p).map_err(|e| format!("Could not create the link: {}", describe(&e)))?;
    Ok(p)
}
pub fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o7777)).map_err(|e| format!("Could not change permissions: {}", describe(&e)))
}

/// Give folders and everything inside them the permissions of `mode`: folders can be entered wherever they can be
/// read; files keep being (or not being) programs. Links are left alone. Inside first, so nothing locks itself out.
pub fn set_mode_tree(roots: &[PathBuf], mode: u32, obs: &mut dyn Observer) -> Report {
    use std::os::unix::fs::PermissionsExt;
    let mut report = Report::default();
    let mut progress = Progress::default();
    let enter = (mode & 0o444) >> 2;
    let mut stack: Vec<(PathBuf, bool)> = roots.iter().map(|p| (p.clone(), false)).collect();
    while let Some((path, ready)) = stack.pop() {
        if obs.cancelled() {
            report.cancelled = true;
            break;
        }
        let Ok(m) = path.symlink_metadata() else { continue };
        if m.file_type().is_symlink() {
            continue;
        }
        let old = m.permissions().mode() & 0o7777;
        if m.is_dir() && !ready {
            // make sure it can be looked into while it is walked
            if old & 0o500 != 0o500 {
                let _ = set_mode(&path, old | 0o500);
            }
            match std::fs::read_dir(&path) {
                Ok(entries) => {
                    stack.push((path.clone(), true));
                    stack.extend(entries.filter_map(Result::ok).map(|e| (e.path(), false)));
                    continue;
                }
                Err(e) => report.errors.push(format!("{}: {}", name_of(&path), describe(&e))),
            }
        }
        let new = if m.is_dir() { (mode & 0o777) | enter | (old & 0o7000) } else { (mode & 0o666) | if old & 0o111 != 0 { enter } else { 0 } | (old & 0o7000) };
        if let Err(e) = set_mode(&path, new) {
            report.errors.push(format!("{}: {e}", name_of(&path)));
        }
        progress.current = name_of(&path);
        obs.progress(&progress);
    }
    report
}

struct Run<'a> {
    obs: &'a mut dyn Observer,
    progress: Progress,
    report: Report,
    sticky: Option<Resolve>,
}
impl Run<'_> {
    fn stop(&mut self) -> bool {
        if self.obs.cancelled() {
            self.report.cancelled = true;
        }
        self.report.cancelled
    }
    fn tick(&mut self, current: &Path) {
        self.progress.current = name_of(current);
        self.obs.progress(&self.progress);
    }
    fn fail(&mut self, p: &Path, what: impl std::fmt::Display) {
        self.report.errors.push(format!("{}: {what}", name_of(p)));
    }
    /// Decide where `source` goes when `target` exists. None: leave it alone.
    fn settle(&mut self, source: &Path, target: PathBuf) -> Option<(PathBuf, bool)> {
        if !exists(&target) {
            return Some((target, false));
        }
        let both_dirs = source.symlink_metadata().is_ok_and(|m| m.is_dir()) && target.symlink_metadata().is_ok_and(|m| m.is_dir());
        let mut choice = match self.sticky {
            Some(c) => c,
            None => {
                let a = self.obs.conflict(source, &target);
                if a.all {
                    self.sticky = Some(a.choice);
                }
                a.choice
            }
        };
        // "replace" of a folder by a folder means merging them, never deleting the old folder wholesale
        if both_dirs && choice == Resolve::Replace {
            choice = Resolve::Merge;
        }
        match choice {
            Resolve::Skip => {
                self.report.skipped += 1;
                None
            }
            Resolve::Cancel => {
                self.report.cancelled = true;
                None
            }
            Resolve::KeepBoth => Some((free_name(target.parent()?, &name_of(&target)), false)),
            Resolve::Merge if both_dirs => Some((target, true)),
            Resolve::Merge => {
                self.report.skipped += 1;
                None
            }
            Resolve::Replace => {
                // a file never silently replaces a folder with things in it
                if target.symlink_metadata().is_ok_and(|m| m.is_dir()) && std::fs::read_dir(&target).is_ok_and(|mut d| d.next().is_some()) {
                    self.fail(source, "a folder with files in it has that name; choose Keep both");
                    return None;
                }
                Some((target, true))
            }
        }
    }

    /// Copy one item (recursively). Returns true when all of it arrived.
    fn copy(&mut self, from: &Path, to: &Path, replace: bool) -> bool {
        if self.stop() {
            return false;
        }
        self.tick(from);
        let meta = match from.symlink_metadata() {
            Ok(m) => m,
            Err(e) => {
                self.fail(from, describe(&e));
                return false;
            }
        };
        self.progress.done_items += 1;
        if meta.is_dir() {
            if !to.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                if replace {
                    let _ = std::fs::remove_file(to);
                }
                if let Err(e) = std::fs::create_dir(to) {
                    self.fail(from, describe(&e));
                    return false;
                }
            }
            let mut all = true;
            let entries: Vec<PathBuf> = match std::fs::read_dir(from) {
                Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
                Err(e) => {
                    self.fail(from, describe(&e));
                    return false;
                }
            };
            for child in entries {
                let target = to.join(child.file_name().unwrap_or_default());
                match self.settle(&child, target) {
                    Some((t, r)) => all &= self.copy(&child, &t, r),
                    None => all = false,
                }
                if self.report.cancelled {
                    return false;
                }
            }
            // the folder's own permissions and time, after its contents were written
            let _ = std::fs::set_permissions(to, meta.permissions());
            keep_times(&meta, to);
            all
        } else if meta.file_type().is_symlink() {
            let target = match std::fs::read_link(from) {
                Ok(t) => t,
                Err(e) => {
                    self.fail(from, describe(&e));
                    return false;
                }
            };
            if replace {
                let _ = std::fs::remove_file(to).or_else(|_| std::fs::remove_dir(to));
            }
            match std::os::unix::fs::symlink(target, to) {
                Ok(()) => true,
                Err(e) => {
                    self.fail(from, describe(&e));
                    false
                }
            }
        } else if meta.is_file() {
            self.copy_file(from, to, replace, &meta)
        } else {
            self.fail(from, "special files (devices, sockets) are not copied");
            false
        }
    }
    /// Copy into a temporary name next to the target, then move it into place: a cancelled or failed copy leaves no
    /// half-written file, and a replaced file stays intact until its replacement is complete.
    fn copy_file(&mut self, from: &Path, to: &Path, replace: bool, meta: &std::fs::Metadata) -> bool {
        let Some(dir) = to.parent() else { return false };
        let temp = free_name(dir, &format!(".{}.glass-part", name_of(to).chars().take(100).collect::<String>()));
        let result = (|| -> std::io::Result<bool> {
            let mut src = std::fs::File::open(from)?;
            let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
            let mut buf = vec![0u8; 1 << 20];
            let mut since = std::time::Instant::now();
            loop {
                if self.stop() {
                    return Ok(false);
                }
                let n = src.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                dst.write_all(&buf[..n])?;
                self.progress.done_bytes += n as u64;
                if since.elapsed().as_millis() > 100 {
                    since = std::time::Instant::now();
                    self.tick(from);
                }
            }
            dst.set_permissions(meta.permissions())?;
            if let Ok(t) = meta.modified() {
                dst.set_modified(t)?;
            }
            Ok(true)
        })();
        match result {
            Ok(true) => {
                if replace && to.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                    let _ = std::fs::remove_dir(to);
                }
                // renaming over an existing file is atomic
                if !replace && exists(to) {
                    let _ = std::fs::remove_file(&temp);
                    self.fail(from, "something with that name appeared meanwhile");
                    return false;
                }
                match std::fs::rename(&temp, to) {
                    Ok(()) => true,
                    Err(e) => {
                        let _ = std::fs::remove_file(&temp);
                        self.fail(from, describe(&e));
                        false
                    }
                }
            }
            Ok(false) => {
                let _ = std::fs::remove_file(&temp);
                false
            }
            Err(e) => {
                let _ = std::fs::remove_file(&temp);
                self.fail(from, describe(&e));
                false
            }
        }
    }
    fn remove(&mut self, p: &Path) -> bool {
        if self.stop() {
            return false;
        }
        let Ok(meta) = p.symlink_metadata() else { return true };
        if meta.is_dir() {
            let mut all = true;
            match std::fs::read_dir(p) {
                Ok(rd) => {
                    for e in rd.flatten() {
                        all &= self.remove(&e.path());
                    }
                }
                Err(e) => {
                    self.fail(p, describe(&e));
                    return false;
                }
            }
            if !all {
                return false;
            }
        }
        self.progress.done_items += 1;
        self.tick(p);
        let r = if meta.is_dir() { std::fs::remove_dir(p) } else { std::fs::remove_file(p) };
        match r {
            Ok(()) => true,
            Err(e) => {
                self.fail(p, describe(&e));
                false
            }
        }
    }
}

fn keep_times(meta: &std::fs::Metadata, to: &Path) {
    if let (Ok(f), Ok(t)) = (std::fs::File::open(to), meta.modified()) {
        let _ = f.set_modified(t);
    }
}

/// Is `dir` the source itself or inside it (copying a folder into itself would never end)?
fn inside(dir: &Path, source: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    real(dir).starts_with(real(source))
}

/// Copy `sources` into the folder `dest`.
pub fn copy(sources: &[PathBuf], dest: &Path, obs: &mut dyn Observer) -> (Done, Report) {
    transfer(sources, dest, false, obs)
}
/// Move `sources` into the folder `dest`.
pub fn move_to(sources: &[PathBuf], dest: &Path, obs: &mut dyn Observer) -> (Done, Report) {
    transfer(sources, dest, true, obs)
}
fn transfer(sources: &[PathBuf], dest: &Path, moving: bool, obs: &mut dyn Observer) -> (Done, Report) {
    let (total_bytes, total_items) = measure(sources, &|| obs.cancelled());
    let mut run = Run { obs, progress: Progress { total_bytes, total_items, ..Default::default() }, report: Report::default(), sticky: None };
    let mut created = vec![];
    let mut moved = vec![];
    for src in sources {
        if run.stop() {
            break;
        }
        if !exists(src) {
            run.fail(src, "no longer exists");
            continue;
        }
        if src.symlink_metadata().is_ok_and(|m| m.is_dir()) && inside(dest, src) {
            run.fail(src, "a folder cannot be put inside itself");
            continue;
        }
        let target = dest.join(src.file_name().unwrap_or_default());
        let same_place = src.parent() == Some(dest);
        if same_place {
            if moving {
                continue; // already there
            }
            // copying next to itself makes a numbered copy
            let t = free_name(dest, &name_of(src));
            if run.copy(src, &t, false) {
                created.push(t);
            }
            continue;
        }
        let existed = exists(&target);
        let Some((target, replace)) = run.settle(src, target) else { continue };
        let fresh = !existed || !exists(&target);
        if moving && !replace {
            // on the same disk a move is one step
            match std::fs::rename(src, &target) {
                Ok(()) => {
                    let (b, n) = measure(std::slice::from_ref(&target), &|| false);
                    run.progress.done_bytes += b;
                    run.progress.done_items += n;
                    run.tick(&target);
                    moved.push((src.clone(), target));
                    continue;
                }
                Err(e) if e.raw_os_error() == Some(18 /* EXDEV: another disk */) => {}
                Err(e) => {
                    run.fail(src, describe(&e));
                    continue;
                }
            }
        }
        if run.copy(src, &target, replace) {
            if moving {
                // everything arrived: the source can go
                if run.remove(src) {
                    moved.push((src.clone(), target));
                }
            } else if fresh {
                created.push(target);
            }
        } else if !moving && fresh && run.report.cancelled && exists(&target) {
            // a cancelled copy of a folder leaves what was complete; it can be undone
            created.push(target);
        }
    }
    // chosen icons go with what was moved
    for (from, to) in &moved {
        glass_ui::glyphs::moved(from, to);
    }
    (if moving { Done::Moved(moved) } else { Done::Created(created) }, run.report)
}

/// Delete for good.
pub fn delete(paths: &[PathBuf], obs: &mut dyn Observer) -> (Done, Report) {
    let (total_bytes, total_items) = measure(paths, &|| obs.cancelled());
    let mut run = Run { obs, progress: Progress { total_bytes, total_items, ..Default::default() }, report: Report::default(), sticky: None };
    for p in paths {
        // never the root or a home folder
        if protected(p) {
            run.fail(p, "this folder is protected and cannot be deleted");
            continue;
        }
        run.remove(p);
    }
    (Done::Nothing, run.report)
}
/// Folders that must not be deleted or trashed by a slip.
pub fn protected(p: &Path) -> bool {
    let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    p == Path::new("/") || p.parent() == Some(Path::new("/")) || std::env::var_os("HOME").is_some_and(|h| p == Path::new(&h)) || p == crate::model::home_dir()
}

/// Undo a finished operation. Returns what was done, for the status bar.
pub fn undo(done: &Done, obs: &mut dyn Observer) -> Result<String, String> {
    match done {
        Done::Nothing => Err("That cannot be undone".into()),
        Done::Created(paths) => {
            // what the operation made goes to the Trash (never deleted outright: it may have been edited since)
            let live: Vec<PathBuf> = paths.iter().filter(|p| exists(p)).cloned().collect();
            if live.is_empty() {
                return Err("Nothing left to undo".into());
            }
            let (_, report) = crate::trash::trash(&live, obs);
            report.errors.first().map(|e| Err(e.clone())).unwrap_or_else(|| Ok(format!("Moved {} to the Trash", count(live.len()))))
        }
        Done::Moved(pairs) => {
            let mut n = 0;
            for (from, to) in pairs.iter().rev() {
                if !exists(to) {
                    return Err(format!("{} is no longer there", name_of(to)));
                }
                if exists(from) {
                    return Err(format!("Something else is now called {}", name_of(from)));
                }
                if std::fs::rename(to, from).is_ok() {
                    glass_ui::glyphs::moved(to, from);
                } else {
                    let dir = from.parent().ok_or("no parent")?;
                    let (_, report) = move_to(std::slice::from_ref(to), dir, obs);
                    if let Some(e) = report.errors.first() {
                        return Err(e.clone());
                    }
                }
                n += 1;
            }
            Ok(format!("Moved {} back", count(n)))
        }
        Done::Trashed(items) => {
            let report = crate::trash::restore(items, obs);
            report.errors.first().map(|e| Err(e.clone())).unwrap_or_else(|| Ok(format!("Restored {}", count(items.len()))))
        }
    }
}
pub fn count(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{n} items") }
}

// ---------------------------------------------------------------------------------------------- background jobs

/// What the interface sees of a running operation.
#[derive(Default)]
pub struct Shared {
    pub progress: Progress,
    /// A question waiting for an answer: (source, target).
    pub question: Option<(PathBuf, PathBuf)>,
    answer: Option<Answer>,
    pub finished: Option<(Done, Report)>,
}
#[derive(Clone)]
pub struct Job {
    pub title: String,
    pub shared: Arc<(Mutex<Shared>, Condvar)>,
    cancel: Arc<AtomicBool>,
}
struct Remote {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    cancel: Arc<AtomicBool>,
}
impl Observer for Remote {
    fn conflict(&mut self, source: &Path, target: &Path) -> Answer {
        let (lock, wake) = &*self.shared;
        let mut s = lock.lock().unwrap();
        s.question = Some((source.to_path_buf(), target.to_path_buf()));
        loop {
            if let Some(a) = s.answer.take() {
                s.question = None;
                return a;
            }
            if self.cancel.load(Ordering::Relaxed) {
                s.question = None;
                return Answer { choice: Resolve::Cancel, all: true };
            }
            s = wake.wait_timeout(s, std::time::Duration::from_millis(100)).unwrap().0;
        }
    }
    fn progress(&mut self, p: &Progress) {
        self.shared.0.lock().unwrap().progress = p.clone();
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}
impl Job {
    /// Run `work` on a thread; the returned handle shows its progress and answers its questions.
    pub fn start(title: String, work: impl FnOnce(&mut dyn Observer) -> (Done, Report) + Send + 'static) -> Job {
        let shared: Arc<(Mutex<Shared>, Condvar)> = Default::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut remote = Remote { shared: shared.clone(), cancel: cancel.clone() };
        std::thread::spawn(move || {
            let result = work(&mut remote);
            remote.shared.0.lock().unwrap().finished = Some(result);
        });
        Job { title, shared, cancel }
    }
    pub fn answer(&self, a: Answer) {
        self.shared.0.lock().unwrap().answer = Some(a);
        self.shared.1.notify_all();
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.shared.1.notify_all();
    }
    pub fn is_finished(&self) -> bool {
        self.shared.0.lock().unwrap().finished.is_some()
    }
}

/// An observer that always gives the same answer (tests, and undo).
pub struct Fixed(pub Resolve);
impl Observer for Fixed {
    fn conflict(&mut self, _: &Path, _: &Path) -> Answer {
        Answer { choice: self.0, all: false }
    }
    fn progress(&mut self, _: &Progress) {}
    fn cancelled(&self) -> bool {
        false
    }
}
