//! The Trash, following the freedesktop.org specification (shared with other desktops): files go to
//! `$XDG_DATA_HOME/Trash`, or to `.Trash/<uid>` / `.Trash-<uid>` at the top of another disk, each with a `.trashinfo`
//! record of where it came from and when.
use crate::ops::{self, describe, exists, free_name, Done, Observer, Progress, Report};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Something in the Trash.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The Trash folder holding it.
    pub bin: PathBuf,
    /// Its name inside `files/`.
    pub name: String,
    /// Where it was.
    pub original: PathBuf,
    /// "2026-11-26T14:03:00"
    pub deleted: String,
}
impl Item {
    pub fn path(&self) -> PathBuf {
        self.bin.join("files").join(&self.name)
    }
    fn info(&self) -> PathBuf {
        self.bin.join("info").join(format!("{}.trashinfo", self.name))
    }
}

pub fn home_bin() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| crate::model::home_dir().join(".local/share"));
    data.join("Trash")
}
fn uid() -> u32 {
    std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0)
}
fn device(p: &Path) -> Option<u64> {
    // the nearest part of the path that exists decides which disk it is on
    p.ancestors().find_map(|a| a.symlink_metadata().ok()).map(|m| m.dev())
}
/// The top folder of the disk `p` is on.
fn top_of(p: &Path) -> PathBuf {
    let dev = device(p);
    let mut top = p.parent().unwrap_or(p).to_path_buf();
    while let Some(up) = top.parent() {
        if device(up) != dev {
            break;
        }
        top = up.to_path_buf();
    }
    top
}
/// The Trash for a file: the home one on the same disk, otherwise one at the top of its disk.
fn bin_for(p: &Path) -> Result<PathBuf, String> {
    let home = home_bin();
    if device(&home) == device(p) {
        return Ok(home);
    }
    let top = top_of(p);
    // an administrator-made ".Trash" (sticky, not a link) holds one folder per user
    let shared = top.join(".Trash");
    if shared.symlink_metadata().is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0) {
        return Ok(shared.join(uid().to_string()));
    }
    Ok(top.join(format!(".Trash-{}", uid())))
}
fn prepare(bin: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    for d in [bin.to_path_buf(), bin.join("files"), bin.join("info")] {
        if !d.is_dir() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&d).map_err(|e| format!("cannot create the Trash: {}", describe(&e)))?;
        }
    }
    // a Trash that is a link to somewhere else is refused (another user could point it anywhere)
    if bin.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        return Err("the Trash on this disk is not a real folder".into());
    }
    Ok(())
}

fn encode(p: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    p.as_os_str().as_bytes().iter().map(|&b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn decode(s: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

fn trash_one(p: &Path) -> Result<Item, String> {
    if !exists(p) {
        return Err("no longer exists".into());
    }
    if ops::protected(p) {
        return Err("this folder is protected and cannot be moved to the Trash".into());
    }
    let abs = std::path::absolute(p).map_err(|e| e.to_string())?;
    let bin = bin_for(&abs)?;
    if abs.starts_with(&bin) {
        return Err("it is already in the Trash".into());
    }
    if bin.starts_with(&abs) {
        return Err("it contains the Trash".into());
    }
    prepare(&bin)?;
    let base = abs.file_name().ok_or("it has no name")?.to_string_lossy().into_owned();
    // inside another disk's Trash the original is recorded relative to that disk's top
    let top = if bin == home_bin() { None } else { Some(if bin.parent().is_some_and(|q| q.ends_with(".Trash")) { bin.parent().and_then(Path::parent) } else { bin.parent() }.ok_or("bad Trash")?.to_path_buf()) };
    let recorded = match &top {
        Some(t) => abs.strip_prefix(t).map(Path::to_path_buf).unwrap_or_else(|_| abs.clone()),
        None => abs.clone(),
    };
    let deleted = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    // claim a name by creating its info record exclusively (two programs trashing at once cannot collide)
    let mut name = base.clone();
    let mut k = 1;
    let info = loop {
        let info = bin.join("info").join(format!("{name}.trashinfo"));
        if !exists(&bin.join("files").join(&name)) {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&info) {
                Ok(mut f) => {
                    let text = format!("[Trash Info]\nPath={}\nDeletionDate={deleted}\n", encode(&recorded));
                    if let Err(e) = f.write_all(text.as_bytes()) {
                        let _ = std::fs::remove_file(&info);
                        return Err(describe(&e));
                    }
                    break info;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(describe(&e)),
            }
        }
        k += 1;
        name = free_name(&bin.join("files"), &base).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| k == 2 && *n != name).unwrap_or_else(|| format!("{base}.{k}"));
        if k > 10_000 {
            return Err("the Trash is full of files with this name".into());
        }
    };
    let item = Item { bin: bin.clone(), name, original: abs.clone(), deleted };
    if let Err(e) = std::fs::rename(&abs, item.path()) {
        let _ = std::fs::remove_file(info);
        return Err(describe(&e));
    }
    Ok(item)
}

/// Move files and folders to the Trash.
pub fn trash(paths: &[PathBuf], obs: &mut dyn Observer) -> (Done, Report) {
    let mut items = vec![];
    let mut report = Report::default();
    let mut progress = Progress { total_items: paths.len() as u64, ..Default::default() };
    for p in paths {
        if obs.cancelled() {
            report.cancelled = true;
            break;
        }
        progress.current = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        obs.progress(&progress);
        match trash_one(p) {
            Ok(i) => items.push(i),
            Err(e) => report.errors.push(format!("{}: {e}", progress.current)),
        }
        progress.done_items += 1;
    }
    (Done::Trashed(items), report)
}

/// Every Trash that may hold your files: the home one and those on mounted disks.
pub fn bins() -> Vec<PathBuf> {
    let mut v = vec![home_bin()];
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    for l in mounts.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 3 || !(f[0].starts_with("/dev/") || ["nfs", "nfs4", "cifs", "fuseblk"].contains(&f[2])) {
            continue;
        }
        let top = PathBuf::from(f[1].replace("\\040", " "));
        for b in [top.join(".Trash").join(uid().to_string()), top.join(format!(".Trash-{}", uid()))] {
            if b.join("files").is_dir() && !v.contains(&b) {
                v.push(b);
            }
        }
    }
    v
}
/// What is in one Trash.
pub fn list_bin(bin: &Path) -> Vec<Item> {
    let top = if bin == home_bin() { None } else { if bin.parent().is_some_and(|q| q.ends_with(".Trash")) { bin.parent().and_then(Path::parent) } else { bin.parent() }.map(Path::to_path_buf) };
    let mut v = vec![];
    for e in std::fs::read_dir(bin.join("info")).into_iter().flatten().flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        let Some(name) = file.strip_suffix(".trashinfo") else { continue };
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        let field = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)).map(str::to_string);
        let Some(path) = field("Path=") else { continue };
        let mut original = decode(&path);
        if original.is_relative() {
            let Some(t) = &top else { continue };
            // a record may not point outside its disk
            if original.components().any(|c| c == std::path::Component::ParentDir) {
                continue;
            }
            original = t.join(original);
        }
        let item = Item { bin: bin.to_path_buf(), name: name.to_string(), original, deleted: field("DeletionDate=").unwrap_or_default() };
        if exists(&item.path()) {
            v.push(item);
        }
    }
    v
}
/// Everything in the Trash, newest first.
pub fn list() -> Vec<Item> {
    let mut v: Vec<Item> = bins().iter().flat_map(|b| list_bin(b)).collect();
    v.sort_by(|a, b| b.deleted.cmp(&a.deleted).then(a.name.cmp(&b.name)));
    v
}

/// Put items back where they were (their folder is made again if needed).
pub fn restore(items: &[Item], obs: &mut dyn Observer) -> Report {
    let mut report = Report::default();
    for item in items {
        let name = item.original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(parent) = item.original.parent() else { continue };
        if let Err(e) = std::fs::create_dir_all(parent) {
            report.errors.push(format!("{name}: {}", describe(&e)));
            continue;
        }
        let mut target = item.original.clone();
        let mut replace = false;
        if exists(&target) {
            match obs.conflict(&item.path(), &target).choice {
                ops::Resolve::KeepBoth => target = free_name(parent, &name),
                ops::Resolve::Replace if !target.is_dir() => replace = true,
                ops::Resolve::Cancel => {
                    report.cancelled = true;
                    break;
                }
                _ => {
                    report.skipped += 1;
                    continue;
                }
            }
        }
        if replace {
            // the file being replaced goes to the Trash, so nothing is lost
            if let Err(e) = trash_one(&target) {
                report.errors.push(format!("{name}: {e}"));
                continue;
            }
        }
        match std::fs::rename(item.path(), &target) {
            Ok(()) => {
                let _ = std::fs::remove_file(item.info());
            }
            Err(e) if e.raw_os_error() == Some(18) => {
                let (_, r) = ops::move_to(&[item.path()], parent, obs);
                if r.errors.is_empty() {
                    let _ = std::fs::remove_file(item.info());
                }
                report.errors.extend(r.errors);
            }
            Err(e) => report.errors.push(format!("{name}: {}", describe(&e))),
        }
    }
    report
}
/// Delete items in the Trash for good.
pub fn purge(items: &[Item], obs: &mut dyn Observer) -> Report {
    let mut report = Report::default();
    for item in items {
        if obs.cancelled() {
            report.cancelled = true;
            break;
        }
        // folders made read-only (unpacked sources) would refuse deletion
        make_writable(&item.path());
        let (_, r) = ops::delete(&[item.path()], obs);
        if r.errors.is_empty() {
            let _ = std::fs::remove_file(item.info());
        }
        report.errors.extend(r.errors);
    }
    report
}
fn make_writable(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(m) = p.symlink_metadata() else { return };
    if m.is_dir() {
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(m.permissions().mode() | 0o700));
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            make_writable(&e.path());
        }
    }
}
/// Delete everything in the Trash (including leftovers without a record).
pub fn empty(obs: &mut dyn Observer) -> Report {
    let mut report = Report::default();
    for bin in bins() {
        for d in ["files", "info"] {
            let entries: Vec<PathBuf> = std::fs::read_dir(bin.join(d)).into_iter().flatten().flatten().map(|e| e.path()).collect();
            for p in entries {
                if obs.cancelled() {
                    report.cancelled = true;
                    return report;
                }
                make_writable(&p);
                let (_, r) = ops::delete(&[p], obs);
                report.errors.extend(r.errors);
            }
        }
    }
    report
}
