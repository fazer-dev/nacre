//! Feedback: a list of things to fix, written in the app (or from the command line) and kept in a file, so it can be
//! worked through later without typing it again.
pub mod store;
use chrono::{Local, TimeZone};
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::field::{wrap, Field};
use glass_ui::{Canvas, Face, Rect, Settings, Tokens};
use std::time::{Duration, Instant, SystemTime};
use store::{Book, Item, Status};

/// The words that ask the assistant to work through the list.
pub const COMMAND: &str = "Feedback MOTHERFUCKER";

/// The list as text (for the command line).
pub fn listing(items: &[Item], all: bool) -> String {
    let mut out = String::new();
    for i in items.iter().filter(|i| all || i.status == Status::Open) {
        let when = Local.timestamp_opt(i.created, 0).single().map_or(String::new(), |t| t.format("%Y-%m-%d %H:%M").to_string());
        out.push_str(&format!("#{} [{}] {when}\n", i.id, if i.status == Status::Open { "open" } else { "done" }));
        for line in i.text.lines() {
            out.push_str(&format!("    {line}\n"));
        }
        if !i.reply.is_empty() {
            out.push_str(&format!("    note: {}\n", i.reply));
        }
    }
    if out.is_empty() {
        out.push_str(if all { "There is no feedback.\n" } else { "There is no open feedback.\n" });
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Filter {
    Open,
    Done,
    All,
}

pub struct App {
    book: Book,
    pub items: Vec<Item>,
    pub filter: Filter,
    /// The new item being written, or the changed text of the one being edited.
    pub input: Field,
    pub editing: Option<u64>,
    confirm: Option<u64>,
    pub problem: Option<String>,
    scroll: f32,
    seen: Option<SystemTime>,
    checked: Instant,
    tokens: Tokens,
    w: f32,
    h: f32,
    mouse: (f32, f32),
    dragging: bool,
    hits: Vec<(String, Rect)>,
    requests: Vec<Request>,
}

impl App {
    pub fn new(book: Book) -> App {
        let mut a = App { book, items: vec![], filter: Filter::Open, input: Field::new("", true), editing: None, confirm: None, problem: None, scroll: 0.0, seen: None, checked: Instant::now(), tokens: Tokens::from_settings(&Settings::default()), w: 760.0, h: 640.0, mouse: (-1.0, -1.0), dragging: false, hits: vec![], requests: vec![] };
        a.reload();
        a
    }
    fn stamp(&self) -> Option<SystemTime> {
        std::fs::metadata(&self.book.file).and_then(|m| m.modified()).ok()
    }
    fn reload(&mut self) {
        self.seen = self.stamp();
        match self.book.read() {
            Ok(items) => self.items = items,
            Err(e) => {
                self.problem = Some(e);
                self.items = self.book.read().unwrap_or_default();
            }
        }
    }
    fn took(&mut self, r: Result<Vec<Item>, String>) -> bool {
        match r {
            Ok(items) => {
                self.items = items;
                self.seen = self.stamp();
                self.problem = None;
                true
            }
            Err(e) => {
                self.problem = Some(e);
                false
            }
        }
    }
    /// Add what is written, or save the item being edited.
    pub fn submit(&mut self) {
        let text = self.input.text().trim().to_string();
        if text.is_empty() {
            return;
        }
        let r = match self.editing {
            Some(id) => self.book.change(|items| {
                if let Some(i) = items.iter_mut().find(|i| i.id == id) {
                    i.text = text.clone();
                }
            }),
            None => self.book.add(&text),
        };
        if self.took(r) {
            self.editing = None;
            self.input.set("");
            if self.filter == Filter::Done {
                self.filter = Filter::Open;
            }
            self.scroll = 0.0;
        }
    }
    fn press_on(&mut self, name: &str) {
        let id = |p: &str| name.strip_prefix(p).and_then(|v| v.parse::<u64>().ok());
        match name {
            "add" => return self.submit(),
            "claude" => self.requests.push(Request::Spawn(vec![glass_ui::beside_program("glass-claude"), "--improve".into(), "feedback".into()])),
            "cancel" => {
                self.editing = None;
                self.input.set("");
            }
            "filter:open" => (self.filter, self.scroll) = (Filter::Open, 0.0),
            "filter:done" => (self.filter, self.scroll) = (Filter::Done, 0.0),
            "filter:all" => (self.filter, self.scroll) = (Filter::All, 0.0),
            _ => {}
        }
        if let Some(id) = id("done:") {
            let to = if self.items.iter().any(|i| i.id == id && i.status == Status::Open) { Status::Done } else { Status::Open };
            let r = self.book.set_status(id, to, None).and_then(|_| self.book.read());
            self.took(r);
        } else if let Some(id) = id("edit:") {
            if let Some(i) = self.items.iter().find(|i| i.id == id) {
                self.input.set(&i.text);
                self.editing = Some(id);
            }
        } else if let Some(id) = id("delete:") {
            self.confirm = Some(id);
            return;
        } else if let Some(id) = id("really:") {
            let r = self.book.change(|items| items.retain(|i| i.id != id));
            self.took(r);
            if self.editing == Some(id) {
                self.editing = None;
                self.input.set("");
            }
        }
        self.confirm = None;
    }
    /// Where a control was drawn (tests).
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().find(|h| h.0 == name).map(|h| h.1)
    }
    fn button(&mut self, c: &mut Canvas, name: &str, r: Rect, label: &str, style: u8) {
        c.cursor_area(r, "pointer");
        let t = self.tokens.clone();
        let hover = r.contains(self.mouse.0, self.mouse.1);
        let (fill, ink) = match style {
            1 => (t.accent, t.accent_text),
            2 => ([t.accent[0], t.accent[1], t.accent[2], 90], t.text),
            3 => (t.danger, [30, 6, 6, 255]),
            _ => (t.wash(if hover { 40 } else { 22 }), t.text),
        };
        c.fill_rrect(r, 8.0, fill);
        if hover && style != 0 {
            c.stroke_rrect(r.inset(0.5), 8.0, 1.5, t.text);
        }
        let w = c.text_width(label, 12.5, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, label, 12.5, true, ink);
        self.hits.push((name.to_string(), r));
    }
    fn draw(&mut self, c: &mut Canvas) {
        let (w, h) = c.logical_size();
        (self.w, self.h) = (w, h);
        let t = self.tokens.clone();
        c.clear();
        if t.opaque || t.high_contrast {
            c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, t.opaque_surface);
        }
        self.hits.clear();
        let pad = 18.0;
        let width = (w - 2.0 * pad).max(10.0);
        c.text(pad, 30.0, "Feedback", 20.0, true, t.text);
        // the open items can be handed straight to Claude Code, in Claude Studio
        if self.items.iter().any(|i| i.status == Status::Open) {
            self.button(c, "claude", Rect::new(pad + width - 130.0, 12.0, 130.0, 30.0), "Fix with Claude", 1);
        }
        let hint = format!("Press Fix with Claude, or say \"{COMMAND}\" to Claude, to have the open items fixed.");
        let hint = c.ellipsize(&hint, 12.5, false, width);
        c.text(pad, 52.0, &hint, 12.5, false, t.text_dim);
        let box_h = (h * 0.22).clamp(64.0, 150.0);
        let input = Rect::new(pad, 64.0, width, box_h);
        let placeholder = "What needs fixing? What did you do, and what happened instead?";
        self.input.draw(c, &t, input, placeholder, true);
        self.hits.push(("input".into(), input));
        let y = input.bottom() + 10.0;
        let label = if self.editing.is_some() { "Save changes" } else { "Add" };
        self.button(c, "add", Rect::new(pad + width - 130.0, y, 130.0, 30.0), label, 1);
        if self.editing.is_some() {
            self.button(c, "cancel", Rect::new(pad + width - 214.0, y, 76.0, 30.0), "Cancel", 0);
        }
        let open = self.items.iter().filter(|i| i.status == Status::Open).count();
        let tabs = [("filter:open", format!("Open ({open})"), Filter::Open), ("filter:done", format!("Done ({})", self.items.len() - open), Filter::Done), ("filter:all", "All".to_string(), Filter::All)];
        let mut x = pad;
        for (name, label, f) in tabs {
            let tw = c.text_width(&label, 12.5, true) + 24.0;
            self.button(c, name, Rect::new(x, y, tw, 30.0), &label, if self.filter == f { 2 } else { 0 });
            x += tw + 6.0;
        }
        let mut top = y + 42.0;
        if let Some(p) = self.problem.clone() {
            let p = c.ellipsize(&p, 12.5, false, width);
            c.text(pad, top + 4.0, &p, 12.5, false, t.danger);
            top += 22.0;
        }
        let list = Rect::new(pad, top, width, (h - top - 10.0).max(0.0));
        let mut shown: Vec<Item> = self.items.iter().filter(|i| match self.filter {
            Filter::Open => i.status == Status::Open,
            Filter::Done => i.status == Status::Done,
            Filter::All => true,
        }).cloned().collect();
        // newest first
        shown.reverse();
        if shown.is_empty() {
            let s = if self.filter == Filter::Open { "Nothing open. Anything you add appears here." } else { "Nothing here yet." };
            c.text(pad + 4.0, list.y + 20.0, s, 13.0, false, t.text_dim);
        }
        c.push_clip(list);
        let mut y = list.y - self.scroll;
        for i in &shown {
            let lines = |c: &mut Canvas, text: &str, face: Face, size: f32| -> Vec<String> {
                wrap(text, width - 28.0, |ch| c.text_width_face(ch.encode_utf8(&mut [0; 4]), size, face)).into_iter().map(|(a, b)| text[a..b].to_string()).collect()
            };
            let text = lines(c, &i.text, Face::Regular, 13.5);
            let reply = if i.reply.is_empty() { vec![] } else { lines(c, &i.reply, Face::Italic, 12.5) };
            let card_h = 46.0 + text.len() as f32 * 19.0 + reply.len() as f32 * 18.0 + if reply.is_empty() { 0.0 } else { 6.0 };
            let r = Rect::new(pad, y, width, card_h);
            if r.bottom() >= list.y && r.y <= list.bottom() {
                c.fill_rrect(r, 10.0, t.wash(16));
                let done = i.status == Status::Done;
                let when = Local.timestamp_opt(i.created, 0).single().map_or(String::new(), |t| t.format("%-d %b, %H:%M").to_string());
                c.fill_circle(r.x + 17.0, r.y + 19.0, 5.0, if done { [70, 190, 120, 255] } else { [235, 160, 60, 255] });
                c.text(r.x + 30.0, r.y + 23.5, &format!("#{}  ·  {when}{}", i.id, if done { "  ·  done" } else { "" }), 12.0, false, t.text_dim);
                // controls appear on the card; those cut off by the list cannot be pressed
                let before = self.hits.len();
                let mut bx = r.right() - 8.0;
                let mut place = |w: f32| {
                    bx -= w;
                    let b = Rect::new(bx, r.y + 7.0, w, 24.0);
                    bx -= 6.0;
                    b
                };
                if self.confirm == Some(i.id) {
                    let (a, b) = (place(64.0), place(64.0));
                    self.button(c, &format!("really:{}", i.id), a, "Delete", 3);
                    self.button(c, "keep", b, "Keep", 0);
                } else {
                    let (a, b, d) = (place(58.0), place(50.0), place(70.0));
                    self.button(c, &format!("delete:{}", i.id), a, "Delete", 0);
                    self.button(c, &format!("edit:{}", i.id), b, "Edit", 0);
                    self.button(c, &format!("done:{}", i.id), d, if done { "Reopen" } else { "Done" }, 0);
                }
                let mut k = before;
                while k < self.hits.len() {
                    if self.hits[k].1.y < list.y || self.hits[k].1.bottom() > list.bottom() {
                        self.hits.remove(k);
                    } else {
                        k += 1;
                    }
                }
                let mut ty = r.y + 46.0;
                for line in &text {
                    c.text(r.x + 14.0, ty, line, 13.5, false, t.text);
                    ty += 19.0;
                }
                if !reply.is_empty() {
                    ty += 6.0;
                    for line in &reply {
                        c.text_face(r.x + 14.0, ty, line, 12.5, Face::Italic, t.text_dim);
                        ty += 18.0;
                    }
                }
            }
            y += card_h + 8.0;
        }
        c.pop_clip();
        let content = y + self.scroll - list.y;
        self.scroll = self.scroll.min((content - list.h).max(0.0));
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-feedback"
    }
    fn title(&self) -> String {
        "Feedback".into()
    }
    fn initial_size(&self) -> (f32, f32) {
        (720.0, 640.0)
    }
    fn theme(&mut self, s: &Settings) {
        self.tokens = Tokens::from_settings(s);
    }
    fn render(&mut self, c: &mut Canvas) {
        self.draw(c);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if self.dragging {
            self.input.point(x, y, true);
        }
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        if button != Button::Left {
            return;
        }
        self.mouse = (x, y);
        let Some(name) = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone()) else {
            self.confirm = None;
            return;
        };
        if name == "input" {
            self.input.point(x, y, mods.shift);
            self.dragging = true;
        } else {
            self.press_on(&name);
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {
        self.dragging = false;
    }
    fn wheel(&mut self, lines: f32, _sideways: f32, _mods: Mods) {
        if self.control("input").is_some_and(|r| r.contains(self.mouse.0, self.mouse.1)) {
            self.input.scroll_by(lines);
        } else {
            self.scroll = (self.scroll + lines * 40.0).max(0.0);
        }
    }
    fn key(&mut self, key: Key, mods: Mods) {
        match key {
            Key::Enter if mods.ctrl => self.submit(),
            Key::Char('w' | 'q') if mods.ctrl => self.requests.push(Request::Quit),
            Key::Escape if self.editing.is_some() => self.press_on("cancel"),
            _ => match self.input.key(key, mods) {
                Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                Outcome::Paste => self.requests.push(Request::Paste),
                _ => {}
            },
        }
    }
    fn paste(&mut self, text: Option<String>) {
        if let Some(t) = text {
            self.input.paste(&t);
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        // notes written by whoever is fixing things appear by themselves
        let mut changed = false;
        if self.checked.elapsed() >= Duration::from_millis(900) {
            self.checked = Instant::now();
            if self.stamp() != self.seen {
                self.reload();
                changed = true;
            }
        }
        (changed, Duration::from_millis(1000))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
