//! What surrounds the terminal: events the running session reports (through its hooks and status line), past sessions,
//! the commands that can be typed, and the project's memory files.
use serde_json::Value;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub file: PathBuf,
    pub created: bool,
    /// ('+', '-' or ' ', text)
    pub lines: Vec<(char, String)>,
    pub added: usize,
    pub removed: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: String,
    pub text: String,
    /// "pending", "in_progress" or "completed"
    pub status: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Working,
    /// Waiting for the user, with what it said.
    Attention(String),
    Ended,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limit {
    /// Percent used.
    pub used: f32,
    /// Seconds since 1970 when it starts again.
    pub resets: Option<u64>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub model: String,
    pub model_id: String,
    pub effort: String,
    pub version: String,
    /// Percent of the context window used, tokens in it, and its size.
    pub context: Option<(f32, u64, u64)>,
    pub session: Option<Limit>,
    pub week: Option<Limit>,
}

#[derive(Default)]
pub struct Live {
    pub state: State,
    /// Files edited in this session, newest first.
    pub edits: Vec<Edit>,
    pub tasks: Vec<Task>,
    pub status: Status,
    offset: u64,
    status_seen: Option<SystemTime>,
}

const MAX_LINES: usize = 1200;

fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").chars().take(300).collect()
}

/// Read what the status line was told.
pub fn parse_status(v: &Value) -> Status {
    let limit = |names: &[&str]| -> Option<Limit> {
        let l = names.iter().map(|n| &v["rate_limits"][n]).find(|l| l.is_object())?;
        let used = number(&l["used_percentage"]).or_else(|| number(&l["utilization"]))?;
        Some(Limit { used: used.clamp(0.0, 100.0) as f32, resets: number(&l["resets_at"]).filter(|n| *n > 0.0).map(|n| n as u64) })
    };
    let w = &v["context_window"];
    let size = number(&w["context_window_size"]).unwrap_or(0.0) as u64;
    let in_use: u64 = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"].iter().filter_map(|k| number(&w["current_usage"][k])).map(|n| n as u64).sum();
    let used = number(&w["used_percentage"]).map(|u| u as f32).or_else(|| (size > 0).then(|| in_use as f32 * 100.0 / size as f32));
    Status {
        model: text(&v["model"]["display_name"]),
        model_id: text(&v["model"]["id"]),
        effort: v["effort"]["level"].as_str().or_else(|| v["effort"].as_str()).unwrap_or("").to_string(),
        version: text(&v["version"]),
        context: used.map(|u| {
            let tokens = if in_use > 0 { in_use } else { (u as f64 / 100.0 * size as f64) as u64 };
            (u.clamp(0.0, 100.0), tokens, size)
        }),
        session: limit(&["five_hour", "session"]),
        week: limit(&["seven_day", "weekly_all", "weekly"]),
    }
}

impl Live {
    /// Take in one reported event.
    pub fn event(&mut self, v: &Value) {
        match v["e"].as_str().unwrap_or("") {
            "state" => {
                self.state = match v["s"].as_str().unwrap_or("") {
                    "working" => State::Working,
                    "attention" => State::Attention(text(&v["msg"])),
                    "ended" => State::Ended,
                    _ => State::Idle,
                }
            }
            "start" => {
                self.edits.clear();
                self.tasks.clear();
                self.state = State::Idle;
            }
            "edit" => {
                let file = PathBuf::from(v["file"].as_str().unwrap_or(""));
                if file.as_os_str().is_empty() {
                    return;
                }
                let mut e = match self.edits.iter().position(|e| e.file == file) {
                    Some(i) => self.edits.remove(i),
                    None => Edit { file, created: v["new"].as_bool().unwrap_or(false), ..Default::default() },
                };
                if !e.lines.is_empty() {
                    e.lines.push((' ', "⋯".into()));
                }
                for (key, mark) in [("del", '-'), ("add", '+')] {
                    for l in v[key].as_array().into_iter().flatten().filter_map(Value::as_str) {
                        e.lines.push((mark, l.to_string()));
                    }
                }
                e.added += v["added"].as_u64().unwrap_or(0) as usize;
                e.removed += v["removed"].as_u64().unwrap_or(0) as usize;
                let extra = e.lines.len().saturating_sub(MAX_LINES);
                e.lines.drain(..extra);
                self.edits.insert(0, e);
                self.edits.truncate(100);
            }
            // the whole list at once
            "todos" => {
                self.tasks = v["list"].as_array().into_iter().flatten().enumerate().map(|(i, t)| Task { id: i.to_string(), text: text(&t[0]), status: text(&t[1]) }).take(100).collect();
            }
            // one task made or changed
            "task" => {
                let id = text(&v["id"]);
                let (subject, status) = (text(&v["subject"]), text(&v["status"]));
                let room = self.tasks.len() < 100;
                match self.tasks.iter_mut().find(|t| t.id == id) {
                    Some(t) => {
                        if !subject.is_empty() {
                            t.text = subject;
                        }
                        if !status.is_empty() {
                            t.status = status;
                        }
                    }
                    None if !subject.is_empty() && room => self.tasks.push(Task { id, text: subject, status: if status.is_empty() { "pending".into() } else { status } }),
                    None => {}
                }
                self.tasks.retain(|t| t.status != "deleted");
            }
            _ => {}
        }
    }
    /// Read anything new in the run folder. Returns whether something changed, and the states passed through.
    pub fn poll(&mut self, run: &Path) -> (bool, Vec<State>) {
        let mut changed = false;
        let mut states = vec![];
        if let Ok(mut f) = std::fs::File::open(run.join("events.jsonl")) {
            if f.seek(SeekFrom::Start(self.offset)).is_ok() {
                let mut r = BufReader::new(f);
                let mut line = String::new();
                // only whole lines; a half-written one is read next time
                while r.read_line(&mut line).is_ok_and(|n| n > 0) && line.ends_with('\n') {
                    self.offset += line.len() as u64;
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        let before = self.state.clone();
                        self.event(&v);
                        if self.state != before {
                            states.push(self.state.clone());
                        }
                        changed = true;
                    }
                    line.clear();
                }
            }
        }
        let path = run.join("status.json");
        let seen = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if seen.is_some() && seen != self.status_seen {
            self.status_seen = seen;
            if let Some(v) = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                self.status = parse_status(&v);
                changed = true;
            }
        }
        (changed, states)
    }
}

// ------------------------------------------------------------------ sessions
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub folder: PathBuf,
    pub changed: u64,
}

/// Claude Code's own folder.
pub fn claude_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".claude"))
}
fn part(path: &Path, from_end: bool) -> String {
    const N: u64 = 96 * 1024;
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    if from_end {
        let len = f.metadata().map_or(0, |m| m.len());
        let _ = f.seek(SeekFrom::Start(len.saturating_sub(N)));
    }
    let mut buf = vec![];
    let _ = f.take(N).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}
fn first_words(v: &Value) -> Option<String> {
    let content = &v["message"]["content"];
    let s = content.as_str().map(str::to_string).or_else(|| content.as_array()?.iter().find_map(|b| b["text"].as_str().map(str::to_string)))?;
    let s = s.trim();
    // skip what the tool itself puts in
    (!s.is_empty() && !s.starts_with('<') && !s.starts_with("Caveat:")).then(|| s.split_whitespace().take(14).collect::<Vec<_>>().join(" "))
}
/// A session from its transcript file: its title, folder and age.
pub fn read_session(path: &Path) -> Option<Session> {
    let id = path.file_stem()?.to_str()?.to_string();
    let changed = std::fs::metadata(path).ok()?.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    let (head, tail) = (part(path, false), part(path, true));
    let parse = |t: &str| t.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect::<Vec<_>>();
    let (head, tail) = (parse(&head), parse(&tail));
    let folder = head.iter().chain(&tail).find_map(|v| v["cwd"].as_str())?.into();
    let named = tail.iter().chain(&head).rev().find_map(|v| match v["type"].as_str() {
        Some("ai-title") => v["aiTitle"].as_str().map(str::to_string),
        Some("custom-title") => v["customTitle"].as_str().map(str::to_string),
        Some("summary") => v["summary"].as_str().map(str::to_string),
        _ => None,
    });
    let title = named.or_else(|| head.iter().filter(|v| v["type"] == "user" && v["isMeta"] != true).find_map(first_words))?;
    Some(Session { id, title: title.chars().take(120).collect(), folder, changed })
}
/// The most recently used sessions.
pub fn sessions(root: &Path, most: usize) -> Vec<Session> {
    let mut files: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(root.join("projects")).into_iter().flatten().flatten().flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten()).filter(|f| f.path().extension().is_some_and(|e| e == "jsonl")).filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.iter().take(most * 2).filter_map(|f| read_session(&f.1)).take(most).collect()
}
pub fn ago(then: u64, now: u64) -> String {
    let s = now.saturating_sub(then);
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", s / 60),
        3600..86_400 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86_400),
    }
}

// ------------------------------------------------------------------ commands and files
pub const BUILT_IN: [(&str, &str); 20] = [
    ("/compact", "Make room: summarise the conversation"),
    ("/clear", "Start a new conversation"),
    ("/resume", "Pick up an earlier conversation"),
    ("/rename", "Name this conversation"),
    ("/rewind", "Go back to an earlier point"),
    ("/export", "Save the conversation to a file"),
    ("/plan", "Plan before changing anything"),
    ("/review", "Review changes"),
    ("/init", "Write a CLAUDE.md for this folder"),
    ("/context", "What fills the context"),
    ("/usage", "Plan limits and usage"),
    ("/model", "Choose the model"),
    ("/effort", "Choose how hard it thinks"),
    ("/memory", "Edit memory files"),
    ("/permissions", "What may run without asking"),
    ("/agents", "Subagents"),
    ("/hooks", "Hooks"),
    ("/mcp", "Connected tool servers"),
    ("/doctor", "Check the installation"),
    ("/login", "Sign in"),
];
/// Commands that need words after them: they are typed without Enter.
pub fn wants_words(command: &str) -> bool {
    ["/rename", "/export", "/memory", "/add-dir"].contains(&command)
}

/// The user's and the project's own commands and skills: (command, where it is from).
pub fn custom_commands(claude: &Path, folder: &Path) -> Vec<(String, String)> {
    fn walk(dir: &Path, prefix: &str, from: &str, out: &mut Vec<(String, String)>, depth: u8) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten().take(300) {
            let p = e.path();
            let Some(name) = p.file_stem().and_then(|n| n.to_str()) else { continue };
            if !name.chars().all(|c| c.is_alphanumeric() || "-_".contains(c)) {
                continue;
            }
            if p.is_dir() && depth < 2 {
                walk(&p, &format!("{prefix}{name}:"), from, out, depth + 1);
            } else if p.extension().is_some_and(|x| x == "md") {
                out.push((format!("/{prefix}{name}"), from.to_string()));
            }
        }
    }
    let mut out = vec![];
    walk(&folder.join(".claude/commands"), "", "This project", &mut out, 0);
    walk(&claude.join("commands"), "", "Yours", &mut out, 0);
    for (dir, from) in [(folder.join(".claude/skills"), "Project skill"), (claude.join("skills"), "Your skill")] {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten().take(300) {
            if e.path().join("SKILL.md").is_file() {
                if let Some(n) = e.file_name().to_str() {
                    out.push((format!("/{n}"), from.to_string()));
                }
            }
        }
    }
    let mut seen = HashSet::new();
    out.retain(|c| seen.insert(c.0.clone()));
    out.sort();
    out
}
/// The memory files that apply in a folder, with their line counts.
pub fn memory_files(claude: &Path, folder: &Path) -> Vec<(PathBuf, usize)> {
    [folder.join("CLAUDE.md"), folder.join("AGENTS.md"), folder.join(".claude/CLAUDE.md"), folder.join("README.md"), claude.join("CLAUDE.md")]
        .into_iter()
        .filter(|p| p.metadata().is_ok_and(|m| m.is_file() && m.len() < 2 << 20))
        .filter_map(|p| {
            let n = std::fs::read_to_string(&p).ok()?.lines().count();
            Some((p, n))
        })
        .collect()
}
