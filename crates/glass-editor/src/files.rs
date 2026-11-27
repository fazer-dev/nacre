//! Reading, writing safely, walking a folder, fuzzy matching and searching in files.
use glass_ui::edit::Query;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Larger files are not opened.
pub const MAX_OPEN: u64 = 20 << 20;
/// Larger files are skipped by search.
const MAX_SEARCHED: u64 = 2 << 20;
pub const MAX_WALK: usize = 20_000;
pub const MAX_HITS: usize = 2_000;
/// Folders that quick open and search do not enter.
const SKIP: [&str; 10] = [".git", ".hg", ".svn", "target", "node_modules", "__pycache__", ".cache", "dist", "build", ".venv"];

pub type Stamp = Option<(SystemTime, u64)>;
pub fn stamp(p: &Path) -> Stamp {
    std::fs::metadata(p).ok().and_then(|m| Some((m.modified().ok()?, m.len())))
}

pub struct Loaded {
    pub text: String,
    /// Why the file may only be read.
    pub read_only: Option<&'static str>,
    pub stamp: Stamp,
}
pub fn load(p: &Path) -> Result<Loaded, String> {
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("This is not a file".into());
    }
    if meta.len() > MAX_OPEN {
        return Err("The file is larger than 20 MB".into());
    }
    let stamp = stamp(p);
    let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    if bytes.contains(&0) {
        return Err("This is a binary file".into());
    }
    match String::from_utf8(bytes) {
        Ok(text) => Ok(Loaded { text, read_only: None, stamp }),
        // writing it back would damage it
        Err(e) => Ok(Loaded { text: String::from_utf8_lossy(e.as_bytes()).into_owned(), read_only: Some("not UTF-8"), stamp }),
    }
}

/// Replace a file's contents without ever leaving it half written: a new file beside it takes its place, keeping the
/// permissions. Links are followed. Files with several names, or owned by someone else, are rewritten in place so
/// that they stay what they were.
pub fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let meta = std::fs::metadata(&target).ok();
    // SAFETY: geteuid has no preconditions.
    let me = unsafe { libc::geteuid() };
    let in_place = meta.as_ref().is_some_and(|m| m.nlink() > 1 || m.uid() != me);
    if let Some(m) = &meta {
        // a file marked read-only stays so, even though its folder would let us swap it out
        if m.permissions().readonly() {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the file is read-only"));
        }
    }
    if !in_place {
        let name = target.file_name().ok_or_else(|| std::io::Error::other("no file name"))?.to_string_lossy();
        let tmp = target.with_file_name(format!(".{}.glass-save-{}", name.chars().take(60).collect::<String>(), std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(meta.as_ref().map_or(0o666, |m| m.mode() & 0o7777)).open(&tmp) {
            Ok(mut f) => {
                let written = f.write_all(bytes).and_then(|_| meta.as_ref().map_or(Ok(()), |m| f.set_permissions(m.permissions()))).and_then(|_| f.sync_all());
                let done = written.and_then(|_| std::fs::rename(&tmp, &target));
                if done.is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
                return done;
            }
            // the folder cannot be written to, but the file itself may be
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && meta.is_some() => {}
            Err(e) => return Err(e),
        }
    }
    let mut f = std::fs::File::create(&target)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// Every file under `root` (not following folder links), skipping version control and build output.
pub fn walk(root: &Path, limit: usize) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut queue = std::collections::VecDeque::from([root.to_path_buf()]);
    let mut visited = 0;
    // breadth first, so the limit keeps the files nearest the root
    while let Some(dir) = queue.pop_front() {
        visited += 1;
        if out.len() >= limit || visited > limit {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let Ok(kind) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                if !SKIP.contains(&name.as_str()) {
                    queue.push_back(e.path());
                }
            } else if (kind.is_file() || (kind.is_symlink() && e.path().is_file())) && out.len() < limit {
                out.push(e.path());
            }
        }
    }
    out
}

/// How well `query` matches `text` (its letters in order); higher is better, None is no match.
pub fn fuzzy(query: &str, text: &str) -> Option<i32> {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let t: Vec<char> = text.chars().collect();
    let name_from = t.iter().rposition(|&c| c == '/').map_or(0, |i| i + 1);
    let q: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).map(low).collect();
    // try to match inside the file name first, then anywhere
    let attempt = |from: usize| {
        let (mut at, mut score, mut last) = (from, 0i32, None::<usize>);
        for &c in &q {
            let i = (at..t.len()).find(|&i| low(t[i]) == c)?;
            score += 1;
            if last.is_some_and(|l| l + 1 == i) {
                score += 6;
            }
            let word_start = i == 0 || matches!(t[i - 1], '/' | '_' | '-' | '.' | ' ' | ':') || (t[i].is_uppercase() && t[i - 1].is_lowercase());
            if word_start {
                score += 8;
            }
            if i == name_from {
                score += 10;
            }
            last = Some(i);
            at = i + 1;
        }
        Some(score)
    };
    let inside = attempt(name_from).map(|s| s + 20);
    inside.or_else(|| attempt(0)).map(|s| s * 4 - t.len().min(200) as i32 / 8)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// From zero.
    pub line: usize,
    /// Character column of the match.
    pub column: usize,
    /// The line around the match, and where the match is in it.
    pub text: String,
    pub mark: std::ops::Range<usize>,
}
#[derive(Clone, Debug)]
pub struct FileHits {
    pub path: PathBuf,
    pub hits: Vec<Hit>,
}

/// Search the files under `root`. `stop` is asked between files. Returns the hits and whether the limit cut them off.
pub fn search(root: &Path, q: &Query, stop: &dyn Fn() -> bool) -> Result<(Vec<FileHits>, bool), String> {
    if q.text.is_empty() {
        return Ok((vec![], false));
    }
    let pattern = q.pattern()?;
    let mut out = vec![];
    let mut count = 0;
    for path in walk(root, MAX_WALK) {
        if stop() {
            break;
        }
        if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_SEARCHED) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if bytes.contains(&0) {
            continue;
        }
        let Ok(text) = std::str::from_utf8(&bytes) else { continue };
        if !pattern.is_match(text) {
            continue;
        }
        let mut hits = vec![];
        for (n, line) in text.lines().enumerate() {
            for m in pattern.find_iter(line).filter(|m| !m.is_empty()) {
                // show a window of long lines around the match
                let mut from = m.start().saturating_sub(40);
                while !line.is_char_boundary(from) {
                    from -= 1;
                }
                if from < 20 {
                    from = 0;
                }
                let mut to = (m.end() + 120).min(line.len());
                while !line.is_char_boundary(to) {
                    to += 1;
                }
                let lead = line[from..].len() - line[from..].trim_start().len();
                let skip = lead.min(m.start() - from);
                from += skip;
                hits.push(Hit { line: n, column: line[..m.start()].chars().count(), text: line[from..to].replace('\t', " "), mark: m.start() - from..m.end() - from });
                count += 1;
                if count >= MAX_HITS {
                    out.push(FileHits { path, hits });
                    return Ok((out, true));
                }
            }
        }
        if !hits.is_empty() {
            out.push(FileHits { path, hits });
        }
    }
    Ok((out, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("glass-editor-files-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn saving_keeps_permissions_and_links_and_respects_read_only() {
        let d = dir("save");
        let f = d.join("a.sh");
        std::fs::write(&f, "old").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o750)).unwrap();
        std::os::unix::fs::symlink(&f, d.join("link")).unwrap();
        save(&d.join("link"), b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "new");
        assert!(d.join("link").symlink_metadata().unwrap().file_type().is_symlink(), "the link stays a link");
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o750);
        std::fs::hard_link(&f, d.join("same")).unwrap();
        save(&f, b"both").unwrap();
        assert_eq!(std::fs::read_to_string(d.join("same")).unwrap(), "both", "hard links stay linked");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o444)).unwrap();
        assert!(save(&f, b"no").is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "both");
        save(&d.join("fresh"), b"x").unwrap();
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 4, "no temporary files left");
        assert!(save(&d.join("no/such/dir"), b"x").is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn loading_refuses_binary_and_marks_other_encodings() {
        let d = dir("load");
        std::fs::write(d.join("b"), [1u8, 0, 2]).unwrap();
        assert!(load(&d.join("b")).is_err());
        std::fs::write(d.join("l"), [b'a', 0xe9, b'b']).unwrap();
        assert_eq!(load(&d.join("l")).unwrap().read_only, Some("not UTF-8"));
        assert!(load(&d).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn walking_searching_and_fuzzy_order() {
        let d = dir("walk");
        for f in ["src/main.rs", "src/menu.rs", "target/skip.rs", ".git/config", "README.md"] {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), "fn main() {}\n    let Main = 1; // main\n").unwrap();
        }
        let files: Vec<String> = walk(&d, 100).iter().map(|p| p.strip_prefix(&d).unwrap().display().to_string()).collect();
        assert_eq!(files, ["README.md", "src/main.rs", "src/menu.rs"]);
        assert_eq!(walk(&d, 2).len(), 2);
        let q = Query { text: "main".into(), ..Default::default() };
        let (r, cut) = search(&d, &q, &|| false).unwrap();
        assert!(!cut && r.len() == 3 && r[0].hits.len() == 3, "{r:?}");
        let h = &r[0].hits[1];
        assert_eq!((h.line, h.column, &h.text[h.mark.clone()]), (1, 8, "Main"));
        assert!(h.text.starts_with("let"), "leading space trimmed: {:?}", h.text);
        assert_eq!(search(&d, &Query { match_case: true, ..q }, &|| false).unwrap().0[0].hits.len(), 2);
        assert!(search(&d, &Query { text: "(".into(), regex: true, ..Default::default() }, &|| false).is_err());
        let best = |q: &str| {
            let mut v: Vec<(i32, &str)> = ["src/main.rs", "src/menu.rs", "docs/remain.md", "src/domain/x.rs"].iter().filter_map(|p| fuzzy(q, p).map(|s| (s, *p))).collect();
            v.sort_by_key(|x| -x.0);
            v.first().map(|x| x.1)
        };
        assert_eq!(best("main"), Some("src/main.rs"));
        assert_eq!(best("mnu"), Some("src/menu.rs"));
        assert_eq!(best("zzz"), None);
        let _ = std::fs::remove_dir_all(d);
    }
}
