//! Spotlight (Super+Space): one field for everything. Applications, settings, actions, files and folders, words inside
//! text files, sticky notes, calendar events, sums and conversions, emoji, web addresses and a web search. The desktop's
//! own things are matched at once; files come from the search engine's threads a moment later (usually the same frame
//! or the next).
use super::*;
use glass_search::score::{score, words as split_words};
use glass_ui::edit::Key;
use glass_ui::caret::Line;
use glass_ui::field::Field;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

const ROW: f32 = 42.0;
const HEAD: f32 = 26.0;
const FIELD: f32 = 60.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Builtin(AppKind),
    Installed(usize),
    Setting(usize, String),
    /// A desktop action by name (see `ACTIONS` below).
    Do(&'static str),
    Open(PathBuf, bool),
    Copy(String),
    Url(String),
    Emoji(String),
    Note(u64),
    Calendar,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub category: &'static str,
    pub title: String,
    pub sub: String,
    pub act: Act,
    score: u32,
}

/// (name, other words people use, action)
const ACTIONS: [(&str, &str, &str); 16] = [
    ("Lock screen", "lock", "lock"),
    ("Sleep", "suspend standby", "sleep"),
    ("Restart", "reboot", "restart"),
    ("Shut down", "power off shutdown turn off", "shutdown"),
    ("Log out", "sign out logout quit session", "logout"),
    ("Switch light and dark mode", "dark mode light mode theme appearance night", "theme"),
    ("Do not disturb", "notifications silence focus quiet", "dnd"),
    ("Show the desktop", "minimize all hide windows", "show-desktop"),
    ("Mute or unmute sound", "volume silence audio", "mute"),
    ("Task Manager", "processes performance kill", "task-manager"),
    ("New sticky note", "note memo", "new-note"),
    ("Emoji picker", "emoji smiley symbol", "emoji"),
    ("Edit widgets", "widget desktop clock", "widgets"),
    ("Overview of windows", "mission control desktops", "overview"),
    ("Quick Settings", "wifi bluetooth volume brightness", "quick-settings"),
    ("Check for software updates", "update upgrade", "updates"),
];
const ORDER: [&str; 11] = ["Top Hit", "Calculator", "Applications", "Settings", "Actions", "Folders", "Documents", "Notes", "Events", "Emoji", "In files"];

#[derive(Default)]
pub struct Spotlight {
    pub open: Option<Open>,
    pub engine: Option<glass_search::Engine>,
    home: PathBuf,
    asked: u64,
    /// Events from the calendar file, read again when it changes: (title, when, searchable words).
    events: (Option<std::time::SystemTime>, Vec<(String, String, String)>),
}

pub struct Open {
    pub field: Field,
    /// The words as drawn, so a press lands between the letters pressed.
    line: Line,
    pub selected: usize,
    pub rows: Vec<Row>,
    scroll: f32,
    question: u64,
    files: Option<glass_search::Answer>,
    /// A power action waiting for a second Enter.
    armed: Option<&'static str>,
    preview: Option<Preview>,
    pointer: (f32, f32),
}

struct Preview {
    path: PathBuf,
    facts: Vec<(&'static str, String)>,
    picture: Option<tiny_skia::Pixmap>,
    coming: Option<Receiver<Option<tiny_skia::Pixmap>>>,
}

fn short(home: &Path, p: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(r) if r.as_os_str().is_empty() => "Home".into(),
        Ok(r) => r.display().to_string(),
        Err(_) => p.display().to_string(),
    }
}
fn size_text(n: u64) -> String {
    match n {
        0..1000 => format!("{n} bytes"),
        1000..1_000_000 => format!("{:.0} kB", n as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.2} GB", n as f64 / 1e9),
    }
}
fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn kind_name(p: &Path, folder: bool) -> String {
    if folder {
        return "Folder".into();
    }
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => "PDF document".into(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" => "Picture".into(),
        "mp4" | "mkv" | "webm" | "mov" | "avi" => "Video".into(),
        "mp3" | "flac" | "ogg" | "wav" | "m4a" | "opus" => "Music".into(),
        "txt" => "Text".into(),
        "md" | "markdown" => "Markdown".into(),
        "zip" | "tar" | "gz" | "zst" | "xz" | "7z" | "rar" => "Archive".into(),
        "" => "Document".into(),
        other => format!("{} file", other.to_uppercase()),
    }
}

impl Desktop {
    /// Start indexing `home` (a real session; tests give a folder of their own).
    pub fn start_search(&mut self, home: PathBuf) {
        let cache = glass_ui::settings::cache_dir().join("search-index");
        let look = ["Documents", "Desktop", "Downloads"].iter().map(|d| home.join(d)).chain([glass_ui::settings::data_dir().join("notes")]).collect();
        self.spotlight.engine = Some(glass_search::Engine::start(home.clone(), Some(cache), look));
        self.spotlight.home = home;
    }
    pub fn toggle_spotlight(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        if self.spotlight.open.take().is_some() {
            return;
        }
        self.launcher_open = false;
        self.qs_open = false;
        self.calendar_open = false;
        self.power_open = false;
        self.ctx = None;
        self.emoji = None;
        if let Some(e) = &self.spotlight.engine {
            e.refresh();
        }
        self.read_events();
        self.spotlight.open = Some(Open { line: Default::default(), field: Field::new("", false), selected: 0, rows: vec![], scroll: 0.0, question: 0, files: None, armed: None, preview: None, pointer: (self.ui.mx, self.ui.my) });
    }
    fn read_events(&mut self) {
        let file = glass_ui::settings::config_dir().join("calendar/events.json");
        let stamp = std::fs::metadata(&file).ok().and_then(|m| m.modified().ok());
        if stamp == self.spotlight.events.0 {
            return;
        }
        let v: serde_json::Value = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let list = v["events"]
            .as_array()
            .into_iter()
            .flatten()
            .take(5000)
            .map(|e| {
                let text = |k: &str| e[k].as_str().unwrap_or("").to_string();
                let when = e["start"].as_object().and_then(|o| o.values().next()).and_then(|v| v.as_str()).unwrap_or("");
                let when = when.get(..10).unwrap_or(when).to_string();
                let title = text("title");
                let hay = format!("{title} {} {}", text("location"), text("notes")).to_lowercase();
                (title, when, hay)
            })
            .collect();
        self.spotlight.events = (stamp, list);
    }
    /// The words changed: ask the engine and gather what the desktop itself knows.
    fn spotlight_changed(&mut self) {
        self.spotlight.asked += 1;
        let n = self.spotlight.asked;
        let Some(o) = self.spotlight.open.as_mut() else { return };
        (o.question, o.selected, o.scroll, o.armed) = (n, 0, 0.0, None);
        let text = o.field.text().to_string();
        if let Some(e) = &self.spotlight.engine {
            e.ask(n, &text);
        }
        self.gather();
    }
    /// Put the rows together from the desktop's own things and the newest file answer.
    fn gather(&mut self) {
        let Some(o) = &self.spotlight.open else { return };
        let question = o.field.text().trim().to_string();
        let files = o.files.clone().filter(|a| a.question == o.question).or_else(|| o.files.clone());
        let lower = question.to_lowercase();
        let ws = split_words(&question);
        let ws: Vec<&str> = ws.iter().map(String::as_str).collect();
        let mut rows: Vec<Row> = vec![];
        let mut add = |category: &'static str, title: String, sub: String, act: Act, score: u32| rows.push(Row { category, title, sub, act, score });
        if !question.is_empty() {
            if let Some(r) = extras::eval_expr(&question) {
                let r = extras::format_number(r);
                add("Calculator", format!("{question} = {r}"), "Enter copies the result".into(), Act::Copy(r), 5000);
            }
            if let Some((said, value)) = glass_search::convert::convert(&question) {
                add("Calculator", said, "Enter copies the result".into(), Act::Copy(value), 5000);
            }
            if let Some(url) = extras::as_web_address(&question) {
                add("Applications", format!("Open {question}"), "In the web browser".into(), Act::Url(url), 1500);
            }
            for a in APPS.iter() {
                if let Some(s) = score(&ws, &a.name.to_lowercase(), "") {
                    add("Applications", a.name.to_string(), "Application".into(), Act::Builtin(a.kind), s + 220);
                }
            }
            if self.external_launch {
                for (i, a) in self.installed.iter().enumerate() {
                    let name = a.name.to_lowercase();
                    let s = score(&ws, &name, &a.comment.to_lowercase()).map(|s| s + 220);
                    if let Some(s) = s {
                        add("Applications", a.name.clone(), if a.comment.is_empty() { "Application".into() } else { a.comment.clone() }, Act::Installed(i), s);
                    }
                }
            }
            for (name, other, id) in ACTIONS {
                if let Some(s) = score(&ws, &name.to_lowercase(), "").or_else(|| (lower.len() >= 3 && ws.iter().all(|w| other.contains(w))).then_some(450)) {
                    add("Actions", name.to_string(), "Action".into(), Act::Do(id), s + 80);
                }
            }
            for (title, when, hay) in &self.spotlight.events.1 {
                if lower.len() >= 2 && ws.iter().all(|w| hay.contains(w)) {
                    add("Events", if title.is_empty() { "(untitled)".into() } else { title.clone() }, when.clone(), Act::Calendar, 420);
                }
            }
            if lower.len() >= 2 {
                for n in &self.notes.items {
                    let text = n.text.to_lowercase();
                    if ws.iter().all(|w| text.contains(w)) {
                        let first = n.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("Sticky note");
                        add("Notes", first.chars().take(70).collect(), "Sticky note".into(), Act::Note(n.id), 430);
                    }
                }
            }
            if lower.len() >= 3 {
                for (e, name) in glass_ui::emoji::search(&lower, 4) {
                    add("Emoji", name.to_string(), "Enter types it".into(), Act::Emoji(e.to_string()), 150);
                }
            }
        }
        let settings = if lower.len() >= 2 { self.search_settings(&question) } else { vec![] };
        for (i, e) in settings.into_iter().take(4).enumerate() {
            let page = settings_pages::page_title(e.page);
            let s = glass_search::score::word_score(&lower, &e.label.to_lowercase()).unwrap_or(300);
            rows.push(Row { category: "Settings", sub: format!("Settings  ›  {page}"), act: Act::Setting(e.page, e.label.clone()), title: e.label, score: s.saturating_sub(i as u32) + 60 });
        }
        if let Some(a) = files.filter(|_| !question.is_empty()) {
            let home = self.spotlight.home.clone();
            for h in &a.files {
                let place = h.path.parent().map(|p| short(&home, p)).unwrap_or_default();
                rows.push(Row { category: if h.folder { "Folders" } else { "Documents" }, title: h.name.clone(), sub: place, act: Act::Open(h.path.clone(), h.folder), score: h.score });
            }
            for f in &a.contents {
                if !a.files.iter().any(|h| h.path == f.path) {
                    let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    rows.push(Row { category: "In files", title: name, sub: format!("Line {}: {}", f.number, f.line), act: Act::Open(f.path.clone(), false), score: 100 });
                }
            }
        }
        // the best few of each kind, in a steady order, with the best of all first
        rows.sort_by(|a, b| b.score.cmp(&a.score).then(a.title.len().cmp(&b.title.len())).then(a.title.cmp(&b.title)));
        let mut ordered: Vec<Row> = vec![];
        if let Some(best) = rows.iter().position(|r| r.category != "Emoji" && r.category != "In files") {
            let mut top = rows.remove(best);
            if top.category != "Calculator" {
                top.category = "Top Hit";
            }
            ordered.push(top);
        }
        for category in ORDER {
            let most = match category {
                "Documents" => 8,
                "Applications" => 5,
                "Folders" | "Settings" | "Actions" | "Emoji" | "In files" => 4,
                _ => 3,
            };
            ordered.extend(rows.iter().filter(|r| r.category == category).take(most).cloned());
        }
        if !question.is_empty() {
            ordered.push(Row { category: "Web", title: format!("Search the web for “{question}”"), sub: "DuckDuckGo".into(), act: Act::Url(format!("https://duckduckgo.com/?q={}", encode(&question))), score: 0 });
        }
        if let Some(o) = self.spotlight.open.as_mut() {
            // the selection stays on the same thing while results arrive
            let held = (o.selected > 0).then(|| o.rows.get(o.selected).map(|r| r.act.clone())).flatten();
            o.rows = ordered;
            o.selected = held.and_then(|h| o.rows.iter().position(|r| r.act == h)).unwrap_or(0);
        }
    }
    pub fn spotlight_rows(&self) -> &[Row] {
        self.spotlight.open.as_ref().map_or(&[], |o| &o.rows)
    }
    /// Is a file answer still on its way?
    pub fn spotlight_waiting(&self) -> bool {
        self.spotlight.engine.is_some() && self.spotlight.open.as_ref().is_some_and(|o| !o.field.text().trim().is_empty() && o.files.as_ref().is_none_or(|a| a.question != o.question || !a.complete))
    }
    pub(super) fn tick_spotlight(&mut self) {
        let Some(answer) = self.spotlight.engine.as_ref().and_then(|e| e.poll()) else { return };
        let Some(o) = self.spotlight.open.as_mut() else { return };
        if answer.question == o.question {
            o.files = Some(answer);
            self.gather();
        }
    }
    /// Do what the selected row says. `reveal`: show a file in its folder instead.
    pub fn spotlight_choose(&mut self, reveal: bool) {
        let Some(o) = self.spotlight.open.as_mut() else { return };
        let Some(row) = o.rows.get(o.selected).cloned() else { return };
        if let Act::Do(id @ ("restart" | "shutdown")) = row.act {
            // asked twice: nothing is lost by one stray Enter
            if o.armed != Some(id) {
                o.armed = Some(id);
                return;
            }
        }
        self.spotlight.open = None;
        glass_ui::sound::cue(glass_ui::sound::Sfx::Pop);
        match row.act {
            Act::Builtin(kind) => self.open_app(kind),
            Act::Installed(i) => {
                if let Some(argv) = self.installed.get(i).map(crate::apps::launch_argv) {
                    self.events.push(ShellEvent::Launch { argv });
                }
            }
            Act::Setting(page, label) => self.open_setting(page, &label),
            Act::Do(id) => match id {
                "sleep" => self.run_power(crate::services::PowerAction::Suspend),
                "restart" => self.run_power(crate::services::PowerAction::Reboot),
                "shutdown" => self.run_power(crate::services::PowerAction::PowerOff),
                "theme" => self.apply_ctx(menus::CtxAct::ToggleTheme),
                "dnd" => {
                    self.settings.dnd = !self.settings.dnd;
                    self.settings_dirty = true;
                }
                "updates" => {
                    self.open_settings_page(settings_pages::P_UPDATES);
                    self.check_updates(false);
                }
                other => self.run_action(other),
            },
            Act::Open(path, folder) => {
                let text = path.display().to_string();
                let argv = if reveal {
                    vec![glass_ui::beside_program("glass-files"), "--select".into(), text]
                } else if folder {
                    vec![glass_ui::beside_program("glass-files"), text]
                } else {
                    vec!["xdg-open".into(), text]
                };
                self.events.push(ShellEvent::Launch { argv });
            }
            Act::Copy(text) => {
                self.events.push(ShellEvent::SetClipboard(text.clone()));
                self.notify("Copied", &text);
            }
            Act::Url(url) => {
                self.open_url(&url);
            }
            Act::Emoji(e) => self.choose_emoji(&e, false),
            Act::Note(id) => self.edit_note(id),
            Act::Calendar => {
                self.events.push(ShellEvent::Launch { argv: vec![glass_ui::beside_program("glass-calendar")] });
            }
        }
    }
    pub(super) fn spotlight_key(&mut self, key: Key) {
        let m = self.key_mods;
        let Some(o) = self.spotlight.open.as_mut() else { return };
        let n = o.rows.len();
        match key {
            Key::Escape => {
                if o.field.text().is_empty() {
                    self.spotlight.open = None;
                } else {
                    o.field.set("");
                    self.spotlight_changed();
                }
            }
            Key::Up | Key::Down => {
                o.armed = None;
                if n > 0 {
                    o.selected = (o.selected + if key == Key::Up { n - 1 } else { 1 }) % n;
                }
                // keep the selected row in view at the next drawing
                o.scroll = -1.0 - o.scroll.abs();
            }
            Key::Enter => self.spotlight_choose(false),
            // Tab shows a file where it is
            Key::Tab => self.spotlight_choose(true),
            _ => {
                let before = o.field.text().to_string();
                let out = o.field.key(key, m);
                if o.field.text() != before {
                    self.spotlight_changed();
                }
                self.clipboard_of(out);
            }
        }
    }
    pub(super) fn spotlight_text(&mut self, text: &str) {
        if let Some(o) = self.spotlight.open.as_mut() {
            o.field.paste(text);
            self.spotlight_changed();
        }
    }
    pub(super) fn spotlight_wheel(&mut self, lines: f32) -> bool {
        let Some(o) = self.spotlight.open.as_mut() else { return false };
        o.scroll = (o.scroll.abs() + lines * ROW).max(0.0);
        true
    }
    pub fn spotlight_rect(&self) -> Rect {
        let s = self.primary();
        let o = self.spotlight.open.as_ref();
        let wide = o.is_some_and(|o| matches!(o.rows.get(o.selected).map(|r| &r.act), Some(Act::Open(..))));
        let w = (if wide { 920.0f32 } else { 660.0 }).min(s.w - 24.0);
        let content = o.map_or(0.0, |o| o.rows.len() as f32 * ROW + categories(&o.rows) as f32 * HEAD);
        let top = s.y + (s.h * 0.16).min(150.0);
        let h = FIELD + if content > 0.0 { (content + 14.0).max(if wide { 330.0 } else { 0.0 }).min((s.bottom() - top - FIELD - 90.0).max(120.0)) } else { 0.0 };
        Rect::new(s.x + (s.w - w) / 2.0, top, w, h)
    }
    fn preview(&mut self, path: &Path, folder: bool) {
        let Some(o) = self.spotlight.open.as_mut() else { return };
        if o.preview.as_ref().is_some_and(|p| p.path == path) {
            if let Some(p) = o.preview.as_mut() {
                if let Some(Ok(pm)) = p.coming.as_ref().map(Receiver::try_recv) {
                    p.picture = pm;
                    p.coming = None;
                }
            }
            return;
        }
        let meta = std::fs::metadata(path).ok();
        let mut facts = vec![("Kind", kind_name(path, folder))];
        if let Some(m) = &meta {
            if !folder {
                facts.push(("Size", size_text(m.len())));
            } else {
                facts.push(("Items", std::fs::read_dir(path).map_or(0, |d| d.take(10_000).count()).to_string()));
            }
            if let Ok(t) = m.modified() {
                facts.push(("Changed", chrono::DateTime::<chrono::Local>::from(t).format("%-d %b %Y, %H:%M").to_string()));
            }
        }
        facts.push(("Where", path.parent().map(|p| short(&self.spotlight.home, p)).unwrap_or_default()));
        // pictures are drawn on another thread: a big one must not hold up typing
        let picture = !folder && meta.is_some_and(|m| m.len() < 80 << 20) && glass_ui::library::kind_of(path) == Some(glass_ui::library::Kind::Still);
        let coming = picture.then(|| {
            let (tx, rx) = channel();
            let p = path.to_path_buf();
            std::thread::spawn(move || {
                let _ = tx.send(glass_ui::library::thumbnail(&p, 480, 300));
            });
            rx
        });
        o.preview = Some(Preview { path: path.to_path_buf(), facts, picture: None, coming });
    }
    pub(super) fn draw_spotlight(&mut self, c: &mut Canvas) {
        if self.spotlight.open.is_none() {
            return;
        }
        let card = self.spotlight_rect();
        let t = self.tokens.clone();
        let selected_file = self.spotlight.open.as_ref().and_then(|o| match o.rows.get(o.selected).map(|r| &r.act) {
            Some(Act::Open(p, folder)) => Some((p.clone(), *folder)),
            _ => None,
        });
        if let Some((p, folder)) = &selected_file {
            self.preview(p, *folder);
        }
        c.soft_shadow(card, 22.0, 34.0, 0.95);
        c.glass(card, t.rad(22.0), &t);
        // legible over anything: a little more body than other panels
        c.fill_rrect(card, t.rad(22.0), [t.opaque_surface[0], t.opaque_surface[1], t.opaque_surface[2], 120]);
        // the magnifier and the words
        let (mx, my) = (card.x + 30.0, card.y + FIELD / 2.0 - 2.0);
        c.stroke_rrect(Rect::new(mx - 9.0, my - 9.0, 18.0, 18.0), 9.0, 2.2, t.text_dim);
        c.line(mx + 6.5, my + 6.5, mx + 13.0, my + 13.0, 2.6, t.text_dim);
        let text = self.spotlight.open.as_ref().map(|o| o.field.text().to_string()).unwrap_or_default();
        let tx = card.x + 58.0;
        let ty = card.y + FIELD / 2.0 + 7.5;
        let (px, py, clicked, down) = (self.ui.mx, self.ui.my, self.ui.clicked, self.ui.down);
        if let Some(o) = self.spotlight.open.as_mut() {
            // a press in the words puts the cursor there; dragging selects
            if down && Rect::new(tx - 8.0, card.y, card.right() - tx, FIELD - 4.0).contains(px, py) {
                let at = o.line.at(&text, px);
                let anchor = if clicked { at } else { o.field.ed.primary().anchor };
                o.field.ed.select(anchor, at);
            }
            let sel = o.field.ed.primary();
            let x = o.line.place(c, &text, 22.0, tx, card.w - 110.0, sel.head, true, false);
            c.push_clip(Rect::new(tx - 3.0, ty - 24.0, card.w - 104.0, 34.0));
            if !sel.is_empty() {
                let (a, b) = (o.line.x_of(sel.start()), o.line.x_of(sel.end()));
                c.fill_rrect(Rect::new(a, ty - 20.0, b - a, 27.0), 3.0, [t.accent[0], t.accent[1], t.accent[2], 110]);
            }
            if text.is_empty() {
                c.text(tx, ty, "Spotlight Search", 22.0, false, t.text_dim);
                c.fill_rrect(Rect::new(tx - 2.0, ty - 19.0, 2.0, 24.0), 1.0, t.accent);
            } else {
                c.text(x, ty, &text, 22.0, false, t.text);
                c.fill_rrect(Rect::new(o.line.x_of(sel.head), ty - 19.0, 2.0, 24.0), 1.0, t.accent);
            }
            c.pop_clip();
        }
        let moved = self.spotlight.open.as_mut().is_some_and(|o| {
            let now = (self.ui.mx, self.ui.my);
            let m = o.pointer != now;
            o.pointer = now;
            m
        });
        let mut choose = false;
        if card.h > FIELD + 1.0 {
            c.fill_rrect(Rect::new(card.x + 16.0, card.y + FIELD - 1.0, card.w - 32.0, 1.0), 0.0, t.wash(40));
            let side = if selected_file.is_some() && card.w > 800.0 { 300.0 } else { 0.0 };
            let list = Rect::new(card.x + 8.0, card.y + FIELD + 4.0, card.w - 16.0 - side, card.h - FIELD - 10.0);
            let (rows, selected, mut scroll, armed) = self.spotlight.open.as_ref().map(|o| (o.rows.clone(), o.selected, o.scroll, o.armed)).unwrap_or_default();
            // where each row goes
            let mut at = vec![];
            let (mut y, mut last) = (0.0, "");
            for r in &rows {
                if r.category != last {
                    last = r.category;
                    y += HEAD;
                }
                at.push(y);
                y += ROW;
            }
            if scroll < 0.0 {
                // the keyboard moved: bring the selection into view
                scroll = -scroll - 1.0;
                if let Some(&top) = at.get(selected) {
                    scroll = scroll.clamp((top + ROW - list.h).max(0.0), (top - HEAD).max(0.0));
                }
            }
            scroll = scroll.min((y - list.h).max(0.0));
            c.push_clip(list);
            let mut last = "";
            let mut hovered = None;
            for (i, r) in rows.iter().enumerate() {
                let ry = list.y + at[i] - scroll;
                if r.category != last {
                    last = r.category;
                    if ry - HEAD < list.bottom() && ry > list.y {
                        c.text(list.x + 12.0, ry - 8.0, last, 11.5, true, t.text_dim);
                    }
                }
                let row = Rect::new(list.x, ry, list.w, ROW);
                if row.bottom() < list.y || row.y > list.bottom() {
                    continue;
                }
                if list.contains(self.ui.mx, self.ui.my) && row.contains(self.ui.mx, self.ui.my) {
                    hovered = Some(i);
                }
                let on = i == selected;
                if on {
                    c.fill_rrect(row.inset(1.0), 10.0, [t.accent[0], t.accent[1], t.accent[2], 210]);
                }
                let ink = if on { [255, 255, 255, 255] } else { t.text };
                let dim = if on { [255, 255, 255, 205] } else { t.text_dim };
                self.spotlight_icon(c, Rect::new(row.x + 10.0, row.y + 6.0, 30.0, 30.0), &r.act);
                self.reg_crop(&format!("spot:{i}"), row);
                let sub = match (&r.act, armed) {
                    (Act::Do(id), Some(a)) if *id == a && on => "Press Enter again to confirm".to_string(),
                    _ => r.sub.clone(),
                };
                let title = c.ellipsize(&r.title, 14.0, false, row.w - 62.0);
                let sub = c.ellipsize(&sub, 11.5, false, row.w - 62.0);
                c.text(row.x + 50.0, row.y + 19.0, &title, 14.0, false, ink);
                c.text(row.x + 50.0, row.y + 34.0, &sub, 11.5, false, dim);
            }
            c.pop_clip();
            if let Some(o) = self.spotlight.open.as_mut() {
                o.scroll = scroll;
                // a moving pointer picks the row; a resting one leaves the keyboard in charge
                if let Some(h) = hovered {
                    if moved || self.ui.clicked {
                        o.selected = h;
                    }
                }
            }
            choose = hovered.is_some() && self.ui.clicked;
            if side > 0.0 {
                let area = Rect::new(card.right() - side - 2.0, card.y + FIELD + 4.0, side - 8.0, card.h - FIELD - 10.0);
                c.fill_rrect(Rect::new(area.x, area.y + 6.0, 1.0, area.h - 12.0), 0.0, t.wash(40));
                // taken out while it is drawn, then put back
                let preview = self.spotlight.open.as_mut().and_then(|o| o.preview.take());
                if let Some(p) = &preview {
                    c.push_clip(area);
                    let cx = area.x + area.w / 2.0;
                    let mut y = area.y + 12.0;
                    match &p.picture {
                        Some(pm) => {
                            let r = Rect::new(area.x + 16.0, y, area.w - 32.0, (area.w - 32.0) * pm.height() as f32 / pm.width() as f32);
                            c.draw_image_k(r.x, r.y, pm, r.w * c.scale() / pm.width() as f32, 8.0);
                            y = r.bottom() + 14.0;
                        }
                        None => {
                            let folder = p.facts.first().is_some_and(|f| f.1 == "Folder");
                            let r = Rect::new(cx - 36.0, y + 6.0, 72.0, 72.0);
                            self.spotlight_icon(c, r, &Act::Open(p.path.clone(), folder));
                            y = r.bottom() + 16.0;
                        }
                    }
                    let name = p.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let name = c.ellipsize(&name, 14.0, true, area.w - 24.0);
                    let w = c.text_width(&name, 14.0, true);
                    c.text(cx - w / 2.0, y + 12.0, &name, 14.0, true, t.text);
                    y += 30.0;
                    for (k, v) in &p.facts {
                        c.text(area.x + 16.0, y + 12.0, k, 11.5, false, t.text_dim);
                        let v = c.ellipsize(v, 11.5, false, area.w - 104.0);
                        c.text(area.x + 80.0, y + 12.0, &v, 11.5, false, t.text);
                        y += 19.0;
                    }
                    c.text(area.x + 16.0, (y + 22.0).min(area.bottom() - 8.0), "Enter opens  ·  Tab shows it in Files", 11.0, false, t.text_dim);
                    c.pop_clip();
                }
                if let Some(o) = self.spotlight.open.as_mut() {
                    o.preview = preview;
                }
            }
        }
        if choose {
            self.ui.clicked = false;
            self.spotlight_choose(false);
        } else if self.ui.clicked && !card.contains(self.ui.mx, self.ui.my) {
            self.spotlight.open = None;
        } else if card.contains(self.ui.mx, self.ui.my) {
            self.ui.clicked = false;
        }
        self.settings_busy = true;
    }
    fn spotlight_icon(&mut self, c: &mut Canvas, r: Rect, act: &Act) {
        let t = self.tokens.clone();
        let tile = |c: &mut Canvas, color: [u8; 4], text: &str, size: f32| {
            c.fill_rrect(r, r.w * 0.26, color);
            let w = c.text_width(text, size, true);
            c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + size * 0.36, text, size, true, [255, 255, 255, 255]);
        };
        match act {
            Act::Builtin(kind) => app_icon(c, r, app_icon_of(*kind)),
            Act::Installed(i) => match self.installed_icon(*i) {
                Some(pm) => glass_ui::icons::themed_icon(c, r, &pm),
                None => app_icon(c, r, self.installed.get(*i).and_then(|a| glass_ui::icons::for_app(&a.id)).unwrap_or(Icon::Generic)),
            },
            Act::Setting(..) => app_icon(c, r, Icon::Settings),
            Act::Open(_, true) => app_icon(c, r, Icon::Files),
            Act::Open(path, false) => {
                let page = Rect::new(r.x + r.w * 0.14, r.y + r.h * 0.04, r.w * 0.72, r.h * 0.92);
                c.fill_rrect(page, r.w * 0.1, [244, 246, 252, 255]);
                c.stroke_rrect(page.inset(0.5), r.w * 0.1, 1.0, [150, 160, 180, 160]);
                let ext: String = path.extension().and_then(|e| e.to_str()).unwrap_or("").chars().take(4).collect::<String>().to_uppercase();
                let size = r.w * 0.23;
                let w = c.text_width(&ext, size, true);
                c.text(r.x + (r.w - w) / 2.0, page.bottom() - r.h * 0.18, &ext, size, true, [60, 90, 160, 255]);
                for k in 0..3 {
                    c.fill_rrect(Rect::new(page.x + page.w * 0.2, page.y + page.h * (0.18 + 0.12 * k as f32), page.w * (0.6 - 0.1 * (k % 2) as f32), r.h * 0.035), 1.0, [160, 172, 195, 255]);
                }
            }
            Act::Do(_) => tile(c, [112, 120, 145, 255], "⚡", r.w * 0.5),
            Act::Copy(_) => tile(c, [240, 150, 60, 255], "=", r.w * 0.6),
            Act::Url(_) => {
                c.fill_rrect(r, r.w * 0.26, [60, 140, 240, 255]);
                let o = r.inset(r.w * 0.2);
                c.stroke_rrect(o, o.w / 2.0, 1.6, [255, 255, 255, 240]);
                c.line(o.x, o.y + o.h / 2.0, o.right(), o.y + o.h / 2.0, 1.4, [255, 255, 255, 240]);
                c.stroke_rrect(Rect::new(o.x + o.w * 0.27, o.y, o.w * 0.46, o.h), o.w * 0.23, 1.2, [255, 255, 255, 220]);
            }
            Act::Emoji(e) => {
                let w = c.text_width(e, r.w * 0.7, false);
                c.text(r.x + (r.w - w) / 2.0, r.y + r.h * 0.76, e, r.w * 0.7, false, t.text);
            }
            Act::Note(_) => app_icon(c, r, Icon::Notes),
            Act::Calendar => app_icon(c, r, Icon::Calendar),
        }
    }
}

fn categories(rows: &[Row]) -> usize {
    let mut n = 0;
    let mut last = "";
    for r in rows {
        if r.category != last {
            (last, n) = (r.category, n + 1);
        }
    }
    n
}
