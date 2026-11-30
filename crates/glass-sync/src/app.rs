//! The window: syncs on the left, the chosen one's settings on the right.
use crate::engine::Tools;
use crate::model::{Book, DAYS, Direction, Every, Task, Where, last_outcome};
use crate::schedule::Scheduler;
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::field::Field;
use glass_ui::picker::{self, Picking};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const NAME: usize = 0;
const LOCAL: usize = 1;
const REMOTE: usize = 2;
/// The size the window is laid out for; smaller ones show it scaled down.
const SIZE: (f32, f32) = (940.0, 700.0);

enum Msg {
    Line(String),
    Done(Result<String, String>),
    SignedIn(Result<(), String>),
    Drive(bool),
    Installed(Result<(), String>),
}

pub struct App {
    config: PathBuf,
    cache: PathBuf,
    tools: Tools,
    scheduler: Scheduler,
    pub book: Book,
    /// The one being edited (id 0: not saved yet).
    pub draft: Task,
    fields: [Field; 3],
    pub focus: Option<usize>,
    pub message: String,
    pub bad: bool,
    /// A running sync: its log so far.
    pub running: Option<(u32, bool)>,
    pub lines: Vec<String>,
    rx: Option<Receiver<Msg>>,
    other: Vec<Receiver<Msg>>,
    pub rclone: bool,
    pub signed_in: bool,
    signing: bool,
    installing: bool,
    pub confirm_delete: bool,
    /// The pointer is held down in this box, selecting.
    dragging: Option<usize>,
    picking: Option<(usize, Picking)>,
    pub picker: PathBuf,
    pub hits: Vec<(String, Rect)>,
    mouse: (f32, f32),
    zoom: f32,
    tokens: Tokens,
    requests: Vec<Request>,
}

impl App {
    pub fn new(config: PathBuf, cache: PathBuf, tools: Tools, scheduler: Scheduler) -> App {
        let (book, bad) = match Book::load(&config) {
            Ok(b) => (b, None),
            Err(e) => (Book::default(), Some(e)),
        };
        let rclone = tools.has_rclone();
        let mut a = App { config, cache, tools, scheduler, draft: Task::default(), book, fields: [Field::new("", false), Field::new("", false), Field::new("", false)], focus: None, message: bad.clone().unwrap_or_default(), bad: bad.is_some(), running: None, lines: vec![], rx: None, other: vec![], rclone, signed_in: false, signing: false, installing: false, confirm_delete: false, dragging: None, picking: None, picker: picker::program(), hits: vec![], mouse: (-1.0, -1.0), zoom: 1.0, tokens: Tokens::from_settings(&Settings::default()), requests: vec![] };
        let first = a.book.tasks.first().cloned().unwrap_or_default();
        a.edit(first);
        a.ask_whether_signed_in();
        a
    }
    fn background(&mut self, work: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        self.other.push(rx);
    }
    fn ask_whether_signed_in(&mut self) {
        let tools = self.tools.clone();
        self.background(move || Msg::Drive(tools.signed_in()));
    }
    fn edit(&mut self, t: Task) {
        self.fields = [Field::new(&t.name, false), Field::new(&t.local, false), Field::new(&t.remote, false)];
        self.draft = t;
        self.focus = None;
        self.confirm_delete = false;
        if self.running.is_none() {
            self.lines = std::fs::read_to_string(self.cache.join(format!("sync-logs/{}.log", self.draft.id))).ok().filter(|_| self.draft.id != 0).map(|t| t.lines().rev().take(200).map(str::to_string).collect::<Vec<_>>().into_iter().rev().collect()).unwrap_or_default();
        }
    }
    fn say(&mut self, r: Result<String, String>) {
        (self.message, self.bad) = match r {
            Ok(m) => (m, false),
            Err(e) => (e, true),
        };
    }
    fn typed(&mut self) {
        self.draft.name = self.fields[NAME].text().trim().to_string();
        self.draft.local = self.fields[LOCAL].text().trim().to_string();
        self.draft.remote = self.fields[REMOTE].text().trim().to_string();
    }
    /// Save what is shown and set its timer. True when it is kept.
    pub fn save(&mut self) -> bool {
        self.typed();
        if let Some(p) = self.draft.problem() {
            self.say(Err(p));
            return false;
        }
        // another window or a hand edit may have changed the file
        let mut book = match Book::load(&self.config) {
            Ok(b) => b,
            Err(e) => {
                self.say(Err(e));
                return false;
            }
        };
        self.draft.id = book.keep(self.draft.clone());
        if let Err(e) = book.save(&self.config) {
            self.say(Err(e));
            return false;
        }
        self.book = book;
        let scheduled = self.scheduler.apply(&self.draft);
        let words = format!("Saved. {}.", self.draft.schedule_words());
        self.say(scheduled.map(|()| words));
        true
    }
    pub fn delete(&mut self) {
        if !self.confirm_delete {
            self.confirm_delete = true;
            return;
        }
        let id = self.draft.id;
        let removed = self.scheduler.remove(id);
        if let Ok(mut book) = Book::load(&self.config) {
            book.tasks.retain(|t| t.id != id);
            if let Err(e) = book.save(&self.config) {
                return self.say(Err(e));
            }
            self.book = book;
        }
        let _ = std::fs::remove_file(crate::model::outcome_file(&self.config, id));
        let _ = std::fs::remove_file(self.config.join(format!("sync-joined-{id}")));
        let next = self.book.tasks.first().cloned().unwrap_or_default();
        self.edit(next);
        self.say(removed.map(|()| "The sync was removed. No files were touched.".into()));
    }
    /// Run now, or only look at what would change.
    pub fn start(&mut self, dry: bool) {
        if self.running.is_some() || !self.save() {
            return;
        }
        let id = self.draft.id;
        let (config, cache, tools) = (self.config.clone(), self.cache.clone(), self.tools.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let lines = tx.clone();
            let done = crate::run_task(&config, &cache, &tools, id, dry, |l| drop(lines.send(Msg::Line(l.to_string()))));
            let _ = tx.send(Msg::Done(done));
        });
        self.rx = Some(rx);
        self.running = Some((id, dry));
        self.lines.clear();
        self.say(Ok(if dry { "Looking at what would change…".into() } else { "Syncing…".into() }));
    }
    fn browse(&mut self, field: usize) {
        let here = crate::model::expand(self.fields[field].text());
        let r = picker::Request { mode: picker::Mode::Folder, title: "Choose a folder to sync".into(), accept: "Choose".into(), dir: Some(here).filter(|d| d.is_dir()).or_else(|| std::env::var_os("HOME").map(PathBuf::from)), ..Default::default() };
        match Picking::start_with(&self.picker, &r) {
            Ok(p) => self.picking = Some((field, p)),
            Err(e) => self.say(Err(e)),
        }
    }
    /// Take in what other threads and the picker have finished.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut messages = vec![];
        if let Some(rx) = &self.rx {
            messages.extend(rx.try_iter().take(400));
        }
        self.other.retain(|rx| match rx.try_recv() {
            Ok(m) => {
                messages.push(m);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for m in messages {
            changed = true;
            match m {
                Msg::Line(l) => {
                    self.lines.push(l);
                    let extra = self.lines.len().saturating_sub(200);
                    self.lines.drain(..extra);
                }
                Msg::Done(r) => {
                    let dry = self.running.take().is_some_and(|r| r.1);
                    self.rx = None;
                    glass_ui::sound::cue(if r.is_ok() { glass_ui::sound::Sfx::Success } else { glass_ui::sound::Sfx::Error });
                    self.say(r.map(|w| if dry { format!("Would change: {w}") } else { w }));
                }
                Msg::SignedIn(r) => {
                    self.signing = false;
                    self.signed_in = r.is_ok();
                    self.say(r.map(|()| "Signed in to Google Drive.".into()));
                }
                Msg::Drive(yes) => self.signed_in = yes,
                Msg::Installed(r) => {
                    self.installing = false;
                    self.rclone = self.tools.has_rclone();
                    self.say(r.map(|()| "rclone is installed. Now sign in to Google Drive.".into()));
                }
            }
        }
        if let Some(answer) = self.picking.as_mut().and_then(|p| p.1.poll()) {
            let field = self.picking.take().map(|p| p.0).unwrap_or(LOCAL);
            changed = true;
            if let Some(path) = answer.and_then(|a| a.paths().into_iter().next()) {
                self.fields[field].set(&path.display().to_string());
                if self.fields[NAME].text().trim().is_empty() {
                    self.fields[NAME].set(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                }
                self.typed();
            }
        }
        changed
    }
    pub fn press_on(&mut self, hit: &str) {
        self.typed();
        if hit != "delete" {
            self.confirm_delete = false;
        }
        if let Some(id) = hit.strip_prefix("task:").and_then(|n| n.parse::<u32>().ok()) {
            if let Some(t) = self.book.task(id).cloned() {
                self.message.clear();
                self.edit(t);
            }
            return;
        }
        if let Some(day) = hit.strip_prefix("day:").and_then(|n| n.parse::<u8>().ok()) {
            self.draft.day = day;
            return;
        }
        match hit {
            "new" => {
                self.message.clear();
                self.edit(Task::default());
                self.focus = Some(NAME);
            }
            "choose:local" => self.browse(LOCAL),
            "choose:remote" => self.browse(REMOTE),
            "place:drive" | "place:folder" => {
                let place = if hit == "place:drive" { Where::Drive } else { Where::Folder };
                if place != self.draft.place {
                    self.draft.place = place;
                    self.fields[REMOTE].set("");
                    self.draft.remote.clear();
                }
            }
            "dir:up" => self.draft.direction = Direction::Up,
            "dir:down" => self.draft.direction = Direction::Down,
            "dir:both" => self.draft.direction = Direction::Both,
            "mirror" => self.draft.mirror = !self.draft.mirror,
            "every:manual" => self.draft.every = Every::Manual,
            "every:day" => self.draft.every = Every::Day,
            "every:week" => self.draft.every = Every::Week,
            "hour:less" => self.draft.hour = (self.draft.hour + 23) % 24,
            "hour:more" => self.draft.hour = (self.draft.hour + 1) % 24,
            "save" => drop(self.save()),
            "preview" => self.start(true),
            "run" => self.start(false),
            "delete" => self.delete(),
            "signin" if !self.signing => {
                self.signing = true;
                self.say(Ok("Finish signing in to Google in the web browser that opens.".into()));
                let tools = self.tools.clone();
                self.background(move || Msg::SignedIn(tools.sign_in()));
            }
            "install" if !self.installing => {
                self.installing = true;
                self.say(Ok("Installing rclone (the administrator password is asked for)…".into()));
                self.background(|| {
                    let r = std::process::Command::new("pkexec").args(["pacman", "-S", "--noconfirm", "--needed", "rclone"]).output();
                    Msg::Installed(match r {
                        Ok(o) if o.status.success() => Ok(()),
                        Ok(_) => Err("rclone was not installed. In Software, search for rclone to see why.".into()),
                        Err(e) => Err(format!("pkexec: {e}")),
                    })
                });
            }
            "stop-delete" => self.confirm_delete = false,
            _ => {}
        }
    }

    // ------------------------------------------------------------------------------------------------ drawing
    fn button(&mut self, c: &mut Canvas, hit: &str, r: Rect, label: &str, on: bool) {
        c.cursor_area(r, "pointer");
        let t = self.tokens.clone();
        let hov = r.contains(self.mouse.0, self.mouse.1);
        c.fill_rrect(r, 8.0, if on { t.accent } else if hov { t.control_hover } else { t.control_fill });
        let label = c.ellipsize(label, 12.5, true, r.w - 10.0);
        let w = c.text_width(&label, 12.5, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 12.5, true, if on { t.accent_text } else { t.text });
        self.hits.push((hit.into(), r));
    }
    fn caption(&self, c: &mut Canvas, x: f32, y: f32, text: &str) {
        c.text(x, y, text, 11.5, true, self.tokens.text_dim);
    }
    fn field(&mut self, c: &mut Canvas, i: usize, r: Rect, hint: &str) {
        let t = self.tokens.clone();
        self.fields[i].draw(c, &t, r, hint, self.focus == Some(i));
        self.hits.push((format!("field:{i}"), r));
    }
    fn draw(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let (w, h) = c.logical_size();
        self.hits.clear();
        c.text(18.0, 34.0, "Cloud Sync", 17.0, true, t.text);
        let room = ((h - 120.0) / 56.0).max(1.0) as usize;
        let at = self.book.tasks.iter().position(|x| x.id == self.draft.id).unwrap_or(0);
        for (row, task) in self.book.tasks.clone().iter().skip((at + 1).saturating_sub(room)).take(room).enumerate() {
            let r = Rect::new(12.0, 52.0 + row as f32 * 56.0, 216.0, 50.0);
            let on = task.id == self.draft.id;
            c.fill_rrect(r, 10.0, if on { [t.accent[0], t.accent[1], t.accent[2], 70] } else { t.wash(if r.contains(self.mouse.0, self.mouse.1) { 28 } else { 14 }) });
            let name = c.ellipsize(&task.name, 13.5, true, r.w - 20.0);
            c.text(r.x + 10.0, r.y + 21.0, &name, 13.5, true, t.text);
            let last = last_outcome(&self.config, task.id);
            let (words, color) = match &last {
                _ if self.running.is_some_and(|x| x.0 == task.id) => ("Running…".to_string(), t.accent),
                Some(o) if !o.ok => ("Last run failed".to_string(), t.danger),
                Some(o) => (format!("Synced {}", chrono::DateTime::from_timestamp(o.at, 0).map(|d| d.with_timezone(&chrono::Local).format("%b %-d, %H:%M").to_string()).unwrap_or_default()), t.text_dim),
                None => (task.schedule_words(), t.text_dim),
            };
            let words = c.ellipsize(&words, 11.5, false, r.w - 20.0);
            c.text(r.x + 10.0, r.y + 39.0, &words, 11.5, false, color);
            self.hits.push((format!("task:{}", task.id), r));
        }
        self.button(c, "new", Rect::new(12.0, h - 48.0, 216.0, 34.0), "New sync", self.draft.id == 0);
        c.fill_rrect(Rect::new(240.0, 16.0, 1.0, h - 32.0), 0.0, t.wash(30));
        let x = 260.0;
        let cw = w - x - 22.0;
        self.caption(c, x, 28.0, "NAME");
        self.field(c, NAME, Rect::new(x, 36.0, cw, 34.0), "Photos backup");
        self.caption(c, x, 94.0, "FOLDER ON THIS COMPUTER");
        self.field(c, LOCAL, Rect::new(x, 102.0, cw - 108.0, 34.0), "~/Pictures");
        self.button(c, "choose:local", Rect::new(x + cw - 100.0, 104.0, 100.0, 30.0), "Choose…", false);
        self.caption(c, x, 160.0, "SYNC WITH");
        let drive = self.draft.place == Where::Drive;
        self.button(c, "place:drive", Rect::new(x, 168.0, 130.0, 30.0), "Google Drive", drive);
        self.button(c, "place:folder", Rect::new(x + 136.0, 168.0, 150.0, 30.0), "Another folder", !drive);
        if drive {
            let (words, action): (&str, Option<(&str, &str)>) = if !self.rclone {
                ("Needs the free tool rclone", Some(("install", if self.installing { "Installing…" } else { "Install rclone…" })))
            } else if !self.signed_in {
                ("Not signed in yet", Some(("signin", if self.signing { "Waiting…" } else { "Sign in to Google…" })))
            } else {
                ("Signed in", None)
            };
            let words = c.ellipsize(words, 12.5, false, cw - 300.0 - 158.0);
            c.text(x + 300.0, 188.0, &words, 12.5, false, if self.signed_in { t.text_dim } else { t.text });
            if let Some((hit, label)) = action {
                self.button(c, hit, Rect::new(x + cw - 150.0, 168.0, 150.0, 30.0), label, true);
            }
            self.field(c, REMOTE, Rect::new(x, 208.0, cw, 34.0), "Folder in your Drive, for example Backups/Photos");
        } else {
            self.field(c, REMOTE, Rect::new(x, 208.0, cw - 108.0, 34.0), "A folder already synced with Drive, a disk, a share");
            self.button(c, "choose:remote", Rect::new(x + cw - 100.0, 210.0, 100.0, 30.0), "Choose…", false);
        }
        self.caption(c, x, 266.0, "DIRECTION");
        let d = self.draft.direction;
        self.button(c, "dir:up", Rect::new(x, 274.0, 130.0, 30.0), "Upload →", d == Direction::Up);
        self.button(c, "dir:down", Rect::new(x + 136.0, 274.0, 130.0, 30.0), "← Download", d == Direction::Down);
        self.button(c, "dir:both", Rect::new(x + 272.0, 274.0, 130.0, 30.0), "⇄ Both ways", d == Direction::Both);
        let note = match d {
            Direction::Both => "Changes travel both ways; the newer edit wins and what is removed is kept aside. Needs rclone.",
            _ if self.draft.mirror => "The destination is made to match. What it loses is moved aside, not deleted.",
            _ => "New and changed files are copied. Nothing is ever removed.",
        };
        if d != Direction::Both {
            let on = self.draft.mirror;
            let sw = Rect::new(x, 314.0, 36.0, 20.0);
            c.fill_rrect(sw, 10.0, if on { t.accent } else { t.wash(60) });
            c.fill_circle(if on { sw.right() - 10.0 } else { sw.x + 10.0 }, sw.y + 10.0, 8.0, [255, 255, 255, 255]);
            c.text(x + 46.0, 329.0, "Remove what was removed at the source", 12.5, false, t.text);
            self.hits.push(("mirror".into(), Rect::new(x, 312.0, 320.0, 24.0)));
        }
        let note = c.ellipsize(note, 12.0, false, cw);
        c.text(x, 354.0, &note, 12.0, false, t.text_dim);
        self.caption(c, x, 382.0, "WHEN");
        let e = self.draft.every;
        self.button(c, "every:week", Rect::new(x, 390.0, 100.0, 30.0), "Weekly", e == Every::Week);
        self.button(c, "every:day", Rect::new(x + 106.0, 390.0, 100.0, 30.0), "Daily", e == Every::Day);
        self.button(c, "every:manual", Rect::new(x + 212.0, 390.0, 120.0, 30.0), "By hand", e == Every::Manual);
        if e != Every::Manual {
            self.button(c, "hour:less", Rect::new(x + cw - 150.0, 390.0, 34.0, 30.0), "−", false);
            let hour = format!("{:02}:00", self.draft.hour);
            let hw = c.text_width(&hour, 13.5, true);
            c.text(x + cw - 75.0 - hw / 2.0, 410.0, &hour, 13.5, true, t.text);
            self.button(c, "hour:more", Rect::new(x + cw - 34.0, 390.0, 34.0, 30.0), "+", false);
        }
        if e == Every::Week {
            for (k, day) in DAYS.iter().enumerate() {
                self.button(c, &format!("day:{k}"), Rect::new(x + k as f32 * 62.0, 428.0, 56.0, 28.0), day, usize::from(self.draft.day) == k);
            }
        }
        let by = 472.0;
        self.button(c, "run", Rect::new(x, by, 100.0, 32.0), if self.running.is_some() { "Running…" } else { "Run now" }, true);
        self.button(c, "preview", Rect::new(x + 108.0, by, 150.0, 32.0), "What would change?", false);
        self.button(c, "save", Rect::new(x + 266.0, by, 80.0, 32.0), "Save", false);
        if self.draft.id != 0 {
            let label = if self.confirm_delete { "Really remove?" } else { "Remove" };
            self.button(c, "delete", Rect::new(x + cw - 130.0, by, 130.0, 32.0), label, false);
        }
        let message = c.ellipsize(&self.message, 12.5, true, cw);
        c.text(x, by + 52.0, &message, 12.5, true, if self.bad { t.danger } else { t.text });
        let log = Rect::new(x, by + 64.0, cw, (h - by - 78.0).max(20.0));
        c.fill_rrect(log, 8.0, [0, 0, 0, 90]);
        c.push_clip(log);
        let fit = ((log.h - 10.0) / 15.0).max(0.0) as usize;
        for (k, line) in self.lines.iter().skip(self.lines.len().saturating_sub(fit)).enumerate() {
            let line = c.ellipsize(line, 11.5, false, log.w - 16.0);
            c.text(log.x + 8.0, log.y + 16.0 + k as f32 * 15.0, &line, 11.5, false, [225, 228, 235, 255]);
        }
        c.pop_clip();
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-sync"
    }
    fn title(&self) -> String {
        "Cloud Sync".into()
    }
    fn initial_size(&self) -> (f32, f32) {
        SIZE
    }
    fn theme(&mut self, s: &Settings) {
        self.tokens = Tokens::from_settings(s);
    }
    fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        c.clear();
        let (w, h) = c.logical_size();
        let s = t.opaque_surface;
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, [s[0], s[1], s[2], if t.opaque || t.high_contrast { 255 } else { 214 }]);
        self.zoom = (w / SIZE.0).min(h / SIZE.1).min(1.0).max(0.3);
        let base = c.scale();
        c.set_scale(base * self.zoom);
        let mouse = self.mouse;
        self.mouse = (mouse.0 / self.zoom, mouse.1 / self.zoom);
        self.draw(c);
        self.mouse = mouse;
        c.set_scale(base);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if let Some(i) = self.dragging {
            self.fields[i].point(x / self.zoom, y / self.zoom, true);
        }
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        if button != Button::Left {
            return;
        }
        let (x, y) = (x / self.zoom, y / self.zoom);
        let hit = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone());
        self.focus = None;
        match hit {
            Some(h) => match h.strip_prefix("field:").and_then(|n| n.parse::<usize>().ok()) {
                Some(i) => {
                    self.focus = Some(i);
                    self.fields[i].point(x, y, mods.shift);
                    self.dragging = Some(i);
                }
                None => self.press_on(&h),
            },
            None => self.confirm_delete = false,
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {
        self.dragging = None;
    }
    fn wheel(&mut self, _lines: f32, _sideways: f32, _mods: Mods) {}
    fn key(&mut self, key: Key, mods: Mods) {
        match key {
            Key::Char('s') if mods.ctrl => drop(self.save()),
            Key::Char('w' | 'q') if mods.ctrl => self.requests.push(Request::Quit),
            Key::Tab => self.focus = Some(self.focus.map_or(0, |f| (f + if mods.shift { 2 } else { 1 }) % 3)),
            Key::Escape => (self.focus, self.confirm_delete) = (None, false),
            Key::Enter => drop(self.save()),
            _ => {
                if let Some(i) = self.focus {
                    match self.fields[i].key(key, mods) {
                        Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                        Outcome::Paste => self.requests.push(Request::Paste),
                        _ => {}
                    }
                    self.typed();
                }
            }
        }
    }
    fn paste(&mut self, text: Option<String>) {
        if let (Some(i), Some(t)) = (self.focus, text) {
            self.fields[i].paste(&t);
            self.typed();
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let changed = self.poll();
        let busy = self.running.is_some() || !self.other.is_empty() || self.picking.is_some();
        (changed, Duration::from_millis(if busy { 80 } else { 1000 }))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
