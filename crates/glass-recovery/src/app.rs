//! The recovery screens: start normally, disk utility, reset a password, erase the computer, a text terminal.
//! Drawing and input only; everything that touches the system is a `Job` the caller runs.
use glass_installer::partition_ui::Editor;
use glass_installer::valid_password;
use glass_ui::caret::{Caret, Style};
use glass_ui::edit::Mods;
use glass_ui::{Canvas, Rect, Tokens};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Loading,
    Menu,
    Disks,
    Unlock,
    Reset,
    Erase,
    Working,
    Notice,
}
/// What the person came for (kept while the disk is being unlocked).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Goal {
    Reset,
    Erase,
    Terminal,
}
/// What happens when the recovery screens end or step aside.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outcome {
    Continue,
    Terminal,
    Restart,
    Shutdown,
}
#[derive(Clone, PartialEq)]
pub enum Job {
    /// Find the installed system; says whether it is locked.
    Find,
    Unlock(String),
    Users,
    SetPassword { user: String, password: String },
    Erase,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Found { locked: bool },
    Unlocked,
    Users(Vec<String>),
    PasswordSet,
    Erased,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Tab,
    BackTab,
    Enter,
    Escape,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Delete,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Start,
    Disks,
    Reset,
    Erase,
    Terminal,
    Restart,
    Shutdown,
    Back,
    Field(usize),
    User(usize),
    Unlock,
    SavePassword,
    EraseNow,
    Editor(usize),
}

const PASSPHRASE: usize = 0;
const PASS: usize = 1;
const PASS2: usize = 2;
const WORD: usize = 3;
const LABELS: [&str; 4] = ["Encryption passphrase", "New password", "Repeat the new password", "Type ERASE to confirm"];

pub struct App {
    pub page: Page,
    goal: Goal,
    pub fields: [String; 4],
    carets: [Caret; 4],
    pub users: Vec<String>,
    pub user: usize,
    pub error: String,
    pub notice: (String, String),
    /// After an erase the only way on is to restart.
    erased: bool,
    job: Option<Job>,
    waiting: Option<Job>,
    pub outcome: Option<Outcome>,
    pub editor: Option<Editor>,
    editor_hits: Vec<String>,
    reader: fn() -> Vec<glass_installer::disks::Device>,
    pub focus: usize,
    pub hits: Vec<(Rect, Hit)>,
    order: Vec<Hit>,
    pub pointer: Option<(f32, f32)>,
    /// The keyboard layout typing uses here.
    pub layout: String,
    zoom: f32,
    pub since: Instant,
    backdrop: Option<(u32, u32, tiny_skia::Pixmap)>,
    tokens: Tokens,
}

/// How long the mark and its loading bar show before the menu.
pub const LOADING: Duration = Duration::from_millis(1100);

impl App {
    pub fn new(reader: fn() -> Vec<glass_installer::disks::Device>) -> App {
        let settings = glass_ui::Settings { theme: 1, ..Default::default() };
        App {
            page: Page::Loading,
            goal: Goal::Terminal,
            fields: Default::default(),
            carets: Default::default(),
            users: vec![],
            user: 0,
            error: String::new(),
            notice: Default::default(),
            erased: false,
            job: None,
            waiting: None,
            outcome: None,
            editor: None,
            editor_hits: vec![],
            reader,
            focus: 0,
            hits: vec![],
            order: vec![],
            pointer: None,
            layout: "us".into(),
            zoom: 1.0,
            since: Instant::now(),
            backdrop: None,
            tokens: Tokens::from_settings(&settings),
        }
    }
    /// The next thing for the system to do, once.
    pub fn take_job(&mut self) -> Option<Job> {
        let j = self.job.take()?;
        self.waiting = Some(j.clone());
        Some(j)
    }
    fn ask(&mut self, j: Job) {
        self.job = Some(j);
        self.error.clear();
        self.page = Page::Working;
    }
    fn goto(&mut self, p: Page) {
        self.page = p;
        self.focus = 0;
        self.error.clear();
    }
    fn home(&mut self) {
        if self.erased {
            return;
        }
        self.fields = Default::default();
        self.editor = None;
        self.goto(Page::Menu);
    }
    pub fn finished(&mut self, result: Result<Answer, String>) {
        let was = self.waiting.take();
        match result {
            Ok(Answer::Found { locked: true }) => self.goto(Page::Unlock),
            Ok(Answer::Found { locked: false }) | Ok(Answer::Unlocked) => {
                self.fields[PASSPHRASE].clear();
                match self.goal {
                    Goal::Reset => self.ask(Job::Users),
                    Goal::Erase => self.goto(Page::Erase),
                    Goal::Terminal => {
                        self.goto(Page::Menu);
                        self.outcome = Some(Outcome::Terminal);
                    }
                }
            }
            Ok(Answer::Users(u)) => {
                self.users = u;
                self.user = 0;
                self.goto(Page::Reset);
            }
            Ok(Answer::PasswordSet) => {
                let user = self.users.get(self.user).cloned().unwrap_or_default();
                self.fields = Default::default();
                self.notice = ("Password changed".into(), format!("Sign in as \"{user}\" with the new password."));
                self.goto(Page::Notice);
            }
            Ok(Answer::Erased) => {
                self.erased = true;
                self.notice = ("This computer is erased".into(), "Accounts, passwords and files are gone. Its next start says hello.".into());
                self.goto(Page::Notice);
            }
            Err(e) => {
                // back to where it was asked, with the reason
                match was {
                    Some(Job::Unlock(_)) => self.goto(Page::Unlock),
                    Some(Job::SetPassword { .. }) => self.goto(Page::Reset),
                    Some(Job::Erase) => self.goto(Page::Erase),
                    // a terminal is still useful when no system can be found
                    Some(Job::Find) if self.goal == Goal::Terminal => {
                        self.goto(Page::Menu);
                        self.outcome = Some(Outcome::Terminal);
                        return;
                    }
                    _ => self.goto(Page::Menu),
                }
                self.error = e;
            }
        }
    }
    pub fn animating(&self) -> bool {
        matches!(self.page, Page::Loading | Page::Working) || self.editor.as_ref().is_some_and(|e| e.busy())
    }
    /// Time passing. Says whether anything changed.
    pub fn tick(&mut self) -> bool {
        let mut changed = false;
        if self.page == Page::Loading && self.since.elapsed() >= LOADING {
            self.goto(Page::Menu);
            changed = true;
        }
        if let Some(e) = self.editor.as_mut() {
            changed |= e.poll();
        }
        changed
    }
    pub fn activate(&mut self, h: Hit) {
        match h {
            Hit::Start => self.outcome = Some(Outcome::Continue),
            Hit::Restart => self.outcome = Some(Outcome::Restart),
            Hit::Shutdown => self.outcome = Some(Outcome::Shutdown),
            Hit::Disks => {
                self.editor = Some(Editor::new(self.reader));
                self.goto(Page::Disks);
            }
            Hit::Reset | Hit::Erase | Hit::Terminal => {
                self.goal = match h {
                    Hit::Reset => Goal::Reset,
                    Hit::Erase => Goal::Erase,
                    _ => Goal::Terminal,
                };
                self.fields = Default::default();
                self.ask(Job::Find);
            }
            Hit::Back => {
                if !self.editor.as_ref().is_some_and(|e| e.busy()) {
                    self.home();
                }
            }
            Hit::Field(_) => {}
            Hit::User(i) => self.user = i,
            Hit::Unlock => {
                if self.fields[PASSPHRASE].is_empty() {
                    self.error = "Enter the passphrase".into();
                } else {
                    self.ask(Job::Unlock(self.fields[PASSPHRASE].clone()));
                }
            }
            Hit::SavePassword => match valid_password(&self.fields[PASS], &self.fields[PASS2]) {
                Err(e) => self.error = e.into(),
                Ok(()) => {
                    if let Some(user) = self.users.get(self.user).cloned() {
                        self.ask(Job::SetPassword { user, password: self.fields[PASS].clone() });
                    }
                }
            },
            Hit::EraseNow => {
                if self.fields[WORD].trim() == "ERASE" {
                    self.ask(Job::Erase);
                } else {
                    self.error = "Type ERASE (in capital letters) to confirm".into();
                }
            }
            Hit::Editor(k) => {
                if let (Some(name), Some(e)) = (self.editor_hits.get(k).cloned(), self.editor.as_mut()) {
                    e.press(&name);
                }
            }
        }
    }
    /// A key press: what it means, and what it types in the current layout.
    pub fn key(&mut self, key: Key, text: &str) {
        // the person may still be holding Esc as the screens come up
        if matches!(self.page, Page::Loading | Page::Working) {
            return;
        }
        let n = self.order.len().max(1);
        match key {
            Key::Tab => self.focus = (self.focus + 1) % n,
            Key::BackTab => self.focus = (self.focus + n - 1) % n,
            Key::Down | Key::Right if !matches!(self.order.get(self.focus), Some(Hit::Field(_))) => self.focus = (self.focus + 1) % n,
            Key::Up | Key::Left if !matches!(self.order.get(self.focus), Some(Hit::Field(_))) => self.focus = (self.focus + n - 1) % n,
            Key::Down => self.focus = (self.focus + 1) % n,
            Key::Up => self.focus = (self.focus + n - 1) % n,
            Key::Escape => {
                if self.page != Page::Menu {
                    self.activate(Hit::Back);
                }
            }
            Key::Enter => match self.order.get(self.focus).copied() {
                Some(Hit::Field(i)) => {
                    if matches!(self.order.get(self.focus + 1), Some(Hit::Field(_))) {
                        self.focus += 1;
                    } else {
                        match i {
                            PASSPHRASE => self.activate(Hit::Unlock),
                            PASS | PASS2 => self.activate(Hit::SavePassword),
                            // erasing always takes pressing the button itself
                            _ => self.focus += 1,
                        }
                    }
                }
                Some(h) => self.activate(h),
                None => {}
            },
            Key::Backspace | Key::Delete | Key::Left | Key::Right | Key::Home | Key::End => {
                if let Some(Hit::Field(i)) = self.order.get(self.focus).copied() {
                    use glass_ui::edit::Key as Edit;
                    let key = match key {
                        Key::Backspace => Edit::Backspace,
                        Key::Delete => Edit::Delete,
                        Key::Left => Edit::Left,
                        Key::Right => Edit::Right,
                        Key::Home => Edit::Home,
                        _ => Edit::End,
                    };
                    let secret = i != WORD;
                    self.carets[i].key(&mut self.fields[i], key, Mods::default(), 256, secret);
                    self.error.clear();
                }
            }
            _ => {
                if let Some(Hit::Field(i)) = self.order.get(self.focus).copied() {
                    if text.chars().any(|c| !c.is_control()) {
                        self.carets[i].insert(&mut self.fields[i], text, 256);
                        self.error.clear();
                    }
                } else if text == " " {
                    if let Some(h) = self.order.get(self.focus).copied() {
                        self.activate(h);
                    }
                }
            }
        }
    }
    /// The pointer pressed at a screen position.
    pub fn click(&mut self, x: f32, y: f32) {
        if matches!(self.page, Page::Loading | Page::Working) {
            return;
        }
        let (x, y) = (x / self.zoom, y / self.zoom);
        if let Some(h) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1) {
            if let Some(p) = self.order.iter().position(|o| *o == h) {
                self.focus = p;
            }
            if let Hit::Field(i) = h {
                // the cursor goes where the box was clicked
                self.carets[i].press(&self.fields[i], x, false);
                self.carets[i].release();
            }
            self.activate(h);
        }
    }

    // ------------------------------------------------------------------------------------------------ drawing
    pub fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let (pw, ph) = (c.width() as u32, c.height() as u32);
        c.set_scale(1.0);
        c.clear();
        self.hits.clear();
        self.order.clear();
        if matches!(self.page, Page::Loading | Page::Working) {
            // black, the mark, a slim bar: like every Nacre loading screen
            c.fill_rrect(Rect::new(0.0, 0.0, pw as f32, ph as f32), 0.0, [0, 0, 0, 255]);
            self.zoom = (ph as f32 / 800.0).clamp(0.5, 3.0);
            c.set_scale(self.zoom);
            let (w, h) = c.logical_size();
            if self.page == Page::Loading {
                loading(c, w, h, (self.since.elapsed().as_secs_f32() / LOADING.as_secs_f32()).min(1.0), "");
            } else {
                let what = match self.waiting.as_ref().or(self.job.as_ref()) {
                    Some(Job::Find) => "Looking for Nacre…",
                    Some(Job::Unlock(_)) => "Unlocking…",
                    Some(Job::Erase) => "Erasing. Keep the computer on…",
                    _ => "One moment…",
                };
                // nobody knows how long it takes: the bar sweeps
                let phase = (self.since.elapsed().as_secs_f32() * 0.6).fract();
                loading(c, w, h, -phase.max(0.001), what);
            }
            return;
        }
        if self.backdrop.as_ref().is_none_or(|b| b.0 != pw || b.1 != ph) {
            self.backdrop = Some((pw, ph, glass_ui::hello::backdrop(pw, ph)));
        }
        if let Some((.., pm)) = &self.backdrop {
            if c.pm.data().len() == pm.data().len() {
                c.pm.data_mut().copy_from_slice(pm.data());
            }
        }
        self.zoom = (pw as f32 / 940.0).min(ph as f32 / 660.0).clamp(0.4, 4.0);
        c.set_scale(self.zoom);
        let (w, h) = c.logical_size();
        let card = Rect::new((w - 720.0) / 2.0, (h - 620.0) / 2.0, 720.0, 620.0);
        c.soft_shadow(card, 26.0, 40.0, 0.9);
        c.fill_rrect(card, 26.0, [22, 22, 34, 236]);
        c.stroke_rrect(card.inset(0.5), 26.0, 1.0, [255, 255, 255, 36]);
        let (x, cw, top, foot) = (card.x + 50.0, card.w - 100.0, card.y + 22.0, card.bottom());
        glass_ui::brand::lockup(c, x, top + 17.0, 34.0, "Recovery", t.text, t.text_dim);
        let y = top + 54.0;
        let mouse = self.pointer.map(|p| (p.0 / self.zoom, p.1 / self.zoom)).unwrap_or((-1.0, -1.0));
        match self.page {
            Page::Loading => {}
            Page::Menu => {
                self.title(c, x, y, "What would you like to do?", "Use the arrows and Enter, or the pointer.");
                let tiles = [
                    (Hit::Start, "Start Nacre", "Continue starting the computer as usual"),
                    (Hit::Disks, "Disk utility", "Look at, create, format and delete partitions"),
                    (Hit::Reset, "Reset a password", "For an account whose password is forgotten"),
                    (Hit::Erase, "Erase this computer", "Remove all accounts, passwords and files"),
                    (Hit::Terminal, "Recovery terminal", "A text-only Arch shell inside the installed system"),
                ];
                for (k, (hit, name, sub)) in tiles.into_iter().enumerate() {
                    let r = Rect::new(x, y + 66.0 + k as f32 * 70.0, cw, 60.0);
                    self.tile(c, r, hit, mouse);
                    icon(c, Rect::new(r.x + 14.0, r.y + 12.0, 36.0, 36.0), hit);
                    c.text(r.x + 66.0, r.y + 26.0, name, 15.5, true, t.text);
                    c.text(r.x + 66.0, r.y + 46.0, sub, 12.5, false, t.text_dim);
                }
                let by = foot - 66.0;
                self.button(c, Rect::new(x + cw - 270.0, by, 130.0, 38.0), "Restart", Hit::Restart, false, mouse);
                self.button(c, Rect::new(x + cw - 130.0, by, 130.0, 38.0), "Shut down", Hit::Shutdown, false, mouse);
            }
            Page::Disks => {
                self.title(c, x, y, "Disk utility", "Nothing changes until you press Apply.");
                if let Some(e) = &self.editor {
                    let found = e.draw(c, Rect::new(x, y + 60.0, cw, foot - y - 60.0 - 90.0), &t, mouse);
                    self.editor_hits = found.iter().map(|h| h.0.clone()).collect();
                    for (k, (_, r)) in found.iter().enumerate() {
                        self.hits.push((*r, Hit::Editor(k)));
                        self.order.push(Hit::Editor(k));
                    }
                    if let Some(Hit::Editor(k)) = self.order.get(self.focus) {
                        c.stroke_rrect(found[*k].1.inset(-1.0), 8.0, 2.0, t.text);
                    }
                }
                self.button(c, Rect::new(x, foot - 66.0, 120.0, 38.0), "Back", Hit::Back, false, mouse);
            }
            Page::Unlock => {
                self.title(c, x, y, "This computer is encrypted", "Enter its passphrase to reach the files.");
                self.field(c, Rect::new(x, y + 72.0, cw, 50.0), PASSPHRASE, true);
                c.text(x, y + 146.0, &format!("Keyboard layout here: {}", self.layout), 12.0, false, t.text_dim);
                self.buttons(c, x, cw, foot, "Unlock", Hit::Unlock, mouse);
            }
            Page::Reset => {
                self.title(c, x, y, "Reset a password", "Choose the account, then type its new password twice.");
                let shown = self.users.len().min(4);
                let first = (self.user + 1).saturating_sub(4);
                for k in 0..shown {
                    let i = first + k;
                    let r = Rect::new(x, y + 66.0 + k as f32 * 44.0, cw, 36.0);
                    self.tile(c, r, Hit::User(i), mouse);
                    if i == self.user {
                        c.stroke_rrect(r.inset(0.5), 12.0, 2.0, t.accent);
                        c.fill_circle(r.right() - 22.0, r.y + 18.0, 5.0, t.accent);
                    }
                    let name = c.ellipsize(&self.users[i], 14.0, true, cw - 60.0);
                    c.text(r.x + 16.0, r.y + 23.0, &name, 14.0, true, t.text);
                }
                let at = y + 66.0 + shown.max(1) as f32 * 44.0 + 8.0;
                self.field(c, Rect::new(x, at, cw, 50.0), PASS, true);
                self.field(c, Rect::new(x, at + 60.0, cw, 50.0), PASS2, true);
                c.text(x, at + 134.0, &format!("Keyboard layout here: {}", self.layout), 12.0, false, t.text_dim);
                self.buttons(c, x, cw, foot, "Change password", Hit::SavePassword, mouse);
            }
            Page::Erase => {
                self.title(c, x, y, "Erase this computer", "This cannot be undone.");
                for (i, line) in ["Every account and its password is removed.", "All files in the home folders are deleted, along with saved networks and devices.", "The system and its apps stay. The next start says hello and sets up a new owner."].iter().enumerate() {
                    c.fill_circle(x + 5.0, y + 80.0 + i as f32 * 28.0, 3.0, t.danger);
                    let line = c.ellipsize(line, 13.5, false, cw - 20.0);
                    c.text(x + 18.0, y + 85.0 + i as f32 * 28.0, &line, 13.5, false, t.text);
                }
                self.field(c, Rect::new(x, y + 190.0, cw, 50.0), WORD, false);
                self.buttons(c, x, cw, foot, "Erase all data", Hit::EraseNow, mouse);
            }
            // drawn above, on plain black
            Page::Working => {}
            Page::Notice => {
                glass_ui::brand::mark(c, Rect::new(w / 2.0 - 44.0, y + 60.0, 88.0, 88.0));
                for (text, size, bold, dy, col) in [(self.notice.0.clone(), 24.0, true, 200.0, t.text), (self.notice.1.clone(), 14.0, false, 236.0, t.text_dim)] {
                    let text = c.ellipsize(&text, size, bold, cw);
                    let tw = c.text_width(&text, size, bold);
                    c.text(w / 2.0 - tw / 2.0, y + dy, &text, size, bold, col);
                }
                if self.erased {
                    self.button(c, Rect::new(w / 2.0 - 90.0, foot - 80.0, 180.0, 42.0), "Restart now", Hit::Restart, true, mouse);
                } else {
                    self.button(c, Rect::new(w / 2.0 - 90.0, foot - 80.0, 180.0, 42.0), "Done", Hit::Back, true, mouse);
                }
            }
        }
        if !self.error.is_empty() {
            let e = c.ellipsize(&self.error, 13.0, true, cw);
            let at = if self.page == Page::Menu { foot - 42.0 } else { foot - 78.0 };
            let max = if self.page == Page::Menu { cw - 290.0 } else { cw };
            let e = c.ellipsize(&e, 13.0, true, max);
            c.text(x, at, &e, 13.0, true, t.danger);
        }
        if let Some((px, py)) = self.pointer {
            cursor(c, px / self.zoom, py / self.zoom);
        }
    }
    fn title(&self, c: &mut Canvas, x: f32, y: f32, head: &str, sub: &str) {
        c.text(x, y + 20.0, head, 22.0, true, self.tokens.text);
        c.text(x, y + 44.0, sub, 13.0, false, self.tokens.text_dim);
    }
    fn tile(&mut self, c: &mut Canvas, r: Rect, hit: Hit, mouse: (f32, f32)) {
        let t = &self.tokens;
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        let hov = r.contains(mouse.0, mouse.1);
        c.fill_rrect(r, 12.0, if focused { [t.accent[0], t.accent[1], t.accent[2], 66] } else if hov { t.wash(26) } else { t.wash(13) });
        c.stroke_rrect(r.inset(0.5), 12.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else { t.wash(28) });
        self.hits.push((r, hit));
    }
    fn button(&mut self, c: &mut Canvas, r: Rect, label: &str, hit: Hit, primary: bool, mouse: (f32, f32)) {
        c.cursor_area(r, "pointer");
        let t = &self.tokens;
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        let hov = r.contains(mouse.0, mouse.1);
        let accent = if hit == Hit::EraseNow { t.danger } else { t.accent };
        c.fill_rrect(r, 11.0, if primary { accent } else if hov { t.control_hover } else { t.control_fill });
        if focused {
            c.stroke_rrect(r.inset(-2.0), 13.0, 2.0, t.text);
        }
        let w = c.text_width(label, 14.0, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 5.0, label, 14.0, true, if primary { [255, 255, 255, 255] } else { t.text });
        self.hits.push((r, hit));
    }
    fn buttons(&mut self, c: &mut Canvas, x: f32, cw: f32, foot: f32, go: &str, hit: Hit, mouse: (f32, f32)) {
        self.button(c, Rect::new(x + cw - 180.0, foot - 66.0, 180.0, 38.0), go, hit, true, mouse);
        self.button(c, Rect::new(x, foot - 66.0, 120.0, 38.0), "Back", Hit::Back, false, mouse);
    }
    fn field(&mut self, c: &mut Canvas, r: Rect, i: usize, mask: bool) {
        let t = &self.tokens;
        let hit = Hit::Field(i);
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        c.text(r.x + 2.0, r.y + 13.0, LABELS[i], 12.0, false, t.text_dim);
        let b = Rect::new(r.x, r.y + 18.0, r.w, 32.0);
        c.fill_rrect(b, 9.0, t.wash(20));
        c.stroke_rrect(b.inset(0.5), 9.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else { t.wash(34) });
        let area = Rect::new(b.x + 12.0, b.y, b.w - 24.0, b.h);
        let style = Style::new(t, 14.0, "").secret(mask);
        self.carets[i].draw(c, area, &self.fields[i], &style, focused);
    }
}

/// The mark with a small loading bar under it. A negative `progress` is a sweep (nobody knows how long it takes).
pub fn loading(c: &mut Canvas, w: f32, h: f32, progress: f32, what: &str) {
    glass_ui::brand::silhouette(c, Rect::new(w / 2.0 - 46.0, h / 2.0 - 94.0, 92.0, 92.0), [255, 255, 255, 255]);
    let bar = Rect::new(w / 2.0 - 90.0, h / 2.0 + 48.0, 180.0, 5.0);
    c.fill_rrect(bar, 2.5, [255, 255, 255, 46]);
    let fill = if progress >= 0.0 { Rect::new(bar.x, bar.y, (bar.w * progress).max(5.0), bar.h) } else { Rect::new(bar.x + (bar.w - 56.0) * (0.5 - 0.5 * (-progress * std::f32::consts::TAU).cos()), bar.y, 56.0, bar.h) };
    c.fill_rrect(fill, 2.5, [255, 255, 255, 235]);
    if !what.is_empty() {
        let tw = c.text_width(what, 13.5, false);
        c.text(w / 2.0 - tw / 2.0, bar.y + 34.0, what, 13.5, false, [255, 255, 255, 190]);
    }
}

fn icon(c: &mut Canvas, r: Rect, hit: Hit) {
    let col: [u8; 4] = match hit {
        Hit::Start => [80, 190, 130, 255],
        Hit::Disks => [86, 140, 240, 255],
        Hit::Reset => [232, 170, 70, 255],
        Hit::Erase => [232, 96, 96, 255],
        _ => [120, 126, 150, 255],
    };
    c.fill_rrect(r, 10.0, col);
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let white = [255, 255, 255, 255];
    match hit {
        Hit::Start => c.polyline(&[(cx - 5.0, cy - 8.0), (cx + 7.0, cy), (cx - 5.0, cy + 8.0), (cx - 5.0, cy - 8.0)], 2.6, white),
        Hit::Disks => {
            c.stroke_rrect(Rect::new(cx - 11.0, cy - 8.0, 22.0, 16.0), 4.0, 2.2, white);
            c.fill_circle(cx + 5.0, cy + 2.0, 2.0, white);
        }
        Hit::Reset => {
            c.stroke_rrect(Rect::new(cx - 11.0, cy - 5.0, 10.0, 10.0), 5.0, 2.4, white);
            c.polyline(&[(cx - 1.0, cy), (cx + 11.0, cy), (cx + 11.0, cy + 6.0)], 2.4, white);
        }
        Hit::Erase => {
            c.polyline(&[(cx - 7.0, cy - 7.0), (cx + 7.0, cy + 7.0)], 2.8, white);
            c.polyline(&[(cx + 7.0, cy - 7.0), (cx - 7.0, cy + 7.0)], 2.8, white);
        }
        _ => {
            c.polyline(&[(cx - 10.0, cy - 6.0), (cx - 3.0, cy), (cx - 10.0, cy + 6.0)], 2.4, white);
            c.polyline(&[(cx + 1.0, cy + 7.0), (cx + 10.0, cy + 7.0)], 2.4, white);
        }
    }
}

fn cursor(c: &mut Canvas, x: f32, y: f32) {
    let shape = [(x, y), (x, y + 17.0), (x + 4.5, y + 13.0), (x + 8.0, y + 20.0), (x + 11.0, y + 18.6), (x + 7.6, y + 12.0), (x + 13.0, y + 12.0), (x, y)];
    c.polyline(&shape, 3.4, [0, 0, 0, 220]);
    c.polyline(&shape, 1.6, [255, 255, 255, 255]);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn disks() -> Vec<glass_installer::disks::Device> {
        glass_installer::disks::parse(r#"{"blockdevices":[{"path":"/dev/sda","size":64000000000,"model":"Disk","type":"disk","pttype":"gpt","children":[{"path":"/dev/sda1","size":600000000,"type":"part","fstype":"vfat","partn":1,"start":2048},{"path":"/dev/sda2","size":40000000000,"type":"part","fstype":"ext4","partn":2,"start":2000000}]}]}"#)
    }
    fn app() -> App {
        let mut a = App::new(disks);
        a.since = Instant::now() - LOADING * 2;
        a.tick();
        a
    }
    fn shot(a: &mut App, c: &mut Canvas, name: &str) {
        a.render(c);
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            c.save_png(&std::path::Path::new(&dir).join(format!("recovery-{name}.png"))).unwrap();
        }
    }
    fn press(a: &mut App, c: &mut Canvas, h: Hit) {
        a.render(c);
        let r = a.hits.iter().find(|(_, x)| *x == h).unwrap_or_else(|| panic!("{h:?} not on {:?}", a.page)).0;
        a.click((r.x + r.w / 2.0) * a.zoom, (r.y + r.h / 2.0) * a.zoom);
        a.render(c);
    }
    fn typed(a: &mut App, text: &str) {
        for ch in text.chars() {
            a.key(Key::Other, &ch.to_string());
        }
    }

    #[test]
    fn a_click_moves_the_cursor_in_a_box() {
        let mut c = Canvas::new(1280, 800);
        let mut a = App::new(disks);
        a.since = Instant::now() - LOADING * 2;
        a.tick();
        a.goto(Page::Unlock);
        press(&mut a, &mut c, Hit::Field(PASSPHRASE));
        typed(&mut a, "abcdef");
        a.render(&mut c);
        let r = a.hits.iter().find(|(_, h)| *h == Hit::Field(PASSPHRASE)).unwrap().0;
        let x = r.x + 12.0 + 3.0 * c.text_width("•", 14.0, false);
        a.click(x * a.zoom, (r.y + 34.0) * a.zoom);
        typed(&mut a, "-");
        assert_eq!(a.fields[PASSPHRASE], "abc-def");
        a.key(Key::Home, "");
        a.key(Key::Delete, "");
        a.key(Key::End, "");
        a.key(Key::Left, "");
        a.key(Key::Backspace, "");
        assert_eq!(a.fields[PASSPHRASE], "bc-df");
    }

    #[test]
    fn a_held_escape_does_nothing_and_start_continues() {
        let mut c = Canvas::new(1280, 800);
        let mut a = App::new(disks);
        a.key(Key::Escape, "");
        shot(&mut a, &mut c, "0-loading");
        assert_eq!((a.page, a.outcome), (Page::Loading, None));
        a.since = Instant::now() - LOADING * 2;
        assert!(a.tick());
        shot(&mut a, &mut c, "1-menu");
        a.key(Key::Escape, "");
        assert_eq!((a.page, a.outcome), (Page::Menu, None));
        // Enter on the first tile starts the computer
        a.key(Key::Enter, "");
        assert_eq!(a.outcome, Some(Outcome::Continue));
    }

    #[test]
    fn an_encrypted_computer_is_unlocked_before_a_password_is_reset() {
        let mut c = Canvas::new(1280, 800);
        let mut a = app();
        press(&mut a, &mut c, Hit::Reset);
        assert_eq!(a.page, Page::Working);
        shot(&mut a, &mut c, "2-working");
        assert!(a.take_job() == Some(Job::Find) && a.take_job().is_none());
        a.finished(Ok(Answer::Found { locked: true }));
        a.render(&mut c);
        typed(&mut a, "wrong");
        shot(&mut a, &mut c, "3-unlock");
        a.key(Key::Enter, "");
        assert!(a.take_job() == Some(Job::Unlock("wrong".into())));
        a.finished(Err("That passphrase does not open the disk".into()));
        assert!(a.page == Page::Unlock && !a.error.is_empty());
        a.render(&mut c);
        a.key(Key::Enter, "");
        a.take_job();
        a.finished(Ok(Answer::Unlocked));
        assert!(a.take_job() == Some(Job::Users));
        a.finished(Ok(Answer::Users(vec!["ada".into(), "grace".into()])));
        press(&mut a, &mut c, Hit::User(1));
        press(&mut a, &mut c, Hit::Field(PASS));
        typed(&mut a, "newpass1");
        a.key(Key::Enter, "");
        a.render(&mut c);
        typed(&mut a, "newpass2");
        press(&mut a, &mut c, Hit::SavePassword);
        assert!(a.page == Page::Reset && !a.error.is_empty(), "the two must match");
        press(&mut a, &mut c, Hit::Field(PASS2));
        a.key(Key::Backspace, "");
        typed(&mut a, "1");
        shot(&mut a, &mut c, "4-reset");
        press(&mut a, &mut c, Hit::SavePassword);
        assert!(a.take_job() == Some(Job::SetPassword { user: "grace".into(), password: "newpass1".into() }));
        a.finished(Ok(Answer::PasswordSet));
        shot(&mut a, &mut c, "5-changed");
        assert!(a.fields.iter().all(String::is_empty), "secrets are dropped");
        press(&mut a, &mut c, Hit::Back);
        assert_eq!(a.page, Page::Menu);
    }

    #[test]
    fn erasing_needs_the_word_and_ends_with_a_restart() {
        let mut c = Canvas::new(940, 660);
        let mut a = app();
        press(&mut a, &mut c, Hit::Erase);
        a.take_job();
        a.finished(Ok(Answer::Found { locked: false }));
        a.render(&mut c);
        typed(&mut a, "erase");
        a.key(Key::Enter, "");
        a.render(&mut c);
        assert!(a.take_job().is_none(), "Enter in the field alone never erases");
        press(&mut a, &mut c, Hit::EraseNow);
        assert!(a.take_job().is_none() && !a.error.is_empty());
        press(&mut a, &mut c, Hit::Field(WORD));
        for _ in 0..5 {
            a.key(Key::Backspace, "");
        }
        typed(&mut a, "ERASE");
        shot(&mut a, &mut c, "6-erase");
        press(&mut a, &mut c, Hit::EraseNow);
        assert!(a.take_job() == Some(Job::Erase));
        a.finished(Ok(Answer::Erased));
        shot(&mut a, &mut c, "7-erased");
        a.key(Key::Escape, "");
        assert_eq!(a.page, Page::Notice, "nothing to go back to");
        press(&mut a, &mut c, Hit::Restart);
        assert_eq!(a.outcome, Some(Outcome::Restart));
    }

    #[test]
    fn disk_utility_terminal_and_every_screen_size() {
        let mut a = app();
        let mut c = Canvas::new(1280, 800);
        press(&mut a, &mut c, Hit::Disks);
        shot(&mut a, &mut c, "8-disks");
        assert!(a.editor.is_some() && a.hits.len() > 4);
        press(&mut a, &mut c, Hit::Back);
        // a terminal opens even if no system is found
        press(&mut a, &mut c, Hit::Terminal);
        a.take_job();
        a.finished(Err("No Nacre system was found".into()));
        assert_eq!(a.outcome, Some(Outcome::Terminal));
        for (w, h) in [(640u32, 480u32), (800, 600), (1366, 768), (3840, 2160), (1080, 1920)] {
            let mut c = Canvas::new(w, h);
            for p in [Page::Menu, Page::Disks, Page::Unlock, Page::Reset, Page::Erase, Page::Notice] {
                a.users = vec!["ada".into(); 6];
                a.editor = Some(Editor::new(disks));
                a.page = p;
                a.render(&mut c);
                let (lw, lh) = c.logical_size();
                for (r, hit) in &a.hits {
                    assert!(r.x >= -0.5 && r.y >= -0.5 && r.right() <= lw + 0.5 && r.bottom() <= lh + 0.5, "{w}x{h} {p:?} {hit:?}: {r:?}");
                }
            }
        }
    }
}
