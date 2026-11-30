//! "Improve Nacre": a Claude Code session in the desktop's own source, told how to work on it. The installed build is
//! saved first, so a change that breaks the desktop can be taken back, even from outside it.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// How many saved builds are kept.
pub const KEEP: usize = 3;

/// How much Claude does without asking.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Freedom {
    /// It shows a plan and waits for a yes.
    Plan,
    /// Claude Code's usual questions.
    Ask,
    /// Editing, building, testing, committing and installing go ahead; anything else still asks.
    #[default]
    Own,
}
impl Freedom {
    pub const ALL: [(Freedom, &str, &str); 3] = [
        (Freedom::Own, "On its own", "Edits, builds, tests, commits and installs without asking. Anything else still asks."),
        (Freedom::Ask, "Ask me", "Asks before changing files or running commands."),
        (Freedom::Plan, "Plan first", "Shows what it intends to do and waits for your yes."),
    ];
    pub fn word(self) -> &'static str {
        match self {
            Freedom::Own => "own",
            Freedom::Ask => "ask",
            Freedom::Plan => "plan",
        }
    }
    pub fn from_word(w: &str) -> Freedom {
        match w {
            "ask" => Freedom::Ask,
            "plan" => Freedom::Plan,
            _ => Freedom::Own,
        }
    }
}

/// What to work on.
#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    /// The owner's words.
    Change(String),
    /// The open items of the Feedback app.
    Feedback,
    /// Whatever it finds most worth doing.
    Look,
}

/// Is this the desktop's source?
pub fn is_source(p: &Path) -> bool {
    p.join("Cargo.toml").is_file() && p.join("crates/glass-shell").is_dir() && p.join("tools/install.sh").is_file()
}
/// The source folder: the one chosen before, the one the installed copy was built from, or the usual place.
pub fn find_source(chosen: Option<&Path>, prefix: &Path, home: &Path) -> Option<PathBuf> {
    let noted = std::fs::read_to_string(prefix.join("share/glass-desktop/source-path")).ok().map(|t| PathBuf::from(t.trim_end_matches('\n')));
    chosen.map(Path::to_path_buf).into_iter().chain(noted).chain([home.join("Projects/glass-desktop")]).find(|p| is_source(p))
}
/// Where the running copy is installed (`GLASS_PREFIX` for tests).
pub fn prefix(home: &Path) -> PathBuf {
    if let Some(p) = std::env::var_os("GLASS_PREFIX") {
        return p.into();
    }
    let beside = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.parent()?.to_path_buf()));
    beside.filter(|p| p.join("share/glass-desktop/install-manifest.txt").is_file()).unwrap_or_else(|| home.join(".local"))
}

const RULES: &str = "You are improving Nacre, the Linux desktop you are running inside, from its source in this folder. \
Read CLAUDE.md, PROJECT_REQUIREMENTS.md and STATUS.md before working, and follow them. Work in small steps and verify \
each one with targeted tests (cargo test --release -p <crate>); never call something working that you have not tested. \
Tests must not touch the user's real settings, accounts or services: use temporary folders. Do not use sudo, change the \
host system, install packages or run this desktop's session services against the real session; if something needs that, \
say so and ask. Preserve uncommitted work that is not yours. Commit each verified change. If the folder is set to share \
(see docs/SOURCE_SYNC.md), every commit is sent to the owner's private repository by itself: commit only verified work, \
never keys, passwords or personal files, and never push anywhere else or change who can see the repository. When the work is verified, run `cargo build --release` and `bash tools/install.sh`, update STATUS.md, \
and tell the user to close and reopen Nacre. If you cannot get a build or its tests to pass, do not install it. End \
with a short report: what changed, what was tested and what was not.";

/// The commands that go ahead without asking when it works on its own.
pub fn allowed(feedback: &Path) -> String {
    let mut v: Vec<String> = ["Read", "Glob", "Grep", "Edit", "Write", "TaskCreate", "TaskUpdate", "TaskList"].map(String::from).to_vec();
    for command in ["cargo build", "cargo test", "cargo check", "cargo clippy", "git status", "git diff", "git log", "git show", "git add", "git commit", "bash tools/install.sh", "bash tools/test_install.sh", "ls", "rg", "grep"] {
        v.push(format!("Bash({command}:*)"));
    }
    v.push(format!("Bash({}:*)", feedback.display()));
    v.join(",")
}

/// What `claude` is given. The request comes first (it never begins with a dash); the list of allowed tools, which takes
/// any number of words, comes last.
pub fn arguments(task: &Task, freedom: Freedom, feedback: &Path) -> Vec<String> {
    let request = match task {
        Task::Change(words) => format!("Please make this change to Nacre:\n\n{}", words.trim()),
        Task::Feedback => format!("Work through the open items of the Feedback app. Read them with `{0} --list`. Fix them one by one, verifying each; mark each with `{0} --done ID \"what was done\"`, or `{0} --reopen ID \"why not\"` if it cannot be fixed. Then commit, install and report item by item.", feedback.display()),
        Task::Look => "Look over Nacre for problems and rough edges (failing tests, bugs, confusing or unfinished screens). Tell me the few most worth fixing and why, then fix them.".to_string(),
    };
    let mode = match freedom {
        Freedom::Own => "acceptEdits",
        Freedom::Ask => "manual",
        Freedom::Plan => "plan",
    };
    // Sonnet unless the owner picks another in the window (the project's rule about spending)
    let mut a = vec![request, "--model".into(), "sonnet".into(), "--permission-mode".into(), mode.into(), "--append-system-prompt".into(), RULES.into()];
    if freedom == Freedom::Own {
        a.extend(["--allowedTools".into(), allowed(feedback)]);
    }
    a
}

fn git(source: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(source).args(args).stdin(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}
pub fn head(source: &Path) -> Option<String> {
    git(source, &["rev-parse", "HEAD"])
}
/// How the source stands with its shared repository.
#[derive(Clone, Debug, PartialEq)]
pub struct Shared {
    /// Commits made here that the repository does not have (as of the last contact).
    pub unsent: u32,
    pub uncommitted: usize,
}
/// `None`: no shared repository is set.
pub fn shared(source: &Path) -> Option<Shared> {
    git(source, &["remote", "get-url", "origin"])?;
    let unsent = git(source, &["rev-list", "--count", "@{upstream}..HEAD"]).and_then(|n| n.parse().ok()).unwrap_or(0);
    let uncommitted = git(source, &["status", "--porcelain", "--untracked-files=no"]).map_or(0, |t| t.lines().count());
    Some(Shared { unsent, uncommitted })
}
/// The changes committed since `from`, newest first.
pub fn commits_since(source: &Path, from: &str) -> Vec<String> {
    git(source, &["log", "--format=%s", &format!("{from}..HEAD")]).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub folder: PathBuf,
    /// "2026-11-28 15:02:11"
    pub when: String,
}
fn snapshots(prefix: &Path) -> PathBuf {
    prefix.join("share/glass-desktop/snapshots")
}
/// The saved builds, newest first.
pub fn saved(prefix: &Path) -> Vec<Saved> {
    let mut v: Vec<Saved> = std::fs::read_dir(snapshots(prefix)).into_iter().flatten().flatten().filter(|e| e.path().join("restore.sh").is_file()).map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        let when = match name.split_once('_') {
            Some((d, t)) if t.len() >= 6 => format!("{d} {}:{}:{}", &t[..2], &t[2..4], &t[4..6]),
            _ => name.clone(),
        };
        Saved { folder: e.path(), when }
    }).collect();
    v.sort_by(|a, b| b.folder.cmp(&a.folder));
    v
}
fn quoted(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', "'\\''"))
}
/// The installed programs, as the installer recorded them.
fn programs(prefix: &Path) -> Vec<PathBuf> {
    let bin = prefix.join("bin");
    std::fs::read_to_string(prefix.join("share/glass-desktop/install-manifest.txt")).unwrap_or_default().lines().filter_map(|l| l.strip_prefix("F ")).map(PathBuf::from).filter(|p| p.parent() == Some(&bin) && p.is_file()).collect()
}
/// Keep a copy of the installed programs, with a script that puts them back using nothing but the shell. The same build
/// is not saved twice in a row.
pub fn save_build(prefix: &Path, stamp: &str) -> Result<PathBuf, String> {
    let list = programs(prefix);
    if list.is_empty() {
        return Err("No installed copy was found to save (install Nacre first with tools/install.sh)".into());
    }
    let same = |a: &Path, b: &Path| std::fs::metadata(a).ok().zip(std::fs::metadata(b).ok()).is_some_and(|(a, b)| a.len() == b.len() && a.modified().ok() == b.modified().ok());
    if let Some(last) = saved(prefix).first() {
        if list.iter().all(|p| p.file_name().is_some_and(|n| same(p, &last.folder.join("bin").join(n)))) {
            return Ok(last.folder.clone());
        }
    }
    let folder = snapshots(prefix).join(stamp);
    let partial = snapshots(prefix).join(format!("{stamp}.partial"));
    let fail = |e: std::io::Error| format!("The working build could not be saved: {e}");
    std::fs::create_dir_all(partial.join("bin")).map_err(fail)?;
    let mut script = String::from("#!/bin/sh\n# Puts back the Nacre programs saved here. Close Nacre first, or reopen it afterwards.\nset -e\nhere=$(cd \"$(dirname \"$0\")\" && pwd)\n");
    for p in &list {
        let name = p.file_name().expect("a file").to_owned();
        let to = partial.join("bin").join(&name);
        std::fs::copy(p, &to).map_err(fail)?;
        // the time is kept, so an unchanged build is recognised
        if let Ok(time) = std::fs::metadata(p).and_then(|m| m.modified()) {
            let _ = std::fs::File::options().write(true).open(&to).and_then(|f| f.set_modified(time));
        }
        let (from, target) = (format!("\"$here\"/bin/{}", quoted(Path::new(&name))), quoted(p));
        // copied beside it and moved into place: a running program is never written over
        script.push_str(&format!("cp -p {from} {target}.restoring && mv -f {target}.restoring {target}\n"));
    }
    script.push_str("echo 'Nacre is back to the saved build. Reopen it.'\n");
    std::fs::write(partial.join("restore.sh"), script).map_err(fail)?;
    std::fs::rename(&partial, &folder).map_err(fail)?;
    for old in saved(prefix).into_iter().skip(KEEP) {
        let _ = std::fs::remove_dir_all(old.folder);
    }
    Ok(folder)
}
/// Put a saved build back.
pub fn restore(saved: &Path) -> Result<(), String> {
    let out = Command::new("sh").arg(saved.join("restore.sh")).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("The build could not be put back").to_string()) }
}
/// When the installed desktop was last changed.
pub fn installed_at(prefix: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(prefix.join("bin/glass-session")).and_then(|m| m.modified()).ok()
}
