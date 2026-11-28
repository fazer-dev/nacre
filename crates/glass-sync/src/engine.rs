//! Running a task. Two folders on this computer are synced here; Google Drive, and two-way syncing, go through rclone.
//! Nothing is thrown away: files that mirroring removes or replaces are moved aside into a dated folder.
use crate::model::{Direction, Task, Where, expand};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

/// What rclone and the like are called (tests put stand-ins in their place).
#[derive(Clone, Debug)]
pub struct Tools {
    pub rclone: PathBuf,
}
impl Default for Tools {
    fn default() -> Tools {
        Tools { rclone: std::env::var_os("NACRE_RCLONE").map_or_else(|| "rclone".into(), PathBuf::from) }
    }
}
impl Tools {
    pub fn has_rclone(&self) -> bool {
        if self.rclone.components().count() > 1 {
            return self.rclone.is_file();
        }
        std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(&self.rclone).is_file()))
    }
    /// Is there a Google Drive connection already?
    pub fn signed_in(&self) -> bool {
        self.has_rclone() && Command::new(&self.rclone).arg("listremotes").stdin(Stdio::null()).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim_end_matches(':') == crate::model::DRIVE))
    }
    /// Google's sign-in, in the web browser; returns when it is done there.
    pub fn sign_in(&self) -> Result<(), String> {
        let out = Command::new(&self.rclone).args(["config", "create", crate::model::DRIVE, "drive", "scope=drive"]).stdin(Stdio::null()).output().map_err(|e| format!("rclone: {e}"))?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("Signing in did not finish").to_string()) }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub copied: usize,
    pub removed: usize,
    pub failed: usize,
}
impl Report {
    pub fn words(&self, dry: bool) -> String {
        let files = |n: usize| format!("{n} file{}", if n == 1 { "" } else { "s" });
        if self.copied + self.removed + self.failed == 0 {
            return "Already up to date".into();
        }
        let mut v = vec![];
        if self.copied > 0 {
            v.push(format!("{} {}", files(self.copied), if dry { "to copy" } else { "copied" }));
        }
        if self.removed > 0 {
            v.push(format!("{} {}", files(self.removed), if dry { "to move aside" } else { "moved aside" }));
        }
        if self.failed > 0 {
            v.push(format!("{} failed", files(self.failed)));
        }
        v.join(", ")
    }
}

/// The folder what a sync removes or replaces is moved to: beside the destination, never inside it.
pub fn aside(destination: &str, stamp: &str) -> String {
    match destination.split_once(':').filter(|(remote, _)| *remote == crate::model::DRIVE) {
        Some((remote, path)) => format!("{remote}:Nacre Sync removed files/{}/{stamp}", path.replace('/', " - ")),
        None => format!("{}.removed-files/{stamp}", destination.trim_end_matches('/')),
    }
}

/// The rclone command for a task.
pub fn rclone_args(t: &Task, stamp: &str, dry: bool, first_two_way: bool) -> Vec<String> {
    let local = expand(&t.local).display().to_string();
    let there = t.there();
    let (from, to) = if t.direction == Direction::Down { (there.clone(), local.clone()) } else { (local.clone(), there.clone()) };
    let mut a: Vec<String> = match t.direction {
        Direction::Both => {
            // what a change on one side removes or replaces on the other is kept aside there
            let (keep_here, keep_there) = (aside(&local, stamp), aside(&there, stamp));
            let mut v = vec!["bisync".into(), local, there, "--create-empty-src-dirs".into(), "--resilient".into(), "--conflict-resolve".into(), "newer".into(), "--backup-dir1".into(), keep_here, "--backup-dir2".into(), keep_there];
            // the first run joins the two sides: everything from both is kept
            if first_two_way {
                v.push("--resync".into());
            }
            v
        }
        _ if t.mirror => vec!["sync".into(), from, to.clone(), "--backup-dir".into(), aside(&to, stamp)],
        _ => vec!["copy".into(), from, to],
    };
    a.extend(["--verbose".into(), "--stats-one-line".into()]);
    if dry {
        a.push("--dry-run".into());
    }
    a
}

/// Count what rclone's lines report.
pub fn count(line: &str, r: &mut Report) {
    if line.contains("ERROR :") {
        r.failed += 1;
    } else if line.contains(": Copied (") || line.contains("Skipped copy as --dry-run") {
        r.copied += 1;
    } else if line.contains("Skipped delete as --dry-run") || line.contains("Skipped move as --dry-run") || line.contains(": Deleted") || line.contains(": Moved into backup dir") {
        r.removed += 1;
    }
}

/// What rclone said went wrong, without its date, level and colours.
fn plain_error(line: &str) -> String {
    let mut bare = String::new();
    let mut rest = line;
    while let Some(at) = rest.find('\u{1b}') {
        bare.push_str(&rest[..at]);
        rest = rest[at..].find('m').map_or("", |m| &rest[at + m + 1..]);
    }
    bare.push_str(rest);
    bare.split_once("ERROR : ").map_or(bare.as_str(), |x| x.1).trim().to_string()
}

/// One rclone command, its lines logged and counted.
fn call(tools: &Tools, args: &[String], report: &mut Report, log: &mut dyn FnMut(&str)) -> Result<(), String> {
    log(&format!("rclone {}", args.join(" ")));
    let mut child = Command::new(&tools.rclone).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("rclone: {e}"))?;
    // the first complaint says why; later ones only that it gave up
    let mut error: Option<String> = None;
    let mut lost = false;
    if let Some(err) = child.stderr.take() {
        for line in BufReader::new(err).lines().map_while(Result::ok) {
            count(&line, report);
            if line.contains("ERROR") && error.is_none() {
                error = Some(plain_error(&line));
            }
            lost |= line.contains("--resync to recover");
            log(&line);
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else if lost {
        Err(format!("{LOST}{}", error.map(|e| format!(" ({e})")).unwrap_or_default()))
    } else {
        Err(error.unwrap_or_else(|| format!("rclone ended with an error ({status})")))
    }
}
const LOST: &str = "The two sides lost track of each other: run it again to join them (nothing is deleted)";

fn rclone(tools: &Tools, t: &Task, stamp: &str, dry: bool, state: &Path, log: &mut dyn FnMut(&str)) -> Result<Report, String> {
    if !tools.has_rclone() {
        return Err("This needs rclone, which is not installed".into());
    }
    // which pairs have been joined for two-way syncing
    let joined = state.join(format!("sync-joined-{}", t.id));
    let pair = format!("{}\n{}", t.local, t.there());
    let first = t.direction == Direction::Both && std::fs::read_to_string(&joined).ok().as_deref() != Some(pair.as_str());
    let mut report = Report::default();
    if first && dry {
        // joining copies each way what the other lacks; looking must not create the folder there
        let (local, there) = (expand(&t.local).display().to_string(), t.there());
        let look = |from: &str, to: &str| -> Vec<String> { ["copy", from, to, "--ignore-existing", "--verbose", "--stats-one-line", "--dry-run"].iter().map(|s| s.to_string()).collect() };
        call(tools, &look(&local, &there), &mut report, log)?;
        if Command::new(&tools.rclone).args(["lsf", "--max-depth", "1", &there]).stdin(Stdio::null()).output().is_ok_and(|o| o.status.success()) {
            call(tools, &look(&there, &local), &mut report, log)?;
        }
        return Ok(report);
    }
    if first {
        // joining needs both folders to be there
        call(tools, &["mkdir".to_string(), t.there()], &mut report, log)?;
    }
    let done = call(tools, &rclone_args(t, stamp, dry, first), &mut report, log);
    if let Err(e) = done {
        if e.starts_with(LOST) {
            // the next run joins them afresh
            let _ = std::fs::remove_file(&joined);
        }
        return Err(e);
    }
    if first {
        std::fs::write(joined, pair).map_err(|e| e.to_string())?;
    }
    Ok(report)
}

/// Every file below a folder, as paths relative to it. Links are left alone.
fn files_below(root: &Path) -> Result<Vec<PathBuf>, String> {
    let (mut out, mut todo) = (vec![], vec![PathBuf::new()]);
    while let Some(rel) = todo.pop() {
        // a folder that cannot be listed stops everything: its files must not look removed
        for e in std::fs::read_dir(root.join(&rel)).map_err(|e| format!("{}: {e}", root.join(&rel).display()))? {
            let e = e.map_err(|e| e.to_string())?;
            let kind = e.file_type().map_err(|e| e.to_string())?;
            let at = rel.join(e.file_name());
            if kind.is_dir() {
                todo.push(at);
            } else if kind.is_file() && !e.file_name().to_string_lossy().ends_with(".nacre-part") {
                out.push(at);
            }
            if out.len() > 500_000 {
                return Err("There are too many files here to sync".into());
            }
        }
    }
    out.sort();
    Ok(out)
}
/// Does `to` need `from`'s contents: missing, another size, or older (disks round times to 2 s).
fn differs(from: &std::fs::Metadata, to: &Path) -> bool {
    let Ok(m) = std::fs::symlink_metadata(to) else { return true };
    let time = |m: &std::fs::Metadata| m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    !m.is_file() || m.len() != from.len() || time(from).duration_since(time(&m)).is_ok_and(|d| d > Duration::from_secs(2))
}
/// Copy through a temporary file, keeping the time.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)?;
    }
    let part = to.with_file_name(format!("{}.nacre-part", to.file_name().unwrap_or_default().to_string_lossy()));
    let done = (|| {
        std::fs::copy(from, &part)?;
        let time = std::fs::metadata(from)?.modified()?;
        std::fs::File::options().write(true).open(&part)?.set_modified(time)?;
        std::fs::rename(&part, to)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(part);
    }
    done
}
fn move_aside(file: &Path, aside: &Path, rel: &Path) -> std::io::Result<()> {
    let to = aside.join(rel);
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::rename(file, to)
}

/// One way, between two folders on this computer.
fn folders(from: &Path, to: &Path, mirror: bool, keep: &Path, dry: bool, log: &mut dyn FnMut(&str)) -> Result<Report, String> {
    if !from.is_dir() {
        return Err(format!("{} is not there (is the disk or drive connected?)", from.display()));
    }
    let sources = files_below(from)?;
    // an empty source while the destination holds files is a disconnected disk or a mistake, not a wish to remove all
    let existing = if to.is_dir() { files_below(to)? } else { vec![] };
    if mirror && sources.is_empty() && !existing.is_empty() {
        return Err(format!("{} is empty: nothing was removed from the other folder", from.display()));
    }
    // the destination's parent must be there: a missing mount is not filled in
    if !to.is_dir() && !to.parent().is_some_and(Path::is_dir) {
        return Err(format!("{} is not there (is the disk or drive connected?)", to.display()));
    }
    let mut r = Report::default();
    for rel in &sources {
        let (a, b) = (from.join(rel), to.join(rel));
        let meta = match std::fs::metadata(&a) {
            Ok(m) => m,
            Err(e) => {
                r.failed += 1;
                log(&format!("ERROR {}: {e}", rel.display()));
                continue;
            }
        };
        if !differs(&meta, &b) {
            continue;
        }
        if dry {
            r.copied += 1;
            log(&format!("would copy {}", rel.display()));
            continue;
        }
        // mirroring keeps what it replaces
        let replaced = if mirror && b.is_file() { move_aside(&b, keep, rel) } else { Ok(()) };
        match replaced.and_then(|()| copy(&a, &b)) {
            Ok(()) => {
                r.copied += 1;
                log(&format!("copied {}", rel.display()));
            }
            Err(e) => {
                r.failed += 1;
                log(&format!("ERROR {}: {e}", rel.display()));
            }
        }
    }
    if mirror {
        let wanted: std::collections::HashSet<&PathBuf> = sources.iter().collect();
        for rel in existing.iter().filter(|r| !wanted.contains(r)) {
            if dry {
                r.removed += 1;
                log(&format!("would move aside {}", rel.display()));
                continue;
            }
            match move_aside(&to.join(rel), keep, rel) {
                Ok(()) => {
                    r.removed += 1;
                    log(&format!("moved aside {}", rel.display()));
                }
                Err(e) => {
                    r.failed += 1;
                    log(&format!("ERROR {}: {e}", rel.display()));
                }
            }
        }
    }
    Ok(r)
}

/// Run a task (`dry`: only say what would change). `state` holds the small files that remember things between runs.
pub fn run(tools: &Tools, t: &Task, state: &Path, dry: bool, log: &mut dyn FnMut(&str)) -> Result<Report, String> {
    if let Some(p) = t.problem() {
        return Err(p);
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d %H%M%S").to_string();
    if t.place == Where::Folder && t.direction != Direction::Both {
        let (local, there) = (expand(&t.local), expand(&t.remote));
        let (from, to) = if t.direction == Direction::Down { (there, local) } else { (local, there) };
        let keep = PathBuf::from(aside(&to.display().to_string(), &stamp));
        let r = folders(&from, &to, t.mirror, &keep, dry, log)?;
        return if r.failed > 0 { Err(r.words(dry)) } else { Ok(r) };
    }
    // a source on this computer that has vanished or is empty must never empty the other side
    if t.direction != Direction::Down {
        let local = expand(&t.local);
        if !local.is_dir() {
            return Err(format!("{} is not there", local.display()));
        }
        if (t.mirror || t.direction == Direction::Both) && std::fs::read_dir(&local).is_ok_and(|mut d| d.next().is_none()) {
            return Err(format!("{} is empty: nothing was changed", local.display()));
        }
    }
    rclone(tools, t, &stamp, dry, state, log)
}
