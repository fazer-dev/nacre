//! The window: the terminal in the middle, files / commands / sessions / settings on the left, the model, context,
//! limits and tasks on the right.
use crate::data::{self, Live, Session, State};
use crate::hooks;
use crate::improve::{self, Freedom};
use glass_ui::picker::{self, Picking};
use crate::term::{BACKGROUND, Terminal};
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::field::{Field, wrap};
use glass_ui::sound::{self, Sfx};
use glass_ui::{Canvas, Face, Rect, Settings, Tokens};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

const ORANGE: [u8; 4] = [224, 128, 92, 255];
const TEXT: [u8; 4] = [236, 230, 222, 255];
const DIM: [u8; 4] = [154, 146, 138, 255];
const GREEN: [u8; 4] = [120, 196, 130, 255];
const RED: [u8; 4] = [232, 110, 100, 255];
const PANEL: [u8; 4] = [255, 244, 232, 12];

/// (name, what to type)
pub const MODELS: [(&str, &str); 4] = [("Opus 5.5", "claude-opus-5-5"), ("Sonnet 5.5", "claude-sonnet-5-5"), ("Haiku 5.5", "claude-haiku-5-5"), ("Fable 5.2", "claude-fable-5-2")];
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pane {
    Files,
    Commands,
    Sessions,
    Settings,
    /// Work on the desktop itself.
    Improve,
}
#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Terminal,
    Filter,
    Folder,
    /// The words saying what to improve.
    Wish,
}
/// Something that ends the running session, waiting for a yes.
#[derive(Clone, Debug, PartialEq)]
pub enum Confirm {
    Close,
    Start(Vec<String>, PathBuf),
    /// Put back a saved build.
    Restore(PathBuf),
}

/// What an improvement session started from.
pub struct Improving {
    head: Option<String>,
    installed: Option<SystemTime>,
    /// Changes committed since it began, and whether a new build was installed.
    pub commits: Vec<String>,
    pub new_build: bool,
    looked: Instant,
}

pub struct App {
    command: String,
    program: PathBuf,
    run: PathBuf,
    pub folder: PathBuf,
    pub term: Option<Terminal>,
    pub error: Option<String>,
    pub live: Live,
    polled: Instant,
    pub pane: Pane,
    /// Open diff tabs, and the one shown (none: the terminal).
    pub tabs: Vec<PathBuf>,
    pub tab: Option<PathBuf>,
    pub sessions: Option<Vec<Session>>,
    listing: Option<Receiver<Vec<Session>>>,
    pub commands: Vec<(String, String)>,
    memory: Vec<(PathBuf, usize)>,
    pub pinned: Vec<String>,
    pub signed_in: Option<bool>,
    auth: Option<Receiver<bool>>,
    pub confirm: Option<Confirm>,
    closing: bool,
    pub filter: Field,
    pub folder_field: Field,
    focus: Focus,
    models_open: bool,
    /// Keys still to be typed, a moment apart (a command, then Enter).
    pending: Option<(Instant, Vec<u8>)>,
    active: Instant,
    diff_scroll: f32,
    side_scroll: f32,
    right_scroll: f32,
    selecting: bool,
    /// The pointer is held down in a text box, selecting.
    in_field: Option<Focus>,
    last_click: Option<(Instant, f32, f32)>,
    mouse: (f32, f32),
    term_area: Rect,
    hits: Vec<(String, Rect)>,
    requests: Vec<Request>,
    /// Improve Nacre: what to change, how freely, where the source is, and the build's whereabouts.
    pub wish: Field,
    pub freedom: Freedom,
    pub source: Option<PathBuf>,
    pub prefix: PathBuf,
    pub improving: Option<Improving>,
    /// The source's standing with its shared repository, as last looked at.
    pub shared: Option<improve::Shared>,
    pub feedback_open: usize,
    pub notice: Option<String>,
    /// The picker is open: choosing the source, or (true) the working folder.
    choosing: Option<(bool, Picking)>,
    /// The file picker (tests use a stand-in).
    pub picker: PathBuf,
}

fn on_path(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    std::env::var("PATH").unwrap_or_default().split(':').any(|d| Path::new(d).join(program).is_file())
}
fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}
fn short(p: &Path) -> String {
    match p.strip_prefix(home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    }
}
fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}
fn thousands(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{}k", (n + 500) / 1000),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}
pub fn until(then: u64, now: u64) -> String {
    let s = then.saturating_sub(now);
    match s {
        0 => "now".into(),
        1..3600 => format!("in {}m", s.div_ceil(60)),
        3600..86_400 => format!("in {}h {}m", s / 3600, s % 3600 / 60),
        _ => format!("in {}d {}h", s / 86_400, s % 86_400 / 3600),
    }
}
fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
fn prefs_file() -> PathBuf {
    glass_ui::settings::config_dir().join("claude.json")
}

impl App {
    pub fn new(command: String, program: PathBuf, run: PathBuf, folder: Option<PathBuf>) -> App {
        let saved: serde_json::Value = std::fs::read_to_string(prefs_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let pinned = saved["pinned"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_else(|| ["/compact", "/plan", "/context", "/usage"].map(String::from).to_vec());
        let folder = folder.or_else(|| saved["folder"].as_str().map(PathBuf::from)).filter(|f| f.is_dir()).unwrap_or_else(home);
        let mut app = App { command, program, run, folder, term: None, error: None, live: Live::default(), polled: Instant::now(), pane: Pane::Files, tabs: vec![], tab: None, sessions: None, listing: None, commands: vec![], memory: vec![], pinned, signed_in: None, auth: None, confirm: None, closing: false, filter: Field::new("", false), folder_field: Field::new("", false), focus: Focus::Terminal, models_open: false, pending: None, active: Instant::now(), diff_scroll: 0.0, side_scroll: 0.0, right_scroll: 0.0, selecting: false, in_field: None, last_click: None, mouse: (-1.0, -1.0), term_area: Rect::new(0.0, 0.0, 0.0, 0.0), hits: vec![], requests: vec![], wish: Field::new("", true), freedom: Freedom::from_word(saved["freedom"].as_str().unwrap_or("")), source: None, prefix: improve::prefix(&home()), improving: None, shared: None, feedback_open: 0, notice: None, choosing: None, picker: picker::program() };
        app.source = improve::find_source(saved["source"].as_str().map(Path::new), &app.prefix, &home());
        app.look();
        app.check_sign_in();
        app
    }
    fn save(&self) {
        let v = serde_json::json!({"pinned": self.pinned, "folder": self.folder.display().to_string(), "freedom": self.freedom.word(), "source": self.source.as_ref().map(|s| s.display().to_string())});
        let file = prefs_file();
        if let Some(d) = file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(file, v.to_string());
    }
    /// Read the project's commands and memory files again.
    fn look(&mut self) {
        let claude = data::claude_dir();
        self.commands = data::custom_commands(&claude, &self.folder);
        self.memory = data::memory_files(&claude, &self.folder);
        self.folder_field.set(&self.folder.display().to_string());
    }
    pub fn list_sessions(&mut self) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(data::sessions(&data::claude_dir(), 60));
        });
        self.listing = Some(rx);
    }
    fn check_sign_in(&mut self) {
        if !on_path(&self.command) {
            return;
        }
        let (tx, rx) = channel();
        let command = self.command.clone();
        std::thread::spawn(move || {
            let out = std::process::Command::new(command).args(["auth", "status", "--json"]).stdin(std::process::Stdio::null()).output();
            if let Some(v) = out.ok().and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok()) {
                if let Some(b) = v["loggedIn"].as_bool() {
                    let _ = tx.send(b);
                }
            }
        });
        self.auth = Some(rx);
    }
    fn running(&self) -> bool {
        self.term.as_ref().is_some_and(|t| t.exited.is_none())
    }
    /// Start a session here (`args`: more words for `claude`, such as --resume).
    pub fn start(&mut self, args: Vec<String>) {
        self.term = None;
        (self.error, self.pending, self.tab, self.confirm) = (None, None, None, None);
        self.tabs.clear();
        self.live = Live::default();
        self.focus = Focus::Terminal;
        for f in ["events.jsonl", "status.json"] {
            let _ = std::fs::remove_file(self.run.join(f));
        }
        if !on_path(&self.command) {
            self.error = Some("Claude Code is not installed (the `claude` command was not found). Install it from Anthropic's instructions at code.claude.com, then press New session.".into());
            return;
        }
        let signing_in = args.first().is_some_and(|a| a == "auth");
        let mut argv = vec![self.command.clone()];
        if !signing_in {
            let settings = self.run.join("settings.json");
            if let Err(e) = std::fs::write(&settings, hooks::settings(&self.program, &self.run).to_string()) {
                self.error = Some(format!("{}: {e}", settings.display()));
                return;
            }
            argv.extend(["--settings".to_string(), settings.display().to_string()]);
        }
        argv.extend(args);
        match Terminal::spawn(&argv, &self.folder, &[], 100, 30) {
            Ok(t) => self.term = Some(t),
            Err(e) => self.error = Some(e),
        }
        self.active = Instant::now();
    }
    /// Start another session, asking first if one is busy.
    pub fn ask_start(&mut self, args: Vec<String>, folder: PathBuf) {
        if self.running() && self.live.state == State::Working {
            self.confirm = Some(Confirm::Start(args, folder));
        } else {
            self.folder = folder;
            self.look();
            self.save();
            self.start(args);
        }
    }
    /// The Feedback program installed beside this one.
    fn feedback_program(&self) -> PathBuf {
        self.prefix.join("bin/glass-feedback")
    }
    /// Show the Improve pane, reading what it shows.
    pub fn show_improve(&mut self) {
        self.pane = Pane::Improve;
        self.side_scroll = 0.0;
        self.shared = self.source.as_deref().and_then(improve::shared);
        let book = glass_ui::settings::config_dir().join("feedback.json");
        let v: serde_json::Value = std::fs::read_to_string(book).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        self.feedback_open = v.as_array().or_else(|| v["items"].as_array()).map_or(0, |a| a.iter().filter(|i| i["status"].as_str() == Some("Open")).count());
    }
    /// Start working on the desktop: the working build is saved first, then Claude Code opens in the source.
    pub fn improve(&mut self, task: improve::Task) {
        self.show_improve();
        let Some(source) = self.source.clone() else {
            self.notice = Some("Choose the folder holding Nacre's source first.".into());
            return;
        };
        if matches!(&task, improve::Task::Change(w) if w.trim().is_empty()) {
            self.notice = Some("Write what you would like changed, then press the button.".into());
            self.focus = Focus::Wish;
            return;
        }
        if self.running() && self.live.state == State::Working {
            self.notice = Some("A session is still working. Let it finish, or close it with New session.".into());
            return;
        }
        if !on_path(&self.command) {
            return self.start(vec![]);
        }
        // without a saved build there is no way back, so nothing starts
        let stamp = chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string();
        if let Err(e) = improve::save_build(&self.prefix, &stamp) {
            self.notice = Some(e);
            return;
        }
        let args = improve::arguments(&task, self.freedom, &self.feedback_program());
        self.improving = Some(Improving { head: improve::head(&source), installed: improve::installed_at(&self.prefix), commits: vec![], new_build: false, looked: Instant::now() });
        self.folder = source;
        self.look();
        self.save();
        self.start(args);
        if matches!(task, improve::Task::Change(_)) {
            self.wish.set("");
        }
        self.notice = Some("Working. The build you have now was saved first.".into());
    }
    /// Get changes from the shared repository, or send this computer's, in the terminal (it may ask for a password).
    pub fn sync_source(&mut self, what: &str) {
        let Some(source) = self.source.clone() else { return };
        if self.running() && self.live.state == State::Working {
            self.notice = Some("A session is still working. Let it finish first.".into());
            return;
        }
        // the programs replaced by an update are saved by the tool itself
        let argv: Vec<String> = vec!["bash".into(), source.join("tools/nacre-source").display().to_string(), what.into()];
        (self.error, self.pending, self.tab, self.confirm) = (None, None, None, None);
        self.tabs.clear();
        self.live = Live::default();
        self.improving = None;
        self.focus = Focus::Terminal;
        match Terminal::spawn(&argv, &source, &[("NACRE_SOURCE".to_string(), source.display().to_string())], 100, 30) {
            Ok(t) => self.term = Some(t),
            Err(e) => (self.term, self.error) = (None, Some(e)),
        }
        self.notice = Some(if what == "update" { "Getting changes. Watch the terminal." } else { "Sending. Watch the terminal." }.into());
        self.active = Instant::now();
    }
    /// Notice new commits and a new build while an improvement runs.
    fn watch_improvement(&mut self) -> bool {
        let (Some(i), Some(source)) = (self.improving.as_mut(), self.source.as_ref()) else { return false };
        if i.looked.elapsed() < Duration::from_secs(3) {
            return false;
        }
        i.looked = Instant::now();
        let commits = i.head.as_deref().map(|h| improve::commits_since(source, h)).unwrap_or_default();
        let new_build = improve::installed_at(&self.prefix) != i.installed;
        let changed = commits != i.commits || new_build != i.new_build;
        if new_build && !i.new_build {
            sound::cue(Sfx::Success);
        }
        (i.commits, i.new_build) = (commits, new_build);
        changed
    }
    fn choose_source(&mut self) {
        let r = picker::Request { mode: picker::Mode::Folder, title: "Where is Nacre's source?".into(), accept: "Choose".into(), dir: self.source.clone().or_else(|| Some(home())), ..Default::default() };
        match Picking::start_with(&self.picker, &r) {
            Ok(p) => self.choosing = Some((false, p)),
            Err(e) => self.notice = Some(e),
        }
    }
    fn choose_folder(&mut self) {
        let r = picker::Request::folder("Choose the working folder").from_typed(self.folder_field.text());
        match Picking::start_with(&self.picker, &r) {
            Ok(p) => (self.choosing, self.notice) = (Some((true, p)), None),
            Err(e) => self.notice = Some(e),
        }
    }
    /// Type a command into the session: the words, then Enter a moment later (unless it wants more words).
    pub fn command(&mut self, command: &str) {
        let more = data::wants_words(command);
        let Some(t) = self.term.as_mut().filter(|t| t.exited.is_none()) else { return };
        t.write(if more { format!("{command} ") } else { command.to_string() }.into_bytes());
        if !more {
            self.pending = Some((Instant::now() + Duration::from_millis(150), b"\r".to_vec()));
        }
        self.tab = None;
        self.focus = Focus::Terminal;
    }
    pub fn open_diff(&mut self, file: &Path) {
        if !self.tabs.iter().any(|t| t == file) {
            self.tabs.push(file.to_path_buf());
        }
        self.tab = Some(file.to_path_buf());
        self.diff_scroll = 0.0;
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(t) = self.term.as_mut() {
            if t.poll() {
                changed = true;
                self.active = Instant::now();
            }
            if let Some(text) = t.copied.take() {
                self.requests.push(Request::Copy(text));
            }
        }
        if self.pending.as_ref().is_some_and(|p| Instant::now() >= p.0) {
            if let (Some((_, bytes)), Some(t)) = (self.pending.take(), self.term.as_ref()) {
                t.write(bytes);
            }
        }
        if self.polled.elapsed() >= Duration::from_millis(150) {
            self.polled = Instant::now();
            let before = self.live.state.clone();
            let (new, states) = self.live.poll(&self.run);
            changed |= new;
            for s in states {
                match s {
                    State::Attention(_) => sound::cue(Sfx::Notify),
                    State::Idle if before == State::Working => sound::cue(Sfx::Success),
                    _ => {}
                }
            }
        }
        if let Some(Ok(list)) = self.listing.as_ref().map(Receiver::try_recv) {
            self.sessions = Some(list);
            self.listing = None;
            changed = true;
        }
        if let Some(Ok(b)) = self.auth.as_ref().map(Receiver::try_recv) {
            self.signed_in = Some(b);
            self.auth = None;
            changed = true;
        }
        if let Some(answer) = self.choosing.as_mut().and_then(|c| c.1.poll()) {
            let folder = self.choosing.take().is_some_and(|c| c.0);
            changed = true;
            if let Some(p) = answer.and_then(|a| a.paths().into_iter().next()) {
                if folder {
                    self.folder_field.set(&p.display().to_string());
                    self.focus = Focus::Folder;
                } else if improve::is_source(&p) {
                    self.source = Some(p);
                    self.notice = None;
                    self.save();
                } else {
                    self.notice = Some("That folder does not hold Nacre's source (no tools/install.sh and crates there).".into());
                }
            }
        }
        changed |= self.watch_improvement();
        changed
    }

    // ------------------------------------------------------------------ drawing
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| h.1)
    }
    fn hover(&self, r: Rect) -> bool {
        r.contains(self.mouse.0, self.mouse.1)
    }
    fn button(&mut self, c: &mut Canvas, name: &str, r: Rect, label: &str, primary: bool) {
        c.cursor_area(r, "pointer");
        let fill = if primary { ORANGE } else { [255, 244, 232, if self.hover(r) { 40 } else { 22 }] };
        c.fill_rrect(r, 8.0, fill);
        if self.hover(r) {
            c.stroke_rrect(r.inset(0.5), 8.0, 1.0, [255, 244, 232, 110]);
        }
        let label = c.ellipsize(label, 12.0, true, r.w - 8.0);
        let w = c.text_width(&label, 12.0, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.0, &label, 12.0, true, if primary { [28, 16, 10, 255] } else { TEXT });
        self.hits.push((name.to_string(), r));
    }
    /// A clickable row of up to two lines.
    fn row(&mut self, c: &mut Canvas, name: &str, r: Rect, title: &str, sub: &str, lit: bool) {
        c.cursor_area(r, "pointer");
        if lit {
            c.fill_rrect(r, 8.0, [224, 128, 92, 48]);
        } else if self.hover(r) {
            c.fill_rrect(r, 8.0, [255, 244, 232, 20]);
        }
        let title = c.ellipsize(title, 12.5, false, r.w - 16.0);
        c.text(r.x + 8.0, r.y + if sub.is_empty() { r.h / 2.0 + 4.0 } else { 15.0 }, &title, 12.5, false, TEXT);
        if !sub.is_empty() {
            let sub = c.ellipsize(sub, 11.0, false, r.w - 16.0);
            c.text(r.x + 8.0, r.y + 30.0, &sub, 11.0, false, DIM);
        }
        self.hits.push((name.to_string(), r));
    }
    fn heading(c: &mut Canvas, x: f32, y: &mut f32, text: &str) {
        c.text(x, *y + 12.0, &text.to_uppercase(), 10.5, true, DIM);
        *y += 22.0;
    }
    fn para(c: &mut Canvas, x: f32, y: &mut f32, w: f32, text: &str, color: [u8; 4]) {
        for (a, b) in wrap(text, w, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 12.0, false)) {
            c.text(x, *y + 12.0, &text[a..b], 12.0, false, color);
            *y += 17.0;
        }
        *y += 6.0;
    }
    fn icon(c: &mut Canvas, pane: Pane, r: Rect, color: [u8; 4]) {
        let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        match pane {
            Pane::Files => {
                c.stroke_rrect(Rect::new(x - 7.0, y - 9.0, 14.0, 18.0), 3.0, 1.5, color);
                for k in 0..3 {
                    c.line(x - 3.5, y - 3.5 + k as f32 * 4.0, x + 3.5, y - 3.5 + k as f32 * 4.0, 1.2, color);
                }
            }
            Pane::Commands => {
                c.polyline(&[(x - 8.0, y - 6.0), (x - 2.0, y), (x - 8.0, y + 6.0)], 1.8, color);
                c.line(x + 1.0, y + 6.0, x + 8.0, y + 6.0, 1.8, color);
            }
            Pane::Improve => {
                // a spark: something made better
                for (dx, dy, s) in [(-1.5f32, 1.0f32, 8.5f32), (5.5, -5.5, 4.0)] {
                    let (x, y) = (x + dx, y + dy);
                    c.fill_poly(&[(x, y - s), (x + s * 0.26, y - s * 0.26), (x + s, y), (x + s * 0.26, y + s * 0.26), (x, y + s), (x - s * 0.26, y + s * 0.26), (x - s, y), (x - s * 0.26, y - s * 0.26)], color);
                }
            }
            Pane::Sessions => {
                c.stroke_rrect(Rect::new(x - 8.0, y - 8.0, 16.0, 16.0), 8.0, 1.6, color);
                c.polyline(&[(x, y - 5.0), (x, y), (x + 4.0, y + 2.0)], 1.5, color);
            }
            Pane::Settings => {
                for (k, at) in [-0.4f32, 0.3, -0.1].iter().enumerate() {
                    let ly = y - 6.0 + k as f32 * 6.0;
                    c.line(x - 8.0, ly, x + 8.0, ly, 1.4, color);
                    c.fill_circle(x + at * 12.0, ly, 2.6, color);
                }
            }
        }
    }
    fn draw(&mut self, c: &mut Canvas) {
        let (w, h) = c.logical_size();
        c.clear();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, [24, 20, 18, 232]);
        self.hits.clear();
        self.draw_header(c, w);
        let top = 46.0;
        // icons, a pane when there is room, the terminal, and the figures when there is room
        let left = if w >= 700.0 { 250.0 } else { 0.0 };
        let right = if w >= 1020.0 { 266.0 } else { 0.0 };
        for (i, pane) in [Pane::Files, Pane::Commands, Pane::Sessions, Pane::Settings, Pane::Improve].into_iter().enumerate() {
            let r = Rect::new(8.0, top + i as f32 * 44.0, 38.0, 38.0);
            let on = self.pane == pane && left > 0.0;
            c.fill_rrect(r, 10.0, if on { [224, 128, 92, 55] } else if self.hover(r) { [255, 244, 232, 24] } else { [0, 0, 0, 0] });
            if on {
                c.fill_rrect(Rect::new(r.x - 5.0, r.y + 10.0, 3.0, 18.0), 1.5, ORANGE);
            }
            Self::icon(c, pane, r, if on { ORANGE } else { DIM });
            if pane == Pane::Files && !self.live.edits.is_empty() {
                let n = self.live.edits.len().min(99).to_string();
                let nw = c.text_width(&n, 9.5, true) + 8.0;
                c.fill_rrect(Rect::new(r.right() - nw + 2.0, r.y - 1.0, nw, 14.0), 7.0, ORANGE);
                c.text(r.right() - nw + 6.0, r.y + 9.5, &n, 9.5, true, [28, 16, 10, 255]);
            }
            self.hits.push((format!("pane:{pane:?}"), r));
        }
        if left > 0.0 {
            let area = Rect::new(52.0, top, left, h - top - 8.0);
            self.draw_side(c, area);
        }
        let cx = 52.0 + if left > 0.0 { left + 8.0 } else { 0.0 };
        let center = Rect::new(cx, top, (w - cx - 8.0 - if right > 0.0 { right + 8.0 } else { 0.0 }).max(60.0), (h - top - 8.0).max(60.0));
        self.draw_center(c, center);
        if right > 0.0 {
            self.draw_right(c, Rect::new(w - right - 8.0, top, right, h - top - 8.0));
        }
        if self.confirm.is_some() {
            self.draw_confirm(c, w, h);
        }
    }
    fn draw_header(&mut self, c: &mut Canvas, w: f32) {
        // a small spark in a rounded tile
        let tile = Rect::new(12.0, 10.0, 26.0, 26.0);
        c.fill_rrect(tile, 8.0, ORANGE);
        c.polyline(&[(18.0, 18.0), (24.0, 23.0), (18.0, 28.0)], 2.2, [28, 16, 10, 255]);
        c.line(26.0, 29.0, 33.0, 29.0, 2.2, [28, 16, 10, 255]);
        c.text(48.0, 28.0, "Claude Studio", 15.0, true, TEXT);
        let x = 48.0 + c.text_width("Claude Studio", 15.0, true) + 14.0;
        let (label, color) = match (&self.live.state, self.running()) {
            (_, false) => ("Not running".to_string(), DIM),
            (State::Working, _) => ("Working".into(), ORANGE),
            (State::Attention(m), _) => (if m.is_empty() { "Needs you".into() } else { m.clone() }, [244, 200, 90, 255]),
            _ => ("Ready".into(), GREEN),
        };
        let room = (w - x - 140.0).max(0.0);
        if room > 60.0 {
            let label = c.ellipsize(&label, 11.5, true, (room * 0.6).min(360.0));
            let pill = Rect::new(x, 13.0, c.text_width(&label, 11.5, true) + 28.0, 21.0);
            c.fill_rrect(pill, 10.5, [color[0], color[1], color[2], 34]);
            c.fill_circle(pill.x + 11.0, pill.y + 10.5, 3.5, color);
            c.text(pill.x + 20.0, pill.y + 14.5, &label, 11.5, true, color);
            let folder = c.ellipsize(&short(&self.folder), 12.0, false, (w - pill.right() - 150.0).max(0.0));
            c.text(pill.right() + 14.0, 28.0, &folder, 12.0, false, DIM);
        }
        self.button(c, "new", Rect::new(w - 120.0, 9.0, 108.0, 28.0), "New session", false);
    }
    fn draw_side(&mut self, c: &mut Canvas, area: Rect) {
        c.fill_rrect(area, 12.0, PANEL);
        let (x, w) = (area.x + 8.0, area.w - 16.0);
        let top = area.y + 8.0;
        c.push_clip(area);
        let mut y = top - self.side_scroll;
        let before = self.hits.len();
        match self.pane {
            Pane::Files => {
                Self::heading(c, x, &mut y, "Edited by Claude");
                if self.live.edits.is_empty() {
                    Self::para(c, x, &mut y, w, "Files it changes in this session appear here.", DIM);
                }
                for e in self.live.edits.clone() {
                    let r = Rect::new(x, y, w, 38.0);
                    self.row(c, &format!("edit:{}", e.file.display()), r, &format!("     {}", file_name(&e.file)), &format!("      +{}  −{}   {}", e.added, e.removed, e.file.parent().map(short).unwrap_or_default()), self.tab.as_ref() == Some(&e.file));
                    let (badge, color) = if e.created { ("A", GREEN) } else { ("M", ORANGE) };
                    c.fill_rrect(Rect::new(r.x + 6.0, r.y + 5.0, 16.0, 16.0), 4.0, [color[0], color[1], color[2], 60]);
                    c.text(r.x + 10.0, r.y + 17.0, badge, 11.0, true, color);
                    y += 40.0;
                }
                y += 8.0;
                Self::heading(c, x, &mut y, "Memory files");
                if self.memory.is_empty() {
                    Self::para(c, x, &mut y, w, "No CLAUDE.md here yet. /init writes one.", DIM);
                }
                for (p, n) in self.memory.clone() {
                    self.row(c, &format!("open:{}", p.display()), Rect::new(x, y, w, 38.0), &file_name(&p), &format!("{n} lines  ·  {}", p.parent().map(short).unwrap_or_default()), false);
                    y += 40.0;
                }
            }
            Pane::Commands => {
                let field = Rect::new(x, y, w, 30.0);
                let t = Tokens::from_settings(&Settings::default());
                self.filter.draw(c, &t, field, "Filter commands", self.focus == Focus::Filter);
                self.hits.push(("field:filter".into(), field));
                y += 40.0;
                let q = self.filter.text().to_lowercase();
                let all: Vec<(String, String)> = data::BUILT_IN.iter().map(|(a, b)| (a.to_string(), b.to_string())).chain(self.commands.iter().cloned()).collect();
                for (title, pinned) in [("Pinned", true), ("Commands", false)] {
                    let list: Vec<&(String, String)> = all.iter().filter(|(a, b)| self.pinned.contains(a) == pinned && (q.is_empty() || a.to_lowercase().contains(&q) || b.to_lowercase().contains(&q))).collect();
                    if list.is_empty() {
                        continue;
                    }
                    Self::heading(c, x, &mut y, title);
                    for (name, about) in list {
                        let r = Rect::new(x, y, w, 38.0);
                        self.row(c, &format!("command:{name}"), r, name, about, false);
                        let star = Rect::new(r.right() - 24.0, r.y + 4.0, 20.0, 18.0);
                        c.text(star.x + 4.0, star.y + 14.0, if pinned { "★" } else { "☆" }, 13.0, false, if pinned { ORANGE } else { DIM });
                        self.hits.push((format!("pin:{name}"), star));
                        y += 40.0;
                    }
                    y += 6.0;
                }
            }
            Pane::Improve => self.draw_improve(c, x, &mut y, w),
            Pane::Sessions => {
                Self::heading(c, x, &mut y, "Recent sessions");
                match self.sessions.clone() {
                    None => Self::para(c, x, &mut y, w, "Reading…", DIM),
                    Some(s) if s.is_empty() => Self::para(c, x, &mut y, w, "No earlier sessions found.", DIM),
                    Some(s) => {
                        let t = now();
                        for s in s {
                            if y > area.bottom() {
                                y += 40.0;
                                continue;
                            }
                            self.row(c, &format!("session:{}", s.id), Rect::new(x, y, w, 38.0), &s.title, &format!("{}  ·  {}", file_name(&s.folder), data::ago(s.changed, t)), false);
                            y += 40.0;
                        }
                    }
                }
            }
            Pane::Settings => {
                Self::heading(c, x, &mut y, "Working folder");
                let field = Rect::new(x, y, w, 30.0);
                let t = Tokens::from_settings(&Settings::default());
                self.folder_field.draw(c, &t, field, "/path/to/project", self.focus == Focus::Folder);
                self.hits.push(("field:folder".into(), field));
                y += 38.0;
                self.button(c, "browse-folder", Rect::new(x, y, w, 30.0), "Choose a folder…", false);
                y += 36.0;
                self.button(c, "open-folder", Rect::new(x, y, w, 30.0), "Start a session there", false);
                y += 44.0;
                Self::heading(c, x, &mut y, "Account");
                let account = match self.signed_in {
                    Some(true) => "Signed in.",
                    Some(false) => "Not signed in.",
                    None => "Unknown until Claude Code answers.",
                };
                Self::para(c, x, &mut y, w, account, TEXT);
                if self.signed_in == Some(false) {
                    self.button(c, "sign-in", Rect::new(x, y, w, 30.0), "Sign in…", true);
                    y += 40.0;
                }
                Self::heading(c, x, &mut y, "Keys");
                Self::para(c, x, &mut y, w, "Click in what you are typing to move the cursor there; hold Shift to select with this window instead. Ctrl+Shift+C copies the selection, Ctrl+Shift+V pastes. Shift+Enter starts a new line. Shift+PageUp scrolls back. Dropped files are typed as their paths.", DIM);
                Self::para(c, x, &mut y, w, "This window is not made by Anthropic. It runs your own claude command.", DIM);
            }
        }
        c.pop_clip();
        let mut i = before;
        while i < self.hits.len() {
            let r = self.hits[i].1;
            if r.y < area.y || r.bottom() > area.bottom() + 1.0 {
                self.hits.remove(i);
            } else {
                i += 1;
            }
        }
        self.side_scroll = self.side_scroll.min((y + self.side_scroll - area.bottom() + 8.0).max(0.0));
    }
    fn draw_improve(&mut self, c: &mut Canvas, x: f32, y: &mut f32, w: f32) {
        Self::heading(c, x, y, "Improve Nacre");
        let Some(source) = self.source.clone() else {
            Self::para(c, x, y, w, "Claude Code changes the desktop from its source folder, which was not found on this computer.", TEXT);
            self.button(c, "source", Rect::new(x, *y, w, 30.0), "Choose the source folder…", true);
            *y += 40.0;
            if let Some(n) = self.notice.clone() {
                Self::para(c, x, y, w, &n, ORANGE);
            }
            return;
        };
        if let Some(i) = self.improving.as_ref() {
            let (commits, new_build) = (i.commits.clone(), i.new_build);
            if new_build {
                Self::para(c, x, y, w, "A new build is installed. Close and reopen Nacre to use it.", GREEN);
            }
            if !commits.is_empty() {
                Self::para(c, x, y, w, &format!("{} change{} committed:", commits.len(), if commits.len() == 1 { "" } else { "s" }), TEXT);
                for line in commits.iter().take(6) {
                    Self::para(c, x, y, w, &format!("• {line}"), DIM);
                }
            }
        }
        let field = Rect::new(x, *y, w, 92.0);
        let t = Tokens::from_settings(&Settings::default());
        self.wish.draw(c, &t, field, "What should change?", self.focus == Focus::Wish);
        self.hits.push(("field:wish".into(), field));
        *y += 100.0;
        self.button(c, "improve:change", Rect::new(x, *y, w, 32.0), "Make this change", true);
        *y += 38.0;
        let feedback = match self.feedback_open {
            0 => "Fix my Feedback list".to_string(),
            n => format!("Fix my Feedback list ({n} open)"),
        };
        self.button(c, "improve:feedback", Rect::new(x, *y, w, 30.0), &feedback, false);
        *y += 36.0;
        self.button(c, "improve:look", Rect::new(x, *y, w, 30.0), "Find something to improve", false);
        *y += 44.0;
        Self::heading(c, x, y, "How freely");
        let bw = (w - 8.0) / 3.0;
        for (k, (f, name, _)) in Freedom::ALL.iter().enumerate() {
            self.button(c, &format!("freedom:{}", f.word()), Rect::new(x + k as f32 * (bw + 4.0), *y, bw, 28.0), name, self.freedom == *f);
        }
        *y += 36.0;
        let about = Freedom::ALL.iter().find(|f| f.0 == self.freedom).map_or("", |f| f.2);
        Self::para(c, x, y, w, about, DIM);
        if let Some(n) = self.notice.clone() {
            Self::para(c, x, y, w, &n, ORANGE);
        }
        Self::heading(c, x, y, "Saved builds");
        let saved = improve::saved(&self.prefix);
        if saved.is_empty() {
            Self::para(c, x, y, w, "Your working build is saved before each change, to go back to.", DIM);
        }
        for s in &saved {
            self.row(c, &format!("restore:{}", s.folder.display()), Rect::new(x, *y, w, 38.0), &s.when, "Click to go back to this build", false);
            *y += 40.0;
        }
        if let Some(s) = saved.first() {
            Self::para(c, x, y, w, &format!("If Nacre will not start, run from another desktop or a console:\nsh {}/restore.sh", short(&s.folder)), DIM);
        }
        *y += 4.0;
        Self::heading(c, x, y, "Shared repository");
        match self.shared.clone() {
            None => Self::para(c, x, y, w, "Not set up. In a terminal: bash tools/nacre-source connect ADDRESS", DIM),
            Some(s) => {
                let words = match (s.unsent, s.uncommitted) {
                    (0, 0) => "Everything here has been sent.".to_string(),
                    (n, 0) => format!("{n} commit{} not sent yet.", if n == 1 { "" } else { "s" }),
                    (_, m) => format!("{m} changed file{} not committed.", if m == 1 { "" } else { "s" }),
                };
                Self::para(c, x, y, w, &words, TEXT);
                self.button(c, "sync:update", Rect::new(x, *y, w, 30.0), "Get updates and install", false);
                *y += 36.0;
                self.button(c, "sync:send", Rect::new(x, *y, w, 30.0), "Send my changes", false);
                *y += 40.0;
            }
        }
        Self::heading(c, x, y, "Source");
        Self::para(c, x, y, w, &short(&source), TEXT);
        self.button(c, "source", Rect::new(x, *y, w, 28.0), "Change folder…", false);
        *y += 36.0;
    }
    fn draw_center(&mut self, c: &mut Canvas, area: Rect) {
        // tabs
        let mut x = area.x;
        let tab = |app: &mut App, c: &mut Canvas, x: &mut f32, name: &str, label: &str, on: bool, closable: bool| {
            let w = c.text_width(label, 12.0, on).min(160.0) + if closable { 40.0 } else { 24.0 };
            if *x + w > area.right() {
                return;
            }
            let r = Rect::new(*x, area.y, w, 28.0);
            c.fill_rrect(r, 8.0, if on { [BACKGROUND[0] + 14, BACKGROUND[1] + 12, BACKGROUND[2] + 11, 255] } else if app.hover(r) { [255, 244, 232, 22] } else { PANEL });
            let label = c.ellipsize(label, 12.0, on, r.w - if closable { 36.0 } else { 16.0 });
            c.text(r.x + 12.0, r.y + 18.0, &label, 12.0, on, if on { TEXT } else { DIM });
            app.hits.push((name.to_string(), r));
            if closable {
                let close = Rect::new(r.right() - 24.0, r.y + 5.0, 18.0, 18.0);
                c.text(close.x + 5.0, close.y + 13.0, "×", 13.0, false, DIM);
                app.hits.push((format!("close:{name}"), close));
            }
            *x += w + 4.0;
        };
        let on_term = self.tab.is_none();
        tab(self, c, &mut x, "tab:terminal", "Terminal", on_term, false);
        for f in self.tabs.clone() {
            let on = self.tab.as_ref() == Some(&f);
            tab(self, c, &mut x, &format!("tab:{}", f.display()), &file_name(&f), on, true);
        }
        let body = Rect::new(area.x, area.y + 34.0, area.w, area.h - 34.0);
        c.fill_rrect(body, 12.0, BACKGROUND);
        let inner = body.inset(10.0);
        self.term_area = Rect::new(0.0, 0.0, 0.0, 0.0);
        if let Some(file) = self.tab.clone() {
            return self.draw_diff(c, inner, &file);
        }
        if let Some(e) = self.error.clone() {
            let mut y = inner.y + 20.0;
            Self::para(c, inner.x + 14.0, &mut y, (inner.w - 28.0).min(560.0), &e, TEXT);
            return;
        }
        let ended = self.term.as_ref().and_then(|t| t.exited);
        let focused = self.focus == Focus::Terminal;
        let mut screen = inner;
        if ended.is_some() {
            screen.h = (screen.h - 52.0).max(40.0);
        } else if self.signed_in == Some(false) {
            self.button(c, "sign-in", Rect::new(inner.right() - 190.0, inner.y, 190.0, 28.0), "Not signed in: sign in…", true);
        }
        if let Some(t) = self.term.as_mut() {
            c.push_clip(screen);
            t.draw(c, screen, focused);
            c.pop_clip();
            self.term_area = screen;
        }
        if let Some(code) = ended {
            let y = inner.bottom() - 40.0;
            let text = match code {
                Some(0) | None => "The session ended.".to_string(),
                Some(n) => format!("The session ended (code {n})."),
            };
            c.text(inner.x + 8.0, y + 20.0, &text, 13.0, true, TEXT);
            self.button(c, "again", Rect::new(inner.right() - 190.0, y + 4.0, 180.0, 30.0), "Start a new session", true);
        }
    }
    fn draw_diff(&mut self, c: &mut Canvas, area: Rect, file: &Path) {
        let Some(e) = self.live.edits.iter().find(|e| e.file == file).cloned() else {
            let mut y = area.y + 8.0;
            Self::para(c, area.x + 8.0, &mut y, area.w - 16.0, "No changes are recorded for this file in this session.", DIM);
            return;
        };
        let title = c.ellipsize(&short(file), 12.0, true, area.w - 130.0);
        c.text(area.x + 4.0, area.y + 18.0, &title, 12.0, true, TEXT);
        self.button(c, &format!("open:{}", file.display()), Rect::new(area.right() - 110.0, area.y + 2.0, 104.0, 24.0), "Open in editor", false);
        let view = Rect::new(area.x, area.y + 32.0, area.w, area.h - 32.0);
        const LINE: f32 = 17.0;
        self.diff_scroll = self.diff_scroll.clamp(0.0, (e.lines.len() as f32 * LINE - view.h).max(0.0));
        c.push_clip(view);
        for (i, (mark, text)) in e.lines.iter().enumerate().skip((self.diff_scroll / LINE) as usize).take((view.h / LINE) as usize + 2) {
            let y = view.y + i as f32 * LINE - self.diff_scroll;
            let color = match mark {
                '+' => {
                    c.fill_rrect(Rect::new(view.x, y, view.w, LINE), 0.0, [80, 170, 100, 34]);
                    [170, 226, 176, 255]
                }
                '-' => {
                    c.fill_rrect(Rect::new(view.x, y, view.w, LINE), 0.0, [210, 90, 80, 38]);
                    [240, 170, 162, 255]
                }
                _ => DIM,
            };
            let line: String = format!("{mark} {}", text.replace('\t', "    ")).chars().take(300).collect();
            c.text_face(view.x + 6.0, y + 12.5, &line, 12.0, Face::Mono, color);
        }
        c.pop_clip();
    }
    fn meter(c: &mut Canvas, x: f32, y: &mut f32, w: f32, used: f32) {
        c.fill_rrect(Rect::new(x, *y, w, 7.0), 3.5, [255, 244, 232, 28]);
        let color = if used >= 90.0 { RED } else if used >= 70.0 { [244, 200, 90, 255] } else { ORANGE };
        if used > 0.0 {
            c.fill_rrect(Rect::new(x, *y, (w * used / 100.0).clamp(7.0, w), 7.0), 3.5, color);
        }
        *y += 15.0;
    }
    fn draw_right(&mut self, c: &mut Canvas, area: Rect) {
        c.fill_rrect(area, 12.0, PANEL);
        let (x, w) = (area.x + 12.0, area.w - 24.0);
        c.push_clip(area);
        let before = self.hits.len();
        let mut y = area.y + 12.0 - self.right_scroll;
        let s = self.live.status.clone();
        Self::heading(c, x, &mut y, "Model");
        let model = if s.model.is_empty() { "Chosen by Claude Code".to_string() } else { s.model.clone() };
        let label = if s.effort.is_empty() { model } else { format!("{model}  ·  {}", s.effort) };
        self.button(c, "models", Rect::new(x, y, w, 30.0), &format!("{label}   {}", if self.models_open { "▴" } else { "▾" }), false);
        y += 36.0;
        if self.models_open {
            for (k, (name, id)) in MODELS.iter().enumerate() {
                self.row(c, &format!("model:{k}"), Rect::new(x, y, w, 26.0), name, "", s.model_id == *id);
                y += 28.0;
            }
            y += 4.0;
        }
        let cw = (w - 4.0 * 4.0) / 5.0;
        for (k, e) in EFFORTS.iter().enumerate() {
            let r = Rect::new(x + k as f32 * (cw + 4.0), y, cw, 24.0);
            self.button(c, &format!("effort:{e}"), r, if *e == "medium" { "med" } else { e }, s.effort == *e);
        }
        y += 40.0;
        Self::heading(c, x, &mut y, "Context");
        match s.context {
            Some((used, tokens, size)) => {
                Self::meter(c, x, &mut y, w, used);
                let text = if size > 0 { format!("{} of {} tokens", thousands(tokens), thousands(size)) } else { format!("{used:.0}% used") };
                c.text(x, y + 10.0, &text, 12.0, false, TEXT);
                let free = format!("{:.0}% free", 100.0 - used);
                let fw = c.text_width(&free, 12.0, false);
                c.text(x + w - fw, y + 10.0, &free, 12.0, false, DIM);
                y += 28.0;
            }
            None => Self::para(c, x, &mut y, w, "Shown after the first reply.", DIM),
        }
        Self::heading(c, x, &mut y, "Plan limits");
        if s.session.is_none() && s.week.is_none() {
            Self::para(c, x, &mut y, w, "Shown when Claude Code reports them.", DIM);
        }
        let t = now();
        for (name, limit) in [("Session", s.session), ("Week", s.week)] {
            let Some(l) = limit else { continue };
            c.text(x, y + 10.0, &format!("{name}  {:.0}%", l.used), 12.0, false, TEXT);
            if let Some(at) = l.resets {
                let text = format!("resets {}", until(at, t));
                let tw = c.text_width(&text, 11.0, false);
                c.text(x + w - tw, y + 10.0, &text, 11.0, false, DIM);
            }
            y += 17.0;
            Self::meter(c, x, &mut y, w, l.used);
            y += 6.0;
        }
        let tasks = self.live.tasks.clone();
        let done = tasks.iter().filter(|t| t.status == "completed").count();
        Self::heading(c, x, &mut y, &if tasks.is_empty() { "Tasks".to_string() } else { format!("Tasks  {done}/{}", tasks.len()) });
        if tasks.is_empty() {
            Self::para(c, x, &mut y, w, "Its task list appears here.", DIM);
        }
        for task in tasks {
            let (box_x, box_y) = (x + 7.0, y + 8.0);
            match task.status.as_str() {
                "completed" => {
                    c.fill_circle(box_x, box_y, 6.5, GREEN);
                    c.polyline(&[(box_x - 3.0, box_y), (box_x - 0.5, box_y + 2.5), (box_x + 3.5, box_y - 2.5)], 1.5, [16, 30, 18, 255]);
                }
                "in_progress" => {
                    c.stroke_rrect(Rect::new(box_x - 6.0, box_y - 6.0, 12.0, 12.0), 6.0, 1.6, ORANGE);
                    c.fill_circle(box_x, box_y, 2.6, ORANGE);
                }
                _ => c.stroke_rrect(Rect::new(box_x - 6.0, box_y - 6.0, 12.0, 12.0), 6.0, 1.4, DIM),
            }
            let color = if task.status == "completed" { DIM } else { TEXT };
            for (a, b) in wrap(&task.text, w - 22.0, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 12.0, false)).into_iter().take(3) {
                c.text(x + 22.0, y + 12.0, &task.text[a..b], 12.0, false, color);
                y += 17.0;
            }
            y += 6.0;
        }
        c.pop_clip();
        let mut i = before;
        while i < self.hits.len() {
            let r = self.hits[i].1;
            if r.y < area.y || r.bottom() > area.bottom() + 1.0 {
                self.hits.remove(i);
            } else {
                i += 1;
            }
        }
        self.right_scroll = self.right_scroll.min((y + self.right_scroll - area.bottom() + 8.0).max(0.0));
    }
    fn draw_confirm(&mut self, c: &mut Canvas, w: f32, h: f32) {
        self.hits.clear();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, [0, 0, 0, 150]);
        let r = Rect::new((w - 420.0f32.min(w - 24.0)) / 2.0, (h - 150.0) / 2.0, 420.0f32.min(w - 24.0), 150.0);
        c.fill_rrect(r, 14.0, [38, 32, 29, 255]);
        c.stroke_rrect(r.inset(0.5), 14.0, 1.0, [224, 128, 92, 160]);
        let (head, what, yes, no) = match &self.confirm {
            Some(Confirm::Restore(_)) => ("Go back to the saved build?", "The installed programs are replaced by the saved ones. The source and your settings stay as they are.", "Go back", "Cancel"),
            Some(Confirm::Close) => ("Claude is still working", "Closing the window stops the session.", "Stop it", "Keep going"),
            _ => ("Claude is still working", "Starting another session stops this one.", "Stop it", "Keep going"),
        };
        c.text(r.x + 20.0, r.y + 34.0, head, 16.0, true, TEXT);
        let mut y = r.y + 48.0;
        Self::para(c, r.x + 20.0, &mut y, r.w - 40.0, what, DIM);
        self.button(c, "yes", Rect::new(r.right() - 110.0, r.bottom() - 46.0, 90.0, 30.0), yes, true);
        self.button(c, "no", Rect::new(r.right() - 220.0, r.bottom() - 46.0, 100.0, 30.0), no, false);
    }
    fn answer(&mut self, yes: bool) {
        let Some(c) = self.confirm.take() else { return };
        if !yes {
            return;
        }
        match c {
            Confirm::Close => {
                self.closing = true;
                self.requests.push(Request::Quit);
            }
            Confirm::Restore(saved) => {
                self.notice = Some(match improve::restore(&saved) {
                    Ok(()) => "Back to the saved build. Close and reopen Nacre to use it.".into(),
                    Err(e) => e,
                });
                if let Some(i) = self.improving.as_mut() {
                    i.new_build = false;
                    i.installed = improve::installed_at(&self.prefix);
                }
            }
            Confirm::Start(args, folder) => {
                self.folder = folder;
                self.look();
                self.save();
                self.start(args);
            }
        }
    }
    fn field_of(&mut self, which: Focus) -> Option<&mut Field> {
        match which {
            Focus::Filter => Some(&mut self.filter),
            Focus::Folder => Some(&mut self.folder_field),
            Focus::Wish => Some(&mut self.wish),
            Focus::Terminal => None,
        }
    }
    fn press_on(&mut self, name: &str) {
        let (kind, rest) = name.split_once(':').unwrap_or((name, ""));
        match kind {
            "yes" => self.answer(true),
            "no" => self.answer(false),
            "new" | "again" => self.ask_start(vec![], self.folder.clone()),
            "pane" => {
                self.pane = match rest {
                    "Commands" => Pane::Commands,
                    "Sessions" => Pane::Sessions,
                    "Settings" => Pane::Settings,
                    "Improve" => Pane::Improve,
                    _ => Pane::Files,
                };
                self.side_scroll = 0.0;
                self.focus = Focus::Terminal;
                match self.pane {
                    Pane::Sessions => self.list_sessions(),
                    Pane::Commands | Pane::Files => self.look(),
                    Pane::Settings => self.check_sign_in(),
                    Pane::Improve => self.show_improve(),
                }
            }
            "tab" => self.tab = (rest != "terminal").then(|| PathBuf::from(rest)),
            "close" => {
                let file = PathBuf::from(rest.strip_prefix("tab:").unwrap_or(rest));
                self.tabs.retain(|t| *t != file);
                if self.tab.as_ref() == Some(&file) {
                    self.tab = None;
                }
            }
            "edit" => self.open_diff(Path::new(rest)),
            "open" => self.requests.push(Request::Spawn(vec![glass_ui::beside_program("glass-editor"), rest.to_string()])),
            "command" => self.command(rest),
            "pin" => {
                match self.pinned.iter().position(|p| p == rest) {
                    Some(i) => {
                        self.pinned.remove(i);
                    }
                    None => self.pinned.push(rest.to_string()),
                }
                self.save();
            }
            "session" => {
                if let Some(s) = self.sessions.as_ref().and_then(|l| l.iter().find(|s| s.id == rest)).cloned() {
                    let folder = if s.folder.is_dir() { s.folder.clone() } else { self.folder.clone() };
                    self.ask_start(vec!["--resume".into(), s.id], folder);
                }
            }
            "models" => self.models_open = !self.models_open,
            "model" => {
                if let Some((_, id)) = rest.parse::<usize>().ok().and_then(|k| MODELS.get(k)) {
                    self.models_open = false;
                    self.command(&format!("/model {id}"));
                }
            }
            "effort" => self.command(&format!("/effort {rest}")),
            "sign-in" => self.ask_start(vec!["auth".into(), "login".into()], self.folder.clone()),
            "open-folder" => {
                let typed = self.folder_field.text().trim().to_string();
                let folder = typed.strip_prefix("~/").map_or_else(|| PathBuf::from(&typed), |r| home().join(r));
                if folder.is_dir() {
                    self.ask_start(vec![], folder);
                } else {
                    self.error = Some(format!("There is no folder {typed}."));
                    self.term = None;
                    self.tab = None;
                }
            }
            "field" => {
                self.focus = match rest {
                    "filter" => Focus::Filter,
                    "wish" => Focus::Wish,
                    _ => Focus::Folder,
                }
            }
            "improve" => self.improve(match rest {
                "feedback" => improve::Task::Feedback,
                "look" => improve::Task::Look,
                _ => improve::Task::Change(self.wish.text().to_string()),
            }),
            "freedom" => {
                self.freedom = Freedom::from_word(rest);
                self.save();
            }
            "source" => self.choose_source(),
            "sync" => self.sync_source(rest),
            "browse-folder" => self.choose_folder(),
            "restore" => {
                // never while a session may be building
                if self.running() && self.live.state == State::Working {
                    self.notice = Some("Wait for the session to finish (or stop it) before going back.".into());
                } else {
                    self.confirm = Some(Confirm::Restore(PathBuf::from(rest)));
                }
            }
            _ => {}
        }
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-claude"
    }
    fn title(&self) -> String {
        format!("Claude Studio: {}", file_name(&self.folder))
    }
    fn initial_size(&self) -> (f32, f32) {
        (1240.0, 740.0)
    }
    fn theme(&mut self, _settings: &Settings) {}
    fn render(&mut self, c: &mut Canvas) {
        self.draw(c);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if self.selecting {
            if let Some(t) = self.term.as_mut() {
                t.drag(x, y);
            }
        }
        if !self.selecting && self.tab.is_none() && self.confirm.is_none() {
            if let Some(t) = self.term.as_mut() {
                t.pointer_moved(x, y);
            }
        }
        if let Some(f) = self.in_field.and_then(|which| self.field_of(which)) {
            f.point(x, y, true);
        }
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        self.mouse = (x, y);
        let hit = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone());
        match button {
            Button::Left => {
                if let Some(name) = hit {
                    self.press_on(&name);
                    // in a text box the cursor goes where it was clicked
                    if name.starts_with("field:") {
                        let which = self.focus;
                        if let Some(f) = self.field_of(which) {
                            f.point(x, y, mods.shift);
                            self.in_field = Some(which);
                        }
                    }
                    return;
                }
                if self.confirm.is_none() && self.term_area.contains(x, y) {
                    self.focus = Focus::Terminal;
                    let twice = self.last_click.is_some_and(|(t, px, py)| t.elapsed() < Duration::from_millis(500) && (px - x).abs() < 5.0 && (py - y).abs() < 5.0);
                    self.last_click = Some((Instant::now(), x, y));
                    if let Some(t) = self.term.as_mut() {
                        // Claude Code takes the mouse itself: a click moves its cursor
                        if self.tab.is_some() || !t.pointer_down(x, y, mods) {
                            t.select(x, y, twice);
                            self.selecting = true;
                        }
                    }
                }
            }
            Button::Right if self.term_area.contains(x, y) => match self.term.as_ref().and_then(Terminal::selected) {
                Some(text) => self.requests.push(Request::Copy(text)),
                None => self.requests.push(Request::Paste),
            },
            Button::Back => self.tab = None,
            _ => {}
        }
    }
    fn release(&mut self, button: Button, x: f32, y: f32) {
        if button == Button::Left {
            if let Some(t) = self.term.as_mut() {
                t.pointer_up(x, y);
            }
        }
        self.selecting = false;
        self.in_field = None;
    }
    fn wheel(&mut self, lines: f32, _sideways: f32, mods: Mods) {
        let (x, y) = self.mouse;
        if self.term_area.contains(x, y) {
            if let Some(t) = self.term.as_mut() {
                let n = if lines.abs() < 1.0 { lines.signum() as i32 } else { (lines * 3.0) as i32 };
                t.wheel(n, x, y, mods);
            }
        } else if x < 310.0 {
            self.side_scroll = (self.side_scroll + lines * 40.0).max(0.0);
        } else if self.tab.is_some() && self.control("models").is_none_or(|r| x < r.x - 12.0) {
            self.diff_scroll = (self.diff_scroll + lines * 51.0).max(0.0);
        } else {
            self.right_scroll = (self.right_scroll + lines * 40.0).max(0.0);
        }
    }
    fn key(&mut self, key: Key, mods: Mods) {
        self.active = Instant::now();
        if self.confirm.is_some() {
            match key {
                Key::Escape => self.answer(false),
                Key::Enter => self.answer(true),
                _ => {}
            }
            return;
        }
        if self.focus == Focus::Wish {
            match key {
                Key::Escape => self.focus = Focus::Terminal,
                // Enter sends; Shift+Enter starts another line
                Key::Enter if !mods.shift => self.press_on("improve:change"),
                _ => match self.wish.key(key, mods) {
                    Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                    Outcome::Paste => self.requests.push(Request::Paste),
                    _ => {}
                },
            }
            return;
        }
        if matches!(self.focus, Focus::Filter | Focus::Folder) {
            match key {
                Key::Escape => self.focus = Focus::Terminal,
                Key::Enter if self.focus == Focus::Folder => self.press_on("open-folder"),
                Key::Enter => {
                    // the first command that matches
                    if let Some(name) = self.hits.iter().find_map(|h| h.0.strip_prefix("command:").map(String::from)) {
                        self.command(&name);
                    }
                }
                _ => {
                    let f = if self.focus == Focus::Filter { &mut self.filter } else { &mut self.folder_field };
                    match f.key(key, mods) {
                        Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                        Outcome::Paste => self.requests.push(Request::Paste),
                        _ => {}
                    }
                }
            }
            return;
        }
        match key {
            Key::Char(c) if mods.ctrl && mods.shift && c.eq_ignore_ascii_case(&'c') => {
                if let Some(text) = self.term.as_ref().and_then(Terminal::selected) {
                    self.requests.push(Request::Copy(text));
                }
            }
            Key::Char(c) if mods.ctrl && mods.shift && c.eq_ignore_ascii_case(&'v') => self.requests.push(Request::Paste),
            Key::Insert if mods.shift => self.requests.push(Request::Paste),
            _ if self.tab.is_some() => match key {
                Key::Escape => self.tab = None,
                Key::PageUp => self.diff_scroll = (self.diff_scroll - 340.0).max(0.0),
                Key::PageDown => self.diff_scroll += 340.0,
                Key::Up => self.diff_scroll = (self.diff_scroll - 34.0).max(0.0),
                Key::Down => self.diff_scroll += 34.0,
                _ => {}
            },
            Key::Enter if !self.running() => self.ask_start(vec![], self.folder.clone()),
            _ => {
                if let Some(t) = self.term.as_mut().filter(|t| t.exited.is_none()) {
                    t.key(key, mods);
                }
            }
        }
    }
    fn paste(&mut self, text: Option<String>) {
        let Some(text) = text else { return };
        match self.focus {
            Focus::Filter => self.filter.paste(&text),
            Focus::Folder => self.folder_field.paste(&text),
            Focus::Wish => self.wish.paste(&text),
            Focus::Terminal => {
                if let Some(t) = self.term.as_ref().filter(|t| t.exited.is_none()) {
                    t.paste(&text);
                }
            }
        }
    }
    fn dropped(&mut self, paths: Vec<PathBuf>) {
        let text: String = paths.iter().map(|p| {
            let s = p.display().to_string();
            if s.contains([' ', '\'', '"']) { format!("'{}' ", s.replace('\'', "'\\''")) } else { format!("{s} ") }
        }).collect();
        if let Some(t) = self.term.as_ref().filter(|t| t.exited.is_none()) {
            t.paste(&text);
            self.tab = None;
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let changed = self.poll();
        // quick while something is happening, easy on the processor otherwise
        let busy = self.active.elapsed() < Duration::from_millis(1500) || self.pending.is_some();
        (changed, Duration::from_millis(if busy { 15 } else { 60 }))
    }
    fn close(&mut self) -> bool {
        if self.closing || !self.running() || self.live.state != State::Working {
            return true;
        }
        self.confirm = Some(Confirm::Close);
        false
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
