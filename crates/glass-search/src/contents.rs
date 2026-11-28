//! Words inside text files, searched when asked (nothing is stored), within a time budget.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const KINDS: [&str; 22] = ["txt", "md", "markdown", "org", "rst", "tex", "csv", "log", "json", "toml", "yaml", "yml", "ini", "conf", "sh", "py", "rs", "c", "h", "js", "html", "css"];
const MOST_BYTES: u64 = 512 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    /// The line it was found on, trimmed around the words.
    pub line: String,
    pub number: usize,
}

fn is_text(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.contains(&e.to_ascii_lowercase().as_str()))
}
/// The line holding `needle` (lowercase), shortened around it.
fn line_with(text: &str, needle: &str) -> Option<(usize, String)> {
    text.lines().enumerate().find_map(|(n, line)| {
        let lower = line.to_lowercase();
        let at = lower.find(needle)?;
        // character positions: lowercasing may change byte lengths
        let before = lower[..at].chars().count();
        let start = before.saturating_sub(30);
        let shown: String = line.chars().skip(start).take(100).collect();
        Some((n + 1, format!("{}{}", if start > 0 { "…" } else { "" }, shown.trim())))
    })
}

/// Files under `folders` containing `question` (as typed, ignoring case), newest first.
pub fn search(folders: &[PathBuf], question: &str, most: usize, budget: Duration) -> Vec<Found> {
    let needle = question.to_lowercase();
    if needle.trim().is_empty() {
        return vec![];
    }
    let end = Instant::now() + budget;
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = vec![];
    let mut queue: std::collections::VecDeque<(PathBuf, u8)> = folders.iter().map(|f| (f.clone(), 0)).collect();
    while let Some((dir, depth)) = queue.pop_front() {
        if Instant::now() > end || files.len() > 4000 {
            break;
        }
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            let p = e.path();
            if meta.is_dir() {
                if depth < 5 {
                    queue.push_back((p, depth + 1));
                }
            } else if meta.is_file() && meta.len() <= MOST_BYTES && is_text(&p) {
                files.push((meta.modified().unwrap_or(std::time::UNIX_EPOCH), p));
            }
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = vec![];
    for (_, p) in files {
        if out.len() >= most || Instant::now() > end {
            break;
        }
        if let Ok(text) = std::fs::read_to_string(&p) {
            if let Some((number, line)) = line_with(&text, &needle) {
                out.push(Found { path: p, line, number });
            }
        }
    }
    out
}
