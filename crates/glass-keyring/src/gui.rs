//! The Passwords and Keys window, and the small window that asks for the password of a locked keyring.
use crate::client::{Client, Entry, Status};
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::field::Field;
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Manage,
    Ask,
}

/// Which box has the keyboard.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Focus {
    Search,
    Unlock,
    Pass(usize),
    Add(usize),
}

pub struct App {
    mode: Mode,
    client: Option<Client>,
    error: String,
    pub status: Status,
    pub items: Vec<Entry>,
    query: Field,
    unlock: Field,
    pass: [Field; 3],
    add: [Field; 3],
    form: bool,
    adding: bool,
    focus: Focus,
    pub selected: Option<u64>,
    shown: Option<(u64, String, Instant)>,
    confirm: Option<u64>,
    message: String,
    scroll: f32,
    last_poll: Instant,
    hits: Vec<(String, Rect)>,
    mouse: (f32, f32),
    tokens: Tokens,
    requests: Vec<Request>,
}

fn secret_field() -> Field {
    let mut f = Field::new("", false);
    f.secret = true;
    f
}
fn plain_field() -> Field {
    Field::new("", false)
}

/// Text that is cut short with an ellipsis where it would run past `width`.
fn fit(c: &mut Canvas, x: f32, y: f32, text: &str, size: f32, medium: bool, width: f32, color: [u8; 4]) {
    let line = c.ellipsize(text, size, medium, width);
    c.text(x, y, &line, size, medium, color);
}

/// The part of `r` inside `area`, if any.
fn within(r: Rect, area: Rect) -> Option<Rect> {
    let (x0, y0, x1, y1) = (r.x.max(area.x), r.y.max(area.y), r.right().min(area.right()), r.bottom().min(area.bottom()));
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// "3 days ago".
pub fn ago(then: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let s = now.saturating_sub(then);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

impl App {
    pub fn new(mode: Mode) -> App {
        let (client, error) = match Client::connect() {
            Ok(c) => (Some(c), String::new()),
            Err(e) => (None, e),
        };
        let mut app = App {
            mode,
            client,
            error,
            status: Status::default(),
            items: vec![],
            query: plain_field(),
            unlock: secret_field(),
            pass: [secret_field(), secret_field(), secret_field()],
            add: [plain_field(), plain_field(), secret_field()],
            form: false,
            adding: false,
            focus: if mode == Mode::Ask { Focus::Unlock } else { Focus::Search },
            selected: None,
            shown: None,
            confirm: None,
            message: String::new(),
            scroll: 0.0,
            last_poll: Instant::now() - Duration::from_secs(10),
            hits: vec![],
            mouse: (-1.0, -1.0),
            tokens: Tokens::from_settings(&Settings::default()),
            requests: vec![],
        };
        app.refresh();
        app
    }
    pub fn refresh(&mut self) {
        self.last_poll = Instant::now();
        let Some(c) = self.client.as_ref() else { return };
        match (c.status(), c.list()) {
            (Ok(s), Ok(items)) => {
                (self.status, self.items) = (s, items);
                self.error.clear();
            }
            (Ok(s), Err(_)) => (self.status, self.items) = (s, vec![]),
            (Err(e), _) => self.error = e,
        }
        if self.selected.is_some_and(|id| !self.items.iter().any(|i| i.id == id)) {
            self.selected = None;
        }
    }
    fn visible(&self) -> Vec<&Entry> {
        let q = self.query.text().trim().to_lowercase();
        self.items.iter().filter(|e| q.is_empty() || e.label.to_lowercase().contains(&q) || e.attributes.iter().any(|(k, v)| k.to_lowercase().contains(&q) || v.to_lowercase().contains(&q))).collect()
    }
    fn unlock_now(&mut self) {
        let pw = self.unlock.text().to_string();
        let Some(c) = self.client.as_ref() else { return };
        match c.unlock(&pw) {
            Ok(true) => {
                self.unlock.set("");
                self.message.clear();
                self.refresh();
                if self.mode == Mode::Ask {
                    self.requests.push(Request::Quit);
                }
            }
            Ok(false) => {
                self.unlock.set("");
                self.message = "That is not the keyring's password".into();
            }
            Err(e) => self.message = e,
        }
    }
    fn save_password(&mut self) {
        let (old, new, again) = (self.pass[0].text().to_string(), self.pass[1].text().to_string(), self.pass[2].text().to_string());
        if new != again {
            self.message = "The two new passwords are not the same".into();
            return;
        }
        let Some(c) = self.client.as_ref() else { return };
        match c.set_password(&old, &new) {
            Ok(()) => {
                self.form = false;
                self.message = if new.is_empty() { "The keyring opens by itself again".into() } else { "The keyring has a password now".into() };
                self.pass.iter_mut().for_each(|f| f.set(""));
                self.refresh();
            }
            Err(e) => self.message = e,
        }
    }
    fn add_now(&mut self) {
        let (label, name, secret) = (self.add[0].text().trim().to_string(), self.add[1].text().trim().to_string(), self.add[2].text().to_string());
        if label.is_empty() || secret.is_empty() {
            self.message = "Give it a name and a password".into();
            return;
        }
        let Some(c) = self.client.as_ref() else { return };
        match c.add(&label, &name, &secret) {
            Ok(id) => {
                (self.adding, self.selected, self.message) = (false, Some(id), String::new());
                self.add.iter_mut().for_each(|f| f.set(""));
                self.refresh();
            }
            Err(e) => self.message = e,
        }
    }
    pub fn press_on(&mut self, hit: &str) {
        let (kind, rest) = hit.split_once(':').unwrap_or((hit, ""));
        match kind {
            "unlock" => self.unlock_now(),
            "cancel" => self.requests.push(Request::Quit),
            "lock" => {
                if self.client.as_ref().is_some_and(|c| c.lock().unwrap_or(false)) {
                    (self.selected, self.shown) = (None, None);
                    self.refresh();
                }
            }
            "password" => (self.form, self.adding, self.message, self.focus) = (true, false, String::new(), Focus::Pass(if self.status.has_password { 0 } else { 1 })),
            "form-save" => self.save_password(),
            "form-cancel" => (self.form, self.message) = (false, String::new()),
            "add" => (self.adding, self.form, self.message, self.focus) = (true, false, String::new(), Focus::Add(0)),
            "add-save" => self.add_now(),
            "add-cancel" => (self.adding, self.message) = (false, String::new()),
            "row" => {
                self.selected = rest.parse().ok();
                (self.shown, self.confirm) = (None, None);
            }
            "show" => {
                let id = self.selected.unwrap_or(0);
                if self.shown.as_ref().is_some_and(|s| s.0 == id) {
                    self.shown = None;
                } else if let Some(Ok(s)) = self.client.as_ref().map(|c| c.reveal(id)) {
                    self.shown = Some((id, s, Instant::now()));
                }
            }
            "copy" => {
                if let Some(Ok(s)) = self.selected.and_then(|id| self.client.as_ref().map(|c| c.reveal(id))) {
                    self.requests.push(Request::Copy(s));
                    self.message = "Copied. It stays on the clipboard until you copy something else".into();
                }
            }
            "forget" => {
                let id = self.selected.unwrap_or(0);
                if self.confirm == Some(id) {
                    if self.client.as_ref().is_some_and(|c| c.forget(id).is_ok()) {
                        (self.selected, self.confirm, self.shown) = (None, None, None);
                        self.refresh();
                    }
                } else {
                    self.confirm = Some(id);
                }
            }
            "focus" => {
                self.focus = match rest {
                    "search" => Focus::Search,
                    "unlock" => Focus::Unlock,
                    r if r.starts_with("pass") => Focus::Pass(r[4..].parse().unwrap_or(0)),
                    r if r.starts_with("add") => Focus::Add(r[3..].parse().unwrap_or(0)),
                    _ => self.focus,
                }
            }
            _ => {}
        }
    }
    fn field_mut(&mut self) -> &mut Field {
        match self.focus {
            Focus::Search => &mut self.query,
            Focus::Unlock => &mut self.unlock,
            Focus::Pass(i) => &mut self.pass[i.min(2)],
            Focus::Add(i) => &mut self.add[i.min(2)],
        }
    }
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| h.1)
    }
    pub fn type_into_focus(&mut self, text: &str) {
        self.field_mut().paste(text);
    }

    // ---- drawing
    fn button(&mut self, c: &mut Canvas, hit: &str, r: Rect, label: &str, primary: bool) {
        let t = self.tokens.clone();
        c.cursor_area(r, "pointer");
        c.fill_rrect(r, 10.0, if primary { t.accent } else if r.contains(self.mouse.0, self.mouse.1) { t.control_hover } else { t.control_fill });
        let label = c.ellipsize(label, 13.0, true, r.w - 12.0);
        let w = c.text_width(&label, 13.0, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 13.0, true, if primary { t.accent_text } else { t.text });
        self.hits.push((hit.into(), r));
    }
    fn input(&mut self, c: &mut Canvas, hit: &str, r: Rect, placeholder: &str, focus: Focus) {
        let t = self.tokens.clone();
        let focused = self.focus == focus;
        c.cursor_area(r, "text");
        let field = match focus {
            Focus::Search => &mut self.query,
            Focus::Unlock => &mut self.unlock,
            Focus::Pass(i) => &mut self.pass[i],
            Focus::Add(i) => &mut self.add[i],
        };
        field.draw(c, &t, r, placeholder, focused);
        self.hits.push((format!("focus:{hit}"), r));
    }
    fn draw_ask(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let t = self.tokens.clone();
        c.text(30.0, 52.0, "Unlock the keyring", 22.0, true, t.text);
        c.text(30.0, 78.0, "A program asked for a password it keeps here.", 13.0, false, t.text_dim);
        self.input(c, "unlock", Rect::new(30.0, 104.0, w - 60.0, 38.0), "Keyring password", Focus::Unlock);
        if !self.message.is_empty() {
            c.text(30.0, 166.0, &self.message.clone(), 13.0, true, t.danger);
        }
        self.button(c, "cancel", Rect::new(30.0, h - 62.0, 110.0, 36.0), "Cancel", false);
        self.button(c, "unlock", Rect::new(w - 160.0, h - 62.0, 130.0, 36.0), "Unlock", true);
    }
    fn draw_manage(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let t = self.tokens.clone();
        let x = 30.0;
        c.text(x, 50.0, "Passwords and Keys", 24.0, true, t.text);
        let state = if self.client.is_none() {
            "The keyring is not running".to_string()
        } else if self.status.locked {
            "Locked".to_string()
        } else if self.status.has_password {
            format!("Unlocked  ·  {} saved  ·  protected by your keyring password", self.status.count)
        } else {
            format!("{} saved  ·  opens by itself when you sign in", self.status.count)
        };
        c.text(x, 74.0, &state, 13.0, false, t.text_dim);
        // buttons at the right
        let mut bx = w - 30.0;
        for (hit, label, show) in [("lock", "Lock", self.status.has_password && !self.status.locked), ("password", if self.status.has_password { "Password…" } else { "Set a password…" }, !self.status.locked && self.client.is_some()), ("add", "Add", !self.status.locked && self.client.is_some())] {
            if show {
                let bw = c.text_width(label, 13.0, true) + 34.0;
                bx -= bw;
                self.button(c, hit, Rect::new(bx, 34.0, bw, 34.0), label, false);
                bx -= 8.0;
            }
        }
        if !self.error.is_empty() && self.client.is_none() {
            let e = self.error.clone();
            let mut y = 120.0;
            for line in e.lines().take(4) {
                c.text(x, y, line, 13.0, false, t.text);
                y += 20.0;
            }
            return;
        }
        if self.status.locked {
            let card = Rect::new(x, 110.0, w - 2.0 * x, 190.0);
            c.fill_rrect(card, 14.0, t.wash(16));
            c.text(card.x + 24.0, card.y + 44.0, "The keyring is locked", 18.0, true, t.text);
            c.text(card.x + 24.0, card.y + 68.0, "Enter its password to see and use what is saved here.", 13.0, false, t.text_dim);
            self.input(c, "unlock", Rect::new(card.x + 24.0, card.y + 90.0, card.w - 190.0, 38.0), "Keyring password", Focus::Unlock);
            self.button(c, "unlock", Rect::new(card.right() - 150.0, card.y + 90.0, 126.0, 38.0), "Unlock", true);
            if !self.message.is_empty() {
                c.text(card.x + 24.0, card.y + 156.0, &self.message.clone(), 13.0, true, t.danger);
            }
            return;
        }
        self.input(c, "search", Rect::new(x, 92.0, w - 2.0 * x, 34.0), "Search", Focus::Search);
        let selected = self.selected.and_then(|id| self.items.iter().find(|e| e.id == id).cloned());
        let detail_h = if selected.is_some() { 188.0 } else { 0.0 };
        let list = Rect::new(x, 140.0, w - 2.0 * x, h - 140.0 - 24.0 - detail_h - if selected.is_some() { 10.0 } else { 0.0 });
        let rows: Vec<Entry> = self.visible().into_iter().cloned().collect();
        if rows.is_empty() {
            let msg = if self.items.is_empty() { "Nothing is saved yet. Programs that ask the keyring will appear here." } else { "Nothing matches." };
            c.text(list.x + 6.0, list.y + 34.0, msg, 14.0, false, t.text_dim);
        }
        let (row_h, shown) = (54.0, rows.len());
        self.scroll = self.scroll.clamp(0.0, (shown as f32 * row_h - list.h).max(0.0));
        c.push_clip(list);
        for (k, e) in rows.iter().enumerate() {
            let r = Rect::new(list.x, list.y + k as f32 * row_h - self.scroll, list.w, row_h - 4.0);
            if r.bottom() < list.y || r.y > list.bottom() {
                continue;
            }
            let sel = self.selected == Some(e.id);
            c.fill_rrect(r, 12.0, if sel { [t.accent[0], t.accent[1], t.accent[2], 60] } else if r.contains(self.mouse.0, self.mouse.1) { t.wash(24) } else { t.wash(14) });
            c.cursor_area(within(r, list).unwrap_or(r), "pointer");
            fit(c, r.x + 16.0, r.y + 22.0, &e.label, 14.5, true, r.w - 160.0, t.text);
            let sub: String = e.attributes.iter().filter(|(k, _)| k != "xdg:schema").take(3).map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("  ·  ");
            fit(c, r.x + 16.0, r.y + 40.0, &sub, 12.0, false, r.w - 160.0, t.text_dim);
            let when = ago(e.modified);
            let ww = c.text_width(&when, 12.0, false);
            c.text(r.right() - 16.0 - ww, r.y + 30.0, &when, 12.0, false, t.text_dim);
            if within(r, list).is_some() {
                self.hits.push((format!("row:{}", e.id), within(r, list).unwrap_or(r)));
            }
        }
        c.pop_clip();
        if let Some(e) = selected {
            let d = Rect::new(x, h - 24.0 - detail_h, w - 2.0 * x, detail_h);
            c.fill_rrect(d, 14.0, t.wash(18));
            c.stroke_rrect(d.inset(0.5), 14.0, 1.0, t.wash(24));
            fit(c, d.x + 20.0, d.y + 32.0, &e.label, 17.0, true, d.w - 40.0, t.text);
            let mut y = d.y + 54.0;
            for (k, v) in e.attributes.iter().filter(|(k, _)| k != "xdg:schema").take(3) {
                fit(c, d.x + 20.0, y, &format!("{k}: {v}"), 12.5, false, d.w - 40.0, t.text_dim);
                y += 18.0;
            }
            let secret = self.shown.as_ref().filter(|s| s.0 == e.id).map(|s| s.1.clone());
            let sr = Rect::new(d.x + 20.0, d.y + 112.0 - 16.0, d.w - 40.0, 0.0);
            let _ = sr;
            if let Some(s) = &secret {
                fit(c, d.x + 20.0, d.y + 108.0, s, 14.0, true, d.w - 40.0, t.text);
            }
            let by = d.bottom() - 52.0;
            self.button(c, "show", Rect::new(d.x + 20.0, by, 110.0, 34.0), if secret.is_some() { "Hide" } else { "Show" }, false);
            self.button(c, "copy", Rect::new(d.x + 138.0, by, 110.0, 34.0), "Copy", false);
            let sure = self.confirm == Some(e.id);
            self.button(c, "forget", Rect::new(d.right() - 150.0, by, 130.0, 34.0), if sure { "Sure?" } else { "Forget" }, sure);
        }
        if !self.message.is_empty() && !self.form && !self.adding {
            fit(c, x, h - 8.0, &self.message.clone(), 12.5, false, w - 60.0, t.text_dim);
        }
        if self.form || self.adding {
            c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, [0, 0, 0, 120]);
            let card = Rect::new((w - 460.0) / 2.0, 120.0, 460.0, if self.form { 340.0 } else { 330.0 });
            c.fill_rrect(card, 16.0, t.opaque_card);
            c.stroke_rrect(card.inset(0.5), 16.0, 1.0, t.wash(34));
            let mut y = card.y + 40.0;
            if self.form {
                c.text(card.x + 24.0, y, if self.status.has_password { "Keyring password" } else { "Set a keyring password" }, 18.0, true, t.text);
                y += 22.0;
                let note = if self.status.has_password { "Leave the new password empty to open the keyring by itself." } else { "Without one the keyring opens by itself when you sign in." };
                fit(c, card.x + 24.0, y, note, 12.0, false, card.w - 48.0, t.text_dim);
                y += 18.0;
                let mut boxes = vec![];
                if self.status.has_password {
                    boxes.push((0, "Current password", "pass0"));
                }
                boxes.push((1, "New password", "pass1"));
                boxes.push((2, "New password again", "pass2"));
                for (i, ph, hit) in boxes {
                    y += 10.0;
                    self.input(c, hit, Rect::new(card.x + 24.0, y, card.w - 48.0, 38.0), ph, Focus::Pass(i));
                    y += 38.0;
                }
                if !self.message.is_empty() {
                    fit(c, card.x + 24.0, y + 28.0, &self.message.clone(), 13.0, true, card.w - 48.0, t.danger);
                }
                self.button(c, "form-cancel", Rect::new(card.x + 24.0, card.bottom() - 58.0, 110.0, 36.0), "Cancel", false);
                self.button(c, "form-save", Rect::new(card.right() - 154.0, card.bottom() - 58.0, 130.0, 36.0), "Save", true);
            } else {
                c.text(card.x + 24.0, y, "Add a password", 18.0, true, t.text);
                y += 14.0;
                for (i, ph, hit) in [(0, "Name (what it is for)", "add0"), (1, "User or website (optional)", "add1"), (2, "Password", "add2")] {
                    y += 14.0;
                    self.input(c, hit, Rect::new(card.x + 24.0, y, card.w - 48.0, 38.0), ph, Focus::Add(i));
                    y += 38.0;
                }
                if !self.message.is_empty() {
                    fit(c, card.x + 24.0, y + 26.0, &self.message.clone(), 13.0, true, card.w - 48.0, t.danger);
                }
                self.button(c, "add-cancel", Rect::new(card.x + 24.0, card.bottom() - 58.0, 110.0, 36.0), "Cancel", false);
                self.button(c, "add-save", Rect::new(card.right() - 154.0, card.bottom() - 58.0, 130.0, 36.0), "Save", true);
            }
        }
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-keyring"
    }
    fn title(&self) -> String {
        if self.mode == Mode::Ask { "Unlock the keyring".into() } else { "Passwords and Keys".into() }
    }
    fn initial_size(&self) -> (f32, f32) {
        if self.mode == Mode::Ask { (460.0, 250.0) } else { (780.0, 640.0) }
    }
    fn theme(&mut self, settings: &Settings) {
        self.tokens = Tokens::from_settings(settings);
    }
    fn render(&mut self, c: &mut Canvas) {
        c.clear();
        self.hits.clear();
        let (w, h) = c.logical_size();
        if self.mode == Mode::Ask {
            self.draw_ask(c, w, h);
        } else {
            self.draw_manage(c, w, h);
        }
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
    }
    fn press(&mut self, button: Button, x: f32, y: f32, _mods: Mods) {
        if button != Button::Left {
            return;
        }
        if let Some(h) = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone()) {
            self.press_on(&h);
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {}
    fn wheel(&mut self, lines: f32, _sideways: f32, _mods: Mods) {
        self.scroll += lines * 40.0;
    }
    fn key(&mut self, key: Key, mods: Mods) {
        if key == Key::Escape {
            if self.form || self.adding {
                (self.form, self.adding, self.message) = (false, false, String::new());
            } else if self.mode == Mode::Ask {
                self.requests.push(Request::Quit);
            }
            return;
        }
        if key == Key::Enter {
            match self.focus {
                Focus::Unlock => return self.unlock_now(),
                Focus::Pass(_) if self.form => return self.save_password(),
                Focus::Add(_) if self.adding => return self.add_now(),
                _ => {}
            }
        }
        if key == Key::Tab {
            self.focus = match self.focus {
                Focus::Pass(i) if self.status.has_password => Focus::Pass((i + 1) % 3),
                Focus::Pass(i) => Focus::Pass(1 + (i % 2)),
                Focus::Add(i) => Focus::Add((i + 1) % 3),
                f => f,
            };
            return;
        }
        match self.field_mut().key(key, mods) {
            Outcome::Paste => self.requests.push(Request::Paste),
            Outcome::Copy(text, _) => self.requests.push(Request::Copy(text)),
            _ => {}
        }
    }
    fn paste(&mut self, text: Option<String>) {
        if let Some(t) = text {
            self.field_mut().paste(&t);
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let mut changed = false;
        // a shown password is hidden again after a while
        if self.shown.as_ref().is_some_and(|s| s.2.elapsed() > Duration::from_secs(15)) {
            self.shown = None;
            changed = true;
        }
        if self.client.is_some() && self.last_poll.elapsed() > Duration::from_millis(1500) && !self.form && !self.adding {
            let before = (self.status.clone(), self.items.len());
            self.refresh();
            changed |= before != (self.status.clone(), self.items.len());
        }
        (changed, Duration::from_millis(500))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
