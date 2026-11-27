//! Archives: unpacking (zip, tar and its compressed forms, 7z, rar, iso, cab, deb, rpm...) with libarchive's `bsdtar`,
//! or `7z` for password-protected zip/7z/rar, and packing selections into zip, tar.gz, tar.xz, tar.zst or 7z.
//! Unpacking goes into a new folder (never scattering files over the current one), refuses names that would escape it
//! (bsdtar's default), and cancelling removes what was half done.
use crate::ops::{exists, free_name, Done, Observer, Progress, Report};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Endings of the archives that can be unpacked, longest first.
const ENDINGS: [&str; 24] = [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tar.lz4", ".tar.lzma", ".tgz", ".tbz2", ".txz", ".tzst", ".zip", ".7z", ".rar", ".tar", ".gz", ".bz2", ".xz", ".zst", ".iso", ".cab", ".deb", ".rpm", ".jar", ".cpio"];

pub fn ending(p: &Path) -> Option<&'static str> {
    let n = p.file_name()?.to_string_lossy().to_lowercase();
    ENDINGS.iter().find(|e| n.ends_with(*e) && n.len() > e.len()).copied()
}
pub fn is_archive(p: &Path) -> bool {
    ending(p).is_some()
}
/// A compressed single file (not a bundle): unpacks to one file.
fn single_file(p: &Path) -> bool {
    matches!(ending(p), Some(".gz" | ".bz2" | ".xz" | ".zst"))
}
/// The archive's name without its ending.
pub fn stem(p: &Path) -> String {
    let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match ending(p) {
        Some(e) => n[..n.len() - e.len()].to_string(),
        None => n,
    }
}

#[derive(Debug, PartialEq)]
pub enum Fail {
    /// The archive is encrypted and the password is missing or wrong.
    NeedsPassword,
    Other(String),
}

fn has(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// Given when there is no password: bsdtar must never be left to ask for one (it would ask forever), and it refuses an
/// empty one.
const NO_PASSWORD: &str = "glass-no-password";

/// The names inside (up to `limit`).
pub fn list(archive: &Path, limit: usize) -> Result<Vec<String>, Fail> {
    let o = Command::new("bsdtar").arg("-tf").arg(archive).arg("--passphrase").arg(NO_PASSWORD).stdin(Stdio::null()).output().map_err(|e| Fail::Other(format!("bsdtar: {e}")))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr).to_lowercase();
        return Err(if err.contains("passphrase") || err.contains("encrypt") { Fail::NeedsPassword } else { Fail::Other(first_line(&o.stderr)) });
    }
    Ok(String::from_utf8_lossy(&o.stdout).lines().take(limit).map(str::to_string).collect())
}
fn first_line(b: &[u8]) -> String {
    let t = String::from_utf8_lossy(b);
    // bsdtar's closing remark says nothing about what went wrong
    let l = t.lines().find(|l| !l.trim().is_empty() && !l.contains("Error exit delayed")).unwrap_or("unknown error").trim();
    l.trim_start_matches("bsdtar: ").chars().take(200).collect()
}

/// Run a program, counting the lines it prints as progress; stop it if cancelled.
fn watched(mut cmd: Command, obs: &mut dyn Observer, progress: &mut Progress) -> Result<(bool, Vec<u8>), String> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    // both pipes are drained on threads, so neither can fill up and stall the program
    let (tx, rx) = std::sync::mpsc::channel::<(bool, String)>();
    let readers: Vec<_> = [(false, child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>)), (true, child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>))]
        .into_iter()
        .filter_map(|(is_err, s)| s.map(|s| (is_err, s)))
        .map(|(is_err, s)| {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(s).split(b'\n').map_while(Result::ok) {
                    if tx.send((is_err, String::from_utf8_lossy(&line).into_owned())).is_err() {
                        break;
                    }
                }
            })
        })
        .collect();
    drop(tx);
    let mut errors = vec![];
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(60)) {
            Ok((is_err, line)) => {
                // bsdtar -v lists what it does on stderr as "x name" / "a name"
                if let Some(name) = line.strip_prefix("x ").or_else(|| line.strip_prefix("a ")).or_else(|| line.strip_prefix("- ")) {
                    progress.done_items += 1;
                    progress.current = name.rsplit('/').find(|s| !s.is_empty()).unwrap_or(name).to_string();
                    obs.progress(progress);
                    // a failure is appended to the same line: "x name: what went wrong"
                    if is_err && name.contains(": ") && errors.len() < 4096 {
                        errors.extend_from_slice(name.as_bytes());
                        errors.push(b'\n');
                    }
                } else if is_err && errors.len() < 4096 {
                    errors.extend_from_slice(line.as_bytes());
                    errors.push(b'\n');
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if obs.cancelled() {
            let _ = child.kill();
            break;
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    for r in readers {
        let _ = r.join();
    }
    Ok((status.success(), errors))
}

/// Unpack into a new folder inside `dest` named after the archive. When the archive holds one top folder (or file), that
/// is moved up so there is no needless nesting. Returns what was created.
pub fn extract(archive: &Path, dest: &Path, password: Option<&str>, obs: &mut dyn Observer) -> Result<(Done, Report), Fail> {
    let mut report = Report::default();
    if !archive.is_file() {
        return Err(Fail::Other("the archive no longer exists".into()));
    }
    let staging = free_name(dest, &format!(".{}.glass-unpack", stem(archive).chars().take(80).collect::<String>()));
    std::fs::create_dir(&staging).map_err(|e| Fail::Other(crate::ops::describe(&e)))?;
    let cleanup = |staging: &Path| {
        let _ = std::fs::remove_dir_all(staging);
    };
    let mut progress = Progress { current: stem(archive), ..Default::default() };
    // how many entries, for the progress bar (skipped for formats that need a full pass to list)
    progress.total_items = if single_file(archive) { 1 } else { list(archive, 100_000).map(|l| l.len() as u64).unwrap_or(0) };
    obs.progress(&progress);
    let result: Result<(bool, Vec<u8>), String> = if single_file(archive) {
        decompress_one(archive, &staging.join(stem(archive)), obs)
    } else if password.is_some() && has("7z") {
        let mut c = Command::new("7z");
        // the password goes in the argument list of 7z only (it has no safer input for extraction)
        c.arg("x").arg("-bb1").arg("-y").arg(format!("-p{}", password.unwrap_or_default())).arg(format!("-o{}", staging.display())).arg(archive);
        watched(c, obs, &mut progress).map(|(ok, e)| (ok && sanitary(&staging), e))
    } else {
        let mut c = Command::new("bsdtar");
        c.arg("-xvf").arg(archive).arg("-C").arg(&staging).arg("--no-same-owner").arg("--no-same-permissions");
        c.arg("--passphrase").arg(password.filter(|p| !p.is_empty()).unwrap_or(NO_PASSWORD));
        watched(c, obs, &mut progress)
    };
    if obs.cancelled() {
        cleanup(&staging);
        report.cancelled = true;
        return Ok((Done::Nothing, report));
    }
    let (ok, errors) = match result {
        Ok(r) => r,
        Err(e) => {
            cleanup(&staging);
            return Err(Fail::Other(e));
        }
    };
    let text = String::from_utf8_lossy(&errors).to_lowercase();
    if !ok && ["passphrase", "wrong password", "enter password", "encrypt", "decrypt"].iter().any(|w| text.contains(w)) {
        cleanup(&staging);
        return Err(Fail::NeedsPassword);
    }
    let entries: Vec<PathBuf> = std::fs::read_dir(&staging).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    if entries.is_empty() {
        cleanup(&staging);
        return Err(Fail::Other(if ok { "the archive is empty".into() } else { first_line(&errors) }));
    }
    if !ok {
        report.errors.push(format!("Some files could not be unpacked: {}", first_line(&errors)));
    }
    // one thing inside: it goes straight into the folder; several: a folder named after the archive
    let created = if entries.len() == 1 {
        let name = entries[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| stem(archive));
        let to = free_name(dest, &name);
        std::fs::rename(&entries[0], &to).map_err(|e| Fail::Other(crate::ops::describe(&e)))?;
        cleanup(&staging);
        to
    } else {
        let to = free_name(dest, &stem(archive));
        std::fs::rename(&staging, &to).map_err(|e| Fail::Other(crate::ops::describe(&e)))?;
        to
    };
    Ok((Done::Created(vec![created]), report))
}

/// After 7z (which accepts any names): nothing may be a link pointing out of the folder.
fn sanitary(dir: &Path) -> bool {
    let Ok(root) = std::fs::canonicalize(dir) else { return false };
    let mut queue = vec![root.clone()];
    while let Some(d) = queue.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let Ok(m) = p.symlink_metadata() else { continue };
            if m.file_type().is_symlink() {
                let inside = std::fs::canonicalize(&p).is_ok_and(|t| t.starts_with(&root));
                if !inside {
                    let _ = std::fs::remove_file(&p);
                }
            } else if m.is_dir() {
                queue.push(p);
            }
        }
    }
    true
}

/// `file.gz` -> `file`, with the matching decompressor.
fn decompress_one(archive: &Path, to: &Path, obs: &mut dyn Observer) -> Result<(bool, Vec<u8>), String> {
    let program = match ending(archive) {
        Some(".gz") => "gzip",
        Some(".bz2") => "bzip2",
        Some(".xz") => "xz",
        _ => "zstd",
    };
    let out = std::fs::OpenOptions::new().write(true).create_new(true).open(to).map_err(|e| e.to_string())?;
    let mut child = Command::new(program).arg("-dc").arg("--").arg(archive).stdin(Stdio::null()).stdout(out).stderr(Stdio::piped()).spawn().map_err(|e| format!("{program}: {e}"))?;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let mut errors = vec![];
            if let Some(mut e) = child.stderr.take() {
                let _ = e.read_to_end(&mut errors);
            }
            if !status.success() {
                let _ = std::fs::remove_file(to);
            }
            return Ok((status.success(), errors));
        }
        if obs.cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Ok((false, vec![]));
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Zip,
    TarGz,
    TarXz,
    TarZst,
    SevenZip,
}
impl Format {
    pub const ALL: [Format; 5] = [Format::Zip, Format::TarGz, Format::TarXz, Format::TarZst, Format::SevenZip];
    pub fn ending(self) -> &'static str {
        match self {
            Format::Zip => ".zip",
            Format::TarGz => ".tar.gz",
            Format::TarXz => ".tar.xz",
            Format::TarZst => ".tar.zst",
            Format::SevenZip => ".7z",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "ZIP",
            Format::TarGz => "tar.gz",
            Format::TarXz => "tar.xz",
            Format::TarZst => "tar.zst",
            Format::SevenZip => "7-Zip",
        }
    }
}

/// Pack `sources` (all in the same folder) into a new archive `name` + ending, next to them.
pub fn compress(sources: &[PathBuf], name: &str, format: Format, obs: &mut dyn Observer) -> Result<(Done, Report), String> {
    let dir = sources.first().and_then(|s| s.parent()).ok_or("nothing to pack")?.to_path_buf();
    if sources.iter().any(|s| s.parent() != Some(&dir)) {
        return Err("choose files from one folder".into());
    }
    let name = name.trim();
    crate::ops::valid_name(name)?;
    let out = free_name(&dir, &format!("{name}{}", format.ending()));
    let (_, items) = crate::ops::measure(sources, &|| obs.cancelled());
    let mut progress = Progress { total_items: items, ..Default::default() };
    let mut c = Command::new("bsdtar");
    c.arg("-c").arg("-v").arg("-f").arg(&out);
    match format {
        Format::Zip => c.arg("--format=zip"),
        Format::TarGz => c.arg("-z"),
        Format::TarXz => c.arg("-J"),
        Format::TarZst => c.arg("--zstd"),
        Format::SevenZip => c.arg("--format=7zip"),
    };
    c.arg("-C").arg(&dir).arg("--");
    for s in sources {
        c.arg(s.file_name().ok_or("a file without a name")?);
    }
    let (ok, errors) = watched(c, obs, &mut progress)?;
    if obs.cancelled() {
        let _ = std::fs::remove_file(&out);
        return Ok((Done::Nothing, Report { cancelled: true, ..Default::default() }));
    }
    if !ok {
        let _ = std::fs::remove_file(&out);
        return Err(first_line(&errors));
    }
    if !exists(&out) {
        return Err("the archive was not written".into());
    }
    Ok((Done::Created(vec![out]), Report::default()))
}
