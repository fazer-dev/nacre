//! Asking the person to choose files: Files opens as a picker (`glass-files --pick`), the same one other applications
//! get through the desktop portal. It runs as its own program and answers with one line of JSON on its output.
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    /// Choose something that exists.
    #[default]
    Open,
    /// Say where to write.
    Save,
    /// Choose a folder.
    Folder,
}
impl Mode {
    fn word(self) -> &'static str {
        match self {
            Mode::Open => "open",
            Mode::Save => "save",
            Mode::Folder => "folder",
        }
    }
}

/// A named kind of file: `patterns` are globs ("*.png") or media types ("image/*").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub name: String,
    pub patterns: Vec<String>,
}
impl Filter {
    pub fn new(name: &str, patterns: &[&str]) -> Filter {
        Filter { name: name.into(), patterns: patterns.iter().map(|p| p.to_string()).collect() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub mode: Mode,
    pub multiple: bool,
    pub title: String,
    /// The words on the button that accepts.
    pub accept: String,
    /// Suggested file name (saving).
    pub name: String,
    /// Where to start.
    pub dir: Option<PathBuf>,
    pub filters: Vec<Filter>,
    pub filter: usize,
}
impl Request {
    pub fn args(&self) -> Vec<OsString> {
        let mut a: Vec<OsString> = vec!["--pick".into(), self.mode.word().into()];
        if self.multiple {
            a.push("--multiple".into());
        }
        let mut pair = |k: &str, v: OsString| {
            if !v.is_empty() {
                a.push(k.into());
                a.push(v);
            }
        };
        pair("--title", self.title.clone().into());
        pair("--accept", self.accept.clone().into());
        pair("--name", self.name.clone().into());
        pair("--dir", self.dir.clone().map(PathBuf::into_os_string).unwrap_or_default());
        for f in &self.filters {
            pair("--filter", format!("{}|{}", f.name.replace('|', "/"), f.patterns.join(";")).into());
        }
        if !self.filters.is_empty() {
            pair("--selected-filter", self.filter.to_string().into());
        }
        a
    }
    /// The reverse of [`Request::args`] (what follows `--pick`).
    pub fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, String> {
        let mode = match args.next().and_then(|a| a.into_string().ok()).as_deref() {
            Some("open") => Mode::Open,
            Some("save") => Mode::Save,
            Some("folder") => Mode::Folder,
            _ => return Err("--pick takes open, save or folder".into()),
        };
        let mut r = Request { mode, ..Default::default() };
        while let Some(k) = args.next() {
            let k = k.to_string_lossy().into_owned();
            if k == "--multiple" {
                r.multiple = true;
                continue;
            }
            let v = args.next().ok_or_else(|| format!("{k} needs a value"))?;
            let text = v.to_string_lossy().into_owned();
            match k.as_str() {
                "--title" => r.title = text,
                "--accept" => r.accept = text,
                "--name" => r.name = text,
                "--dir" => r.dir = Some(v.into()),
                "--filter" => {
                    let (name, patterns) = text.split_once('|').unwrap_or((&text, "*"));
                    r.filters.push(Filter { name: name.into(), patterns: patterns.split(';').filter(|p| !p.is_empty()).map(str::to_string).collect() });
                }
                "--selected-filter" => r.filter = text.parse().unwrap_or(0),
                _ => return Err(format!("unknown picker option {k}")),
            }
        }
        r.filter = r.filter.min(r.filters.len().saturating_sub(1));
        Ok(r)
    }
}

/// What was chosen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub uris: Vec<String>,
    /// The kind of file that was selected when it was accepted.
    pub filter: usize,
}
impl Answer {
    pub fn of(paths: &[PathBuf], filter: usize) -> Answer {
        Answer { uris: paths.iter().map(|p| crate::mime::uri_of(p)).collect(), filter }
    }
    pub fn paths(&self) -> Vec<PathBuf> {
        self.uris.iter().map(|u| crate::mime::path_of(u)).filter(|p| p.is_absolute()).collect()
    }
}

/// Is a file of this name one of the kinds listed? Patterns are globs ("*.png", "*.[jJ][pP][gG]") matched without
/// regard to case, or media types ("image/png", "image/*") judged by the name.
pub fn matches(patterns: &[String], name: &str) -> bool {
    let lower: Vec<char> = name.to_lowercase().chars().collect();
    let mut mime = None;
    patterns.iter().any(|p| {
        if p.contains('/') {
            let m = mime.get_or_insert_with(|| crate::mime::mime_of_name(name));
            match p.strip_suffix("/*") {
                _ if p == "*/*" => true,
                Some(kind) => m.split('/').next() == Some(kind),
                None => m.eq_ignore_ascii_case(p),
            }
        } else {
            glob(&p.to_lowercase().chars().collect::<Vec<_>>(), &lower)
        }
    })
}
/// `*`, `?` and `[...]` (with ranges, and `!` or `^` to turn it round).
fn glob(p: &[char], s: &[char]) -> bool {
    let (mut i, mut j) = (0, 0);
    // where to come back to when what follows a star does not fit
    let mut star: Option<(usize, usize)> = None;
    while j < s.len() {
        let step = match p.get(i) {
            Some('*') => {
                star = Some((i, j));
                i += 1;
                continue;
            }
            Some('?') => Some(i + 1),
            Some('[') => set(p, i, s[j]),
            Some(&c) => (c == s[j]).then_some(i + 1),
            None => None,
        };
        match (step, star) {
            (Some(next), _) => (i, j) = (next, j + 1),
            (None, Some((si, sj))) => {
                star = Some((si, sj + 1));
                (i, j) = (si + 1, sj + 1);
            }
            (None, None) => return false,
        }
    }
    p[i..].iter().all(|&c| c == '*')
}
/// Does the set starting at `p[at]` hold `c`? Then where the pattern goes on.
fn set(p: &[char], at: usize, c: char) -> Option<usize> {
    let mut i = at + 1;
    let turned = matches!(p.get(i), Some('!' | '^'));
    i += usize::from(turned);
    let first = i;
    let mut found = false;
    while i < p.len() && (p[i] != ']' || i == first) {
        if p.get(i + 1) == Some(&'-') && p.get(i + 2).is_some_and(|&e| e != ']') {
            found |= (p[i]..=p[i + 2]).contains(&c);
            i += 3;
        } else {
            found |= p[i] == c;
            i += 1;
        }
    }
    // an unclosed bracket is just a bracket
    if i >= p.len() {
        return (c == '[').then_some(at + 1);
    }
    (found != turned).then_some(i + 1)
}

/// A picker that is open.
pub struct Picking {
    child: Child,
}
impl Picking {
    /// Open the picker. `program` is normally [`program`].
    pub fn start_with(program: &Path, r: &Request) -> Result<Picking, String> {
        let child = Command::new(program).args(r.args()).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(|e| format!("The file picker could not be opened: {e}"))?;
        Ok(Picking { child })
    }
    pub fn start(r: &Request) -> Result<Picking, String> {
        Picking::start_with(&program(), r)
    }
    /// `None` while it is still open; then what was chosen (`None` inside: cancelled).
    pub fn poll(&mut self) -> Option<Option<Answer>> {
        let status = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(s)) => s,
            Err(_) => return Some(None),
        };
        let mut out = String::new();
        if let Some(mut o) = self.child.stdout.take() {
            let _ = o.read_to_string(&mut out);
        }
        Some(status.success().then(|| out.lines().rev().find_map(|l| serde_json::from_str::<Answer>(l).ok())).flatten().filter(|a| !a.uris.is_empty()))
    }
    /// Close it (the question was withdrawn).
    pub fn cancel(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Drop for Picking {
    fn drop(&mut self) {
        // asking ends with whoever asked
        self.cancel();
    }
}
/// Files, beside the running program (or what `GLASS_PICKER` names).
pub fn program() -> PathBuf {
    std::env::var_os("GLASS_PICKER").map_or_else(|| crate::beside_program("glass-files").into(), PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_request_survives_the_command_line_and_answers_come_back() {
        let r = Request { mode: Mode::Save, multiple: true, title: "Save a copy".into(), accept: "Save".into(), name: "a b.txt".into(), dir: Some("/tmp/x y".into()), filters: vec![Filter::new("Text", &["*.txt", "text/*"]), Filter::new("All", &["*"])], filter: 1 };
        let a = r.args();
        assert_eq!(a[0], "--pick");
        assert_eq!(Request::parse(a.into_iter().skip(1)).unwrap(), r);
        assert!(Request::parse(["nonsense".into()].into_iter()).is_err());
        let paths = vec![PathBuf::from("/tmp/a b#?.wav"), PathBuf::from("/tmp/é")];
        let back = Answer::of(&paths, 0);
        assert!(back.uris[0].starts_with("file:///tmp/a%20b%23%3F"), "{:?}", back.uris);
        assert_eq!(back.paths(), paths);
    }
    #[test]
    fn kinds_of_file_are_recognised() {
        let m = |p: &[&str], n: &str| matches(&p.iter().map(|s| s.to_string()).collect::<Vec<_>>(), n);
        assert!(m(&["*.png"], "A.PNG") && m(&["*.[jJ][pP][gG]"], "x.jpg") && m(&["*"], "anything") && m(&["data-??.csv"], "data-07.csv"));
        assert!(!m(&["*.png"], "a.png.txt") && !m(&["a[!b]c"], "abc") && m(&["a[!b]c"], "axc") && m(&["[a-c]*"], "beta") && !m(&["[a-c]*"], "delta"));
        assert!(m(&["image/*"], "x.jpeg") && m(&["text/plain"], "notes.txt") && !m(&["audio/*"], "x.jpeg") && m(&["*/*"], "x"));
        assert!(!m(&[], "x") && m(&["*a*b*"], "xxaxxbxx") && !m(&["*a*b*"], "ba"));
    }
}
