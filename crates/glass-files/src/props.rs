//! The Properties window: what a file or folder is (General), who may do what with it (Permissions), which
//! application opens it (Open With) and its checksums.
use super::*;
use crate::dialogs::{Dialog, TextField};
use glass_ui::Canvas;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError};

/// The permission bits shown, with their labels.
pub const BITS: [(&str, [u32; 3]); 3] = [("Owner", [0o400, 0o200, 0o100]), ("Group", [0o040, 0o020, 0o010]), ("Others", [0o004, 0o002, 0o001])];
const SPECIAL: [(&str, u32); 3] = [("Set user ID", 0o4000), ("Set group ID", 0o2000), ("Sticky", 0o1000)];
pub const TABS: [&str; 4] = ["General", "Permissions", "Open With", "Checksums"];
/// (name, program, hexadecimal digits)
pub const SUMS: [(&str, &str, usize); 4] = [("MD5", "md5sum", 32), ("SHA-1", "sha1sum", 40), ("SHA-256", "sha256sum", 64), ("SHA-512", "sha512sum", 128)];
const APPS_SHOWN: usize = 9;

#[derive(Default)]
pub struct Measured {
    pub bytes: u64,
    /// Space taken on the disk.
    pub on_disk: u64,
    pub items: u64,
    pub done: bool,
}

pub enum Sum {
    Idle,
    Running(Receiver<Result<String, String>>),
    Done(String),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Typing {
    Nothing,
    Name,
    Compare,
}

pub struct Properties {
    pub entries: Vec<Entry>,
    pub size: Arc<Mutex<Measured>>,
    stop: Arc<AtomicBool>,
    pub mode: u32,
    pub owner: String,
    pub group: u32,
    /// Groups the file may be given to (yours).
    pub groups: Vec<(u32, String)>,
    /// You may change permissions, group and name (you own it, and it is not in the Trash).
    pub changeable: bool,
    pub tab: usize,
    pub name: TextField,
    pub compare: TextField,
    pub typing: Typing,
    pub mime: String,
    /// Applications that can open it: (id, name); the default first.
    pub apps: Vec<(String, String)>,
    pub default_app: Option<String>,
    /// Facts that do not change while the window is open.
    pub info: Vec<(&'static str, String)>,
    pub sums: [Sum; 4],
    /// What the last action said, and whether it failed.
    pub notice: Option<(String, bool)>,
    group_open: bool,
    recursive_armed: bool,
}
impl Drop for Properties {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Total size, space on disk and number of items below the paths (links are not followed).
fn measure(paths: &[PathBuf], out: &Mutex<Measured>, stop: &AtomicBool) {
    let mut queue: Vec<PathBuf> = paths.to_vec();
    let (mut bytes, mut on_disk, mut items) = (0u64, 0u64, 0u64);
    let mut since = 0;
    while let Some(p) = queue.pop() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(m) = p.symlink_metadata() else { continue };
        items += 1;
        on_disk += m.blocks() * 512;
        if m.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&p) {
                queue.extend(entries.filter_map(Result::ok).map(|e| e.path()));
            }
        } else {
            bytes += m.len();
        }
        since += 1;
        if since >= 500 {
            since = 0;
            *out.lock().unwrap_or_else(|p| p.into_inner()) = Measured { bytes, on_disk, items, done: false };
        }
    }
    *out.lock().unwrap_or_else(|p| p.into_inner()) = Measured { bytes, on_disk, items, done: true };
}

fn name_in(file: &str, id: u32) -> Option<String> {
    std::fs::read_to_string(file).ok()?.lines().find(|l| l.split(':').nth(2) == Some(&id.to_string())).and_then(|l| l.split(':').next().map(str::to_string))
}
/// Your groups.
fn my_groups() -> Vec<(u32, String)> {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mut ids: Vec<u32> = vec![];
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Groups:") {
            ids.extend(rest.split_whitespace().filter_map(|s| s.parse::<u32>().ok()));
        }
        if let Some(rest) = line.strip_prefix("Gid:") {
            ids.extend(rest.split_whitespace().nth(1).and_then(|s| s.parse::<u32>().ok()));
        }
    }
    ids.sort();
    ids.dedup();
    ids.into_iter().map(|g| (g, name_in("/etc/group", g).unwrap_or_else(|| format!("group {g}")))).collect()
}
/// The disk a path is on: (mount point, file system).
fn volume(p: &Path) -> Option<(String, String)> {
    let p = std::fs::canonicalize(p).ok()?;
    let mounts = std::fs::read_to_string("/proc/self/mounts").ok()?;
    mounts
        .lines()
        .filter_map(|l| {
            let mut f = l.split(' ');
            let (_, at, kind) = (f.next()?, f.next()?.replace("\\040", " "), f.next()?);
            p.starts_with(&at).then(|| (at, kind.to_string()))
        })
        // the deepest mount wins; of equal ones the later
        .fold(None, |best: Option<(String, String)>, m| match best {
            Some(b) if b.0.len() > m.0.len() => Some(b),
            _ => Some(m),
        })
}
/// `rwxr-xr-x`, with s and t where the special bits are set.
pub fn mode_text(mode: u32) -> String {
    let mut s = String::new();
    for (k, shift) in [(0u32, 6), (1, 3), (2, 0)] {
        let m = mode >> shift;
        s.push(if m & 4 != 0 { 'r' } else { '-' });
        s.push(if m & 2 != 0 { 'w' } else { '-' });
        let special = mode & (0o4000 >> k) != 0;
        let c = if k == 2 { 't' } else { 's' };
        s.push(match (m & 1 != 0, special) {
            (true, true) => c,
            (false, true) => c.to_ascii_uppercase(),
            (true, false) => 'x',
            (false, false) => '-',
        });
    }
    s
}

impl Properties {
    pub fn new(entries: Vec<Entry>, files: &Files) -> Properties {
        let size = Arc::new(Mutex::new(Measured::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let (s, st) = (size.clone(), stop.clone());
        if files.synchronous {
            measure(&paths, &s, &st);
        } else {
            std::thread::spawn(move || measure(&paths, &s, &st));
        }
        let first = entries.first();
        let meta = first.and_then(|e| std::fs::metadata(&e.path).ok());
        let mode = meta.as_ref().map(|m| m.permissions().mode() & 0o7777).unwrap_or(0);
        let uid = meta.as_ref().map(|m| m.uid()).unwrap_or(0);
        let group = meta.as_ref().map(|m| m.gid()).unwrap_or(0);
        let me = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX);
        let owner = if uid == me { format!("You ({})", name_in("/etc/passwd", uid).unwrap_or_else(|| uid.to_string())) } else { name_in("/etc/passwd", uid).unwrap_or_else(|| format!("user {uid}")) };
        let trashed = entries.iter().any(|e| e.trashed.is_some());
        let mine = entries.iter().all(|e| std::fs::metadata(&e.path).is_ok_and(|m| me == 0 || m.uid() == me));
        let mut name = TextField::default();
        let (mut mime, mut apps, mut default_app, mut info) = (String::new(), vec![], None, vec![]);
        match entries.as_slice() {
            [e] => {
                name.set(&e.name);
                mime = glass_ui::mime::mime_of(&e.path);
                let browser = glass_ui::mime::browser_id(&files.browser, &files.apps);
                if !e.is_dir {
                    let assoc = glass_ui::mime::Associations::load();
                    default_app = assoc.default_for(&mime, &files.apps, &browser).map(|a| a.id.clone());
                    apps = assoc.candidates(&mime, &files.apps, &browser).into_iter().map(|a| (a.id.clone(), a.name.clone())).collect();
                }
                let shown = e.trashed.as_ref().map(|i| i.original.clone()).unwrap_or_else(|| e.path.clone());
                info.push(("Type", format!("{} ({mime})", model::type_name(e))));
                info.push(("Location", shown.parent().map(|p| p.display().to_string()).unwrap_or_default()));
                if e.is_link {
                    info.push(("Links to", std::fs::read_link(&e.path).map(|p| p.display().to_string()).unwrap_or_default()));
                }
                if let Some(i) = &e.trashed {
                    info.push(("Deleted", i.deleted.replace('T', " ")));
                }
                let m = std::fs::metadata(&e.path).ok();
                info.push(("Created", m.as_ref().and_then(|m| m.created().ok()).map_or("Not recorded".to_string(), |t| human_time(Some(t)))));
                info.push(("Modified", human_time(e.modified)));
                info.push(("Opened", human_time(m.as_ref().and_then(|m| m.accessed().ok()))));
                info.push(("Changed", human_time(m.as_ref().and_then(|m| u64::try_from(m.ctime()).ok()).map(|s| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s)))));
            }
            _ => info.push(("Location", first.and_then(|e| e.path.parent()).map(|p| p.display().to_string()).unwrap_or_default())),
        }
        if let Some(e) = first {
            if let Some((at, kind)) = volume(&e.path) {
                info.push(("Disk", format!("{at} ({kind})")));
            }
            if let Some((free, total)) = model::disk_space(&e.path) {
                info.push(("Free space", format!("{} of {}", human_size(free), human_size(total))));
            }
        }
        Properties { changeable: mine && !trashed && !entries.is_empty(), entries, size, stop, mode, owner, group, groups: my_groups(), tab: 0, name, compare: TextField::default(), typing: Typing::Nothing, mime, apps, default_app, info, sums: [Sum::Idle, Sum::Idle, Sum::Idle, Sum::Idle], notice: None, group_open: false, recursive_armed: false }
    }
    /// The tabs that make sense for what is shown.
    pub fn tabs(&self) -> Vec<usize> {
        match self.entries.as_slice() {
            [e] if e.trashed.is_some() => vec![0],
            [e] if !e.is_dir => vec![0, 1, 2, 3],
            _ => vec![0, 1],
        }
    }
    pub fn renamed(&self) -> bool {
        self.changeable && self.entries.len() == 1 && self.name.text != self.entries[0].name
    }
    /// Collect finished checksums; true if something changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for s in &mut self.sums {
            if let Sum::Running(rx) = s {
                match rx.try_recv() {
                    Ok(Ok(v)) => *s = Sum::Done(v),
                    Ok(Err(e)) => *s = Sum::Failed(e),
                    Err(TryRecvError::Disconnected) => *s = Sum::Failed("stopped".into()),
                    Err(TryRecvError::Empty) => continue,
                }
                changed = true;
            }
        }
        changed
    }
    pub fn busy(&self) -> bool {
        self.sums.iter().any(|s| matches!(s, Sum::Running(_))) || !self.size.lock().unwrap_or_else(|p| p.into_inner()).done
    }
    pub fn checksum(&mut self, k: usize, wait: bool) {
        let Some(path) = self.entries.first().filter(|e| !e.is_dir).map(|e| e.path.clone()) else { return };
        if !matches!(self.sums[k], Sum::Idle | Sum::Failed(_)) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let program = SUMS[k].1;
        let digits = SUMS[k].2;
        let work = move || {
            let result = match std::process::Command::new(program).arg("--").arg(&path).stdin(std::process::Stdio::null()).output() {
                Ok(o) if o.status.success() => {
                    let text = String::from_utf8_lossy(&o.stdout);
                    // file names with odd characters make the line start with a backslash
                    let hex: String = text.trim_start_matches('\\').chars().take_while(char::is_ascii_hexdigit).collect();
                    if hex.len() == digits { Ok(hex) } else { Err("unexpected answer".to_string()) }
                }
                Ok(o) => Err(String::from_utf8_lossy(&o.stderr).lines().next().unwrap_or("failed").to_string()),
                Err(e) => Err(format!("{program}: {e}")),
            };
            let _ = tx.send(result);
        };
        if wait {
            work();
        } else {
            std::thread::spawn(work);
        }
        self.sums[k] = Sum::Running(rx);
    }
    /// What the pasted checksum matches: (verdict, good). None while there is nothing to say.
    pub fn verdict(&self) -> Option<(String, bool)> {
        let want = self.compare.text.trim().to_ascii_lowercase();
        if want.is_empty() {
            return None;
        }
        let Some(k) = SUMS.iter().position(|s| s.2 == want.len()).filter(|_| want.bytes().all(|b| b.is_ascii_hexdigit())) else { return Some(("That is not an MD5, SHA-1, SHA-256 or SHA-512 checksum".into(), false)) };
        match &self.sums[k] {
            Sum::Done(v) if *v == want => Some((format!("Matches the {} of this file", SUMS[k].0), true)),
            Sum::Done(_) => Some((format!("Does NOT match the {} of this file", SUMS[k].0), false)),
            Sum::Failed(e) => Some((e.clone(), false)),
            _ => Some((format!("Calculating {}…", SUMS[k].0), true)),
        }
    }
}

impl Files {
    /// A pasted or typed checksum starts the calculation it needs.
    fn props_compare(&mut self, p: &mut Properties) {
        let n = p.compare.text.trim().len();
        if let Some(k) = SUMS.iter().position(|s| s.2 == n) {
            p.checksum(k, self.synchronous);
            p.poll();
        }
    }
    fn props_rename(&mut self, p: &mut Properties) {
        if !p.renamed() {
            return;
        }
        let from = p.entries[0].path.clone();
        match ops::rename(&from, p.name.text.trim()) {
            Ok(to) => {
                self.finish_change(ops::Done::Moved(vec![(from, to.clone())]), std::slice::from_ref(&to));
                let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(e) = model::entry(to.clone(), name) {
                    p.name.set(&e.name);
                    p.entries[0] = e;
                }
                p.sums = [Sum::Idle, Sum::Idle, Sum::Idle, Sum::Idle];
                p.notice = Some(("Renamed. Ctrl+Z in the folder undoes it.".into(), false));
                p.typing = Typing::Nothing;
            }
            Err(e) => p.notice = Some((e, true)),
        }
    }
    /// Set or clear one permission bit on everything shown.
    fn props_bit(&mut self, p: &mut Properties, bit: u32) {
        let on = p.mode & bit == 0;
        let mut failed = None;
        for e in &p.entries {
            let Ok(m) = std::fs::metadata(&e.path) else { continue };
            let old = m.permissions().mode() & 0o7777;
            if let Err(err) = ops::set_mode(&e.path, if on { old | bit } else { old & !bit }) {
                failed = Some(err);
            }
        }
        self.props_refresh(p, failed);
    }
    fn props_refresh(&mut self, p: &mut Properties, failed: Option<String>) {
        if let Some(m) = p.entries.first().and_then(|e| std::fs::metadata(&e.path).ok()) {
            p.mode = m.permissions().mode() & 0o7777;
            p.group = m.gid();
        }
        p.notice = failed.map(|e| (e, true));
        self.reload_all();
    }
    /// A button or box of the Properties window.
    pub(crate) fn props_button(&mut self, mut p: Box<Properties>, label: &str) {
        let k = |prefix: &str| label.strip_prefix(prefix).and_then(|v| v.parse::<usize>().ok());
        if label != "recursive" {
            p.recursive_armed = false;
        }
        if label != "group" {
            p.group_open = p.group_open && label.starts_with("gid:");
        }
        match label {
            "Close" | "Cancel" => return,
            "Yes" | "Rename" => self.props_rename(&mut p),
            "name" => {
                if p.changeable && p.entries.len() == 1 {
                    p.typing = Typing::Name;
                    p.name.select_stem();
                }
            }
            "compare" => p.typing = Typing::Compare,
            "Change" => p.tab = 2,
            "copypath" => {
                let text = p.entries.iter().map(|e| e.path.display().to_string()).collect::<Vec<_>>().join("\n");
                p.notice = Some(match self.clipboard.set_text(&text) {
                    Ok(()) => ("Path copied".into(), false),
                    Err(e) => (e, true),
                });
            }
            "group" if p.changeable => p.group_open = !p.group_open,
            "run" if p.changeable && p.entries.len() == 1 => {
                // runnable for everyone who can read it
                let exec = (p.mode & 0o444) >> 2;
                let mode = if p.mode & 0o111 != 0 { p.mode & !0o111 } else { p.mode | exec.max(0o100) };
                let failed = ops::set_mode(&p.entries[0].path, mode).err();
                self.props_refresh(&mut p, failed);
            }
            "recursive" if p.changeable && p.entries.iter().all(|e| e.is_dir) => {
                if p.recursive_armed {
                    p.recursive_armed = false;
                    let (paths, mode) = (p.entries.iter().map(|e| e.path.clone()).collect::<Vec<_>>(), p.mode);
                    self.start_job("Changing permissions".into(), None, false, move |o| (ops::Done::Nothing, ops::set_mode_tree(&paths, mode, o)));
                    p.notice = Some(("Applying to everything inside…".into(), false));
                } else {
                    p.recursive_armed = true;
                }
            }
            "other" => {
                let path = p.entries[0].path.clone();
                self.b_mut().select_paths(std::slice::from_ref(&path));
                self.choose_application_for(path, true);
                return;
            }
            _ => {
                if let Some(tab) = k("tab:") {
                    if p.tabs().contains(&tab) {
                        p.tab = tab;
                        p.typing = Typing::Nothing;
                        p.notice = None;
                    }
                } else if let Some(bit) = label.strip_prefix("bit").and_then(|v| u32::from_str_radix(v, 8).ok()) {
                    if p.changeable {
                        self.props_bit(&mut p, bit);
                    }
                } else if let Some(gid) = label.strip_prefix("gid:").and_then(|v| v.parse::<u32>().ok()) {
                    if p.changeable && p.groups.iter().any(|g| g.0 == gid) {
                        let mut failed = None;
                        for e in p.entries.iter().filter(|e| !e.is_link) {
                            if let Err(err) = std::os::unix::fs::chown(&e.path, None, Some(gid)) {
                                failed = Some(format!("Could not change the group: {err}"));
                            }
                        }
                        p.group_open = false;
                        self.props_refresh(&mut p, failed);
                    }
                } else if let Some(i) = k("app:") {
                    if let Some((id, name)) = p.apps.get(i).cloned() {
                        p.notice = Some(match glass_ui::mime::set_default(&[p.mime.as_str()], &id) {
                            Ok(()) => {
                                p.default_app = Some(id);
                                (format!("{name} now opens {} files", p.mime), false)
                            }
                            Err(e) => (format!("Could not save the choice: {e}"), true),
                        });
                    }
                } else if let Some(i) = k("sum:") {
                    if i < SUMS.len() {
                        p.checksum(i, self.synchronous);
                        p.poll();
                    }
                } else if let Some(i) = k("copysum:") {
                    if let Some(Sum::Done(v)) = p.sums.get(i) {
                        p.notice = Some(match self.clipboard.set_text(v) {
                            Ok(()) => (format!("{} copied", SUMS[i].0), false),
                            Err(e) => (e, true),
                        });
                    }
                }
            }
        }
        self.dialog = Some(Dialog::Props(p));
    }
    pub(crate) fn props_key(&mut self, mut p: Box<Properties>, key: Key, m: Mods) {
        match key {
            Key::Escape => {
                if p.group_open {
                    p.group_open = false;
                } else if p.typing != Typing::Nothing {
                    if p.typing == Typing::Name {
                        let n = p.entries[0].name.clone();
                        p.name.set(&n);
                    }
                    p.typing = Typing::Nothing;
                } else {
                    return;
                }
            }
            Key::Enter => {
                if p.renamed() {
                    self.props_rename(&mut p);
                } else if p.typing == Typing::Nothing {
                    return;
                } else {
                    p.typing = Typing::Nothing;
                }
            }
            Key::Tab => {
                let tabs = p.tabs();
                let i = tabs.iter().position(|&t| t == p.tab).unwrap_or(0);
                p.tab = tabs[(i + if m.shift { tabs.len() - 1 } else { 1 }) % tabs.len()];
                p.typing = Typing::Nothing;
                p.notice = None;
            }
            Key::Char(ref s) if m.ctrl && s.eq_ignore_ascii_case("v") => {
                if let Some(text) = self.clipboard.text() {
                    let line: String = text.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
                    match p.typing {
                        Typing::Name => p.name.key(&Key::Char(line), Mods::default()),
                        _ if p.tab == 3 => {
                            // "checksum  filename" is what checksum files contain
                            p.compare.set(line.split_whitespace().next().unwrap_or(""));
                            p.typing = Typing::Compare;
                            self.props_compare(&mut p);
                        }
                        _ => {}
                    }
                }
            }
            k => match p.typing {
                Typing::Name => p.name.key(&k, m),
                Typing::Compare => {
                    p.compare.key(&k, m);
                    self.props_compare(&mut p);
                }
                Typing::Nothing => {}
            },
        }
        self.dialog = Some(Dialog::Props(p));
    }

    // ------------------------------------------------------------------ drawing
    fn props_check(&mut self, c: &mut Canvas, b: Rect, on: bool, enabled: bool, hit: String) {
        let t = self.tokens.clone();
        c.fill_rrect(b, 5.0, if on { if enabled { t.accent } else { t.wash(80) } } else { t.control_fill });
        if on {
            c.polyline(&[(b.x + 4.0, b.y + 9.0), (b.x + 8.0, b.y + 13.0), (b.x + 14.0, b.y + 5.0)], 2.0, [255, 255, 255, 255]);
        }
        if enabled {
            self.hits.push((hit, b.inset(-4.0)));
        }
    }
    fn props_small(&mut self, c: &mut Canvas, r: Rect, label: &str, hit: &str, strong: bool) {
        let t = self.tokens.clone();
        let hover = r.contains(self.mx, self.my);
        c.fill_rrect(r, 7.0, if strong { t.danger } else if hover { t.control_hover } else { t.control_fill });
        let label = c.ellipsize(label, 12.0, true, r.w - 10.0);
        let w = c.text_width(&label, 12.0, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.0, &label, 12.0, true, if strong { [255, 255, 255, 255] } else { t.text });
        self.hits.push((format!("dialog:{hit}"), r));
    }
    /// Draw the window's contents inside `r`; returns the bottom buttons (label, hit, primary).
    pub(crate) fn draw_props(&mut self, c: &mut Canvas, r: Rect, p: &mut Properties) -> Vec<(String, String, bool)> {
        let t = self.tokens.clone();
        let x = r.x + 20.0;
        let inner = r.w - 40.0;
        let one = p.entries.len() == 1;
        let head = if one { p.entries[0].name.clone() } else { format!("{} items", p.entries.len()) };
        let head = c.ellipsize(&format!("{head} — Properties"), 16.0, true, inner);
        c.text(x, r.y + 30.0, &head, 16.0, true, t.text);
        // tabs
        let tabs = p.tabs();
        let tw = (inner / tabs.len() as f32).min(128.0);
        for (i, &tab) in tabs.iter().enumerate() {
            let b = Rect::new(x + i as f32 * tw, r.y + 44.0, tw - 4.0, 28.0);
            let on = tab == p.tab;
            c.fill_rrect(b, 8.0, if on { [t.accent[0], t.accent[1], t.accent[2], 110] } else if b.contains(self.mx, self.my) { t.control_hover } else { t.control_fill });
            let label = c.ellipsize(TABS[tab], 12.5, true, b.w - 8.0);
            let w = c.text_width(&label, 12.5, true);
            c.text(b.x + (b.w - w) / 2.0, b.y + 18.5, &label, 12.5, true, t.text);
            self.hits.push((format!("dialog:tab:{tab}"), b));
        }
        let body = Rect::new(r.x, r.y + 80.0, r.w, (r.h - 80.0 - 58.0).max(0.0));
        let from = self.hits.len();
        c.push_clip(body);
        let mut y = body.y + 8.0;
        const LABEL: f32 = 104.0;
        match p.tab {
            1 => {
                let row = |c: &mut Canvas, label: &str, y: f32| {
                    c.text(x, y + 16.0, label, 12.5, false, t.text_dim);
                };
                row(c, "Owner", y);
                let o = c.ellipsize(&p.owner, 13.0, false, inner - LABEL);
                c.text(x + LABEL, y + 16.0, &o, 13.0, false, t.text);
                y += 30.0;
                row(c, "Group", y);
                let group = p.groups.iter().find(|g| g.0 == p.group).map(|g| g.1.clone()).unwrap_or_else(|| format!("group {}", p.group));
                if p.changeable && p.groups.len() > 1 {
                    self.props_small(c, Rect::new(x + LABEL, y, 190.0f32.min(inner - LABEL), 25.0), &format!("{group}  ▾"), "group", false);
                } else {
                    c.text(x + LABEL, y + 16.0, &group, 13.0, false, t.text);
                }
                y += 38.0;
                for (k, h) in ["Read", "Write", if p.entries.iter().all(|e| e.is_dir) { "Enter" } else { "Run" }].iter().enumerate() {
                    c.text(x + LABEL + k as f32 * 76.0, y + 10.0, h, 11.5, true, t.text_dim);
                }
                y += 18.0;
                for (who, bits) in BITS {
                    c.text(x, y + 14.0, who, 12.5, false, t.text);
                    for (k, bit) in bits.iter().enumerate() {
                        self.props_check(c, Rect::new(x + LABEL + 4.0 + k as f32 * 76.0, y + 1.0, 18.0, 18.0), p.mode & bit != 0, p.changeable, format!("dialog:bit{bit:o}"));
                    }
                    y += 26.0;
                }
                y += 6.0;
                let mut sx = x;
                for (name, bit) in SPECIAL {
                    let w = c.text_width(name, 12.0, false) + 40.0;
                    self.props_check(c, Rect::new(sx, y, 18.0, 18.0), p.mode & bit != 0, p.changeable, format!("dialog:bit{bit:o}"));
                    c.text(sx + 24.0, y + 13.5, name, 12.0, false, t.text);
                    sx += w;
                }
                y += 34.0;
                c.text(x, y + 10.0, &format!("{}   ({:o})", mode_text(p.mode), p.mode), 13.0, false, t.text);
                y += 26.0;
                if !p.changeable {
                    c.text(x, y + 12.0, "Only the owner can change these.", 12.0, false, t.text_dim);
                } else if one && !p.entries[0].is_dir {
                    let on = p.mode & 0o111 != 0;
                    self.props_small(c, Rect::new(x, y, 250.0f32.min(inner), 28.0), if on { "✓ Allowed to run as a program" } else { "Allow to run as a program" }, "run", false);
                } else if p.entries.iter().all(|e| e.is_dir) {
                    let label = if p.recursive_armed { "Click again to change everything inside" } else { "Apply to everything inside…" };
                    self.props_small(c, Rect::new(x, y, 300.0f32.min(inner), 28.0), label, "recursive", p.recursive_armed);
                }
                if p.group_open {
                    // the list lies over the grid; nothing under it can be clicked
                    let list = Rect::new(x + LABEL, body.y + 63.0, 220.0f32.min(inner - LABEL), (p.groups.len().min(10) as f32 * 26.0 + 8.0).min(body.bottom() - body.y - 66.0));
                    self.hits.retain(|h| !h.1.contains(list.x + list.w / 2.0, h.1.y + h.1.h / 2.0) || h.1.y < list.y);
                    c.soft_shadow(list, 9.0, 12.0, 0.6);
                    c.fill_rrect(list, 9.0, [t.opaque_surface[0], t.opaque_surface[1], t.opaque_surface[2], 255]);
                    c.stroke_rrect(list.inset(0.5), 9.0, 1.0, t.wash(60));
                    // your current group first, so it is always on the list
                    let mut groups = p.groups.clone();
                    groups.sort_by_key(|g| g.0 != p.group);
                    for (k, (gid, name)) in groups.iter().take(((list.h - 8.0) / 26.0) as usize).enumerate() {
                        let item = Rect::new(list.x + 4.0, list.y + 4.0 + k as f32 * 26.0, list.w - 8.0, 26.0);
                        if item.contains(self.mx, self.my) || *gid == p.group {
                            c.fill_rrect(item, 6.0, [t.accent[0], t.accent[1], t.accent[2], if *gid == p.group { 110 } else { 70 }]);
                        }
                        let n = c.ellipsize(name, 12.5, false, item.w - 16.0);
                        c.text(item.x + 8.0, item.y + 17.0, &n, 12.5, false, t.text);
                        self.hits.push((format!("dialog:gid:{gid}"), item));
                    }
                }
            }
            2 => {
                let kind = c.ellipsize(&format!("Open {} files with:", p.mime), 12.5, false, inner);
                c.text(x, y + 12.0, &kind, 12.5, false, t.text_dim);
                y += 22.0;
                if p.apps.is_empty() {
                    c.text(x, y + 16.0, "No installed application says it can open this.", 13.0, false, t.text);
                    y += 28.0;
                }
                for (i, (id, name)) in p.apps.iter().take(APPS_SHOWN).enumerate() {
                    let item = Rect::new(x - 6.0, y, inner + 12.0, 28.0);
                    let on = p.default_app.as_deref() == Some(id);
                    if item.contains(self.mx, self.my) || on {
                        c.fill_rrect(item, 7.0, if on { [t.accent[0], t.accent[1], t.accent[2], 70] } else { t.wash(22) });
                    }
                    c.stroke_rrect(Rect::new(x + 2.0, y + 6.0, 16.0, 16.0), 8.0, 1.5, t.text_dim);
                    if on {
                        c.fill_circle(x + 10.0, y + 14.0, 4.5, t.accent);
                    }
                    let n = c.ellipsize(name, 13.0, on, inner - 120.0);
                    c.text(x + 28.0, y + 19.0, &n, 13.0, on, t.text);
                    if on {
                        c.text(item.right() - 60.0, y + 18.5, "Default", 11.0, true, t.text_dim);
                    }
                    self.hits.push((format!("dialog:app:{i}"), item));
                    y += 29.0;
                }
                self.props_small(c, Rect::new(x, y + 8.0, 220.0f32.min(inner), 28.0), "Another application…", "other", false);
            }
            3 => {
                for (k, (name, ..)) in SUMS.iter().enumerate() {
                    c.text(x, y + 17.0, name, 12.5, true, t.text);
                    match &p.sums[k] {
                        Sum::Idle => self.props_small(c, Rect::new(x + 72.0, y + 2.0, 96.0, 24.0), "Calculate", &format!("sum:{k}"), false),
                        Sum::Running(_) => {
                            c.text(x + 72.0, y + 17.0, "Calculating…", 12.5, false, t.text_dim);
                        }
                        Sum::Done(v) => {
                            // both ends are what people compare
                            let room = inner - 72.0 - 62.0;
                            let mut shown = v.clone();
                            let mut keep = v.len() / 2;
                            while keep > 4 && c.text_width(&shown, 12.0, false) > room {
                                keep -= 1;
                                shown = format!("{}…{}", &v[..keep], &v[v.len() - keep..]);
                            }
                            c.text(x + 72.0, y + 17.0, &shown, 12.0, false, t.text);
                            self.props_small(c, Rect::new(r.right() - 74.0, y + 2.0, 54.0, 24.0), "Copy", &format!("copysum:{k}"), false);
                        }
                        Sum::Failed(e) => {
                            let e = c.ellipsize(e, 12.0, false, inner - 72.0);
                            c.text(x + 72.0, y + 17.0, &e, 12.0, false, t.danger);
                        }
                    }
                    y += 34.0;
                }
                y += 10.0;
                c.text(x, y + 10.0, "Compare with (Ctrl+V pastes):", 12.5, false, t.text_dim);
                y += 20.0;
                let f = Rect::new(x, y, inner, 32.0);
                p.compare.draw(c, f, &t, p.typing == Typing::Compare, "Paste the expected checksum");
                self.hits.push(("dialog:compare".into(), f));
                if let Some((v, good)) = p.verdict() {
                    let v = c.ellipsize(&v, 13.0, true, inner);
                    c.text(x, y + 54.0, &v, 13.0, true, if good { [80, 200, 130, 255] } else { t.danger });
                }
            }
            _ => {
                if one {
                    c.text(x, y + 20.0, "Name", 12.5, false, t.text_dim);
                    let f = Rect::new(x + LABEL, y + 2.0, inner - LABEL, 30.0);
                    if p.changeable {
                        p.name.draw(c, f, &t, p.typing == Typing::Name, "Name");
                        self.hits.push(("dialog:name".into(), f));
                    } else {
                        let n = c.ellipsize(&p.entries[0].name, 13.0, false, f.w);
                        c.text(f.x, y + 20.0, &n, 13.0, false, t.text);
                    }
                    y += 42.0;
                }
                let row = |c: &mut Canvas, label: &str, value: &str, y: &mut f32| {
                    c.text(x, *y + 12.0, label, 12.5, false, t.text_dim);
                    let v = c.ellipsize(value, 13.0, false, inner - LABEL);
                    c.text(x + LABEL, *y + 12.0, &v, 13.0, false, t.text);
                    *y += 23.0;
                };
                let (size, disk, contains) = {
                    let m = p.size.lock().unwrap_or_else(|p| p.into_inner());
                    let more = if m.done { "" } else { " …" };
                    let top = p.entries.iter().filter(|e| e.is_dir && !e.is_link).count() as u64;
                    (format!("{} ({} bytes){more}", human_size(m.bytes), m.bytes), format!("{}{more}", human_size(m.on_disk)), format!("{}{more}", ops::count(m.items.saturating_sub(if one { top } else { 0 }) as usize)))
                };
                row(c, "Size", &size, &mut y);
                row(c, "On disk", &disk, &mut y);
                if !one || p.entries[0].is_dir {
                    row(c, "Contains", &contains, &mut y);
                }
                for (label, value) in &p.info {
                    row(c, label, value, &mut y);
                }
                if one && !p.entries[0].is_dir && p.entries[0].trashed.is_none() {
                    let app = p.default_app.as_ref().and_then(|d| p.apps.iter().find(|a| &a.0 == d)).map(|a| a.1.clone()).unwrap_or_else(|| "Nothing yet".into());
                    c.text(x, y + 12.0, "Opens with", 12.5, false, t.text_dim);
                    let a = c.ellipsize(&app, 13.0, false, inner - LABEL - 90.0);
                    c.text(x + LABEL, y + 12.0, &a, 13.0, false, t.text);
                    self.props_small(c, Rect::new(r.right() - 96.0, y - 4.0, 76.0, 24.0), "Change", "Change", false);
                    y += 28.0;
                }
                self.props_small(c, Rect::new(x, y + 4.0, 100.0, 25.0), "Copy path", "copypath", false);
            }
        }
        c.pop_clip();
        // what scrolled or was squeezed out of the window cannot be clicked
        let mut i = from;
        while i < self.hits.len() {
            let h = self.hits[i].1;
            if h.y + h.h / 2.0 > body.bottom() {
                self.hits.remove(i);
            } else {
                i += 1;
            }
        }
        if let Some((n, bad)) = &p.notice {
            let n = c.ellipsize(n, 12.0, false, inner - 190.0);
            c.text(x, r.bottom() - 24.0, &n, 12.0, false, if *bad { t.danger } else { t.text_dim });
        }
        if p.busy() {
            self.redraw = true;
        }
        let mut buttons = vec![("Close".to_string(), "Close".to_string(), !p.renamed())];
        if p.renamed() {
            buttons.insert(0, ("Rename".into(), "Rename".into(), true));
        }
        buttons
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modes_read_like_ls() {
        assert_eq!(mode_text(0o755), "rwxr-xr-x");
        assert_eq!(mode_text(0o640), "rw-r-----");
        assert_eq!(mode_text(0o4755), "rwsr-xr-x");
        assert_eq!(mode_text(0o2644), "rw-r-Sr--");
        assert_eq!(mode_text(0o1777), "rwxrwxrwt");
    }
    #[test]
    fn the_disk_of_a_file_is_found() {
        let (at, kind) = volume(Path::new("/proc/self/status")).expect("proc is mounted");
        assert_eq!((at.as_str(), kind.as_str()), ("/proc", "proc"));
    }
}
