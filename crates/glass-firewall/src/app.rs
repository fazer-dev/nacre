//! The window: the firewall and its rules, and the state of the other protections.
use crate::backend::Backend;
use crate::ufw::{self, Action, Cmd, Dir, Facts, NewRule, PRESETS, Proto, Rule};
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Firewall,
    Protection,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Tab(Tab),
    Switch,
    Incoming(Action),
    Outgoing(Action),
    Unlock,
    Delete(usize),
    Action(Action),
    Dir(Dir),
    Proto(Proto),
    Port,
    From,
    Add,
    Preset(usize),
    CheckNow,
}

struct Done {
    result: Result<(), String>,
    facts: Facts,
    listing: Option<String>,
}

pub struct App {
    backend: Arc<Mutex<Box<dyn Backend>>>,
    pub tab: Tab,
    pub facts: Facts,
    /// The rules, once the administrator has let us read them.
    pub rules: Option<Vec<Rule>>,
    pub action: Action,
    pub dir: Dir,
    pub proto: Proto,
    pub port: String,
    pub from: String,
    pub error: String,
    scroll: usize,
    waiting: Option<Receiver<Done>>,
    /// Where the system is read from (tests give a folder of their own).
    pub root: PathBuf,
    /// Packages with known problems: none checked, checking, or the answer.
    pub audit: Option<Result<Vec<String>, String>>,
    auditing: Option<Receiver<Result<Vec<String>, String>>>,
    pub focus: usize,
    pub hits: Vec<(Rect, Hit)>,
    order: Vec<Hit>,
    mouse: (f32, f32),
    zoom: f32,
    tokens: Tokens,
}

/// Lines of `arch-audit` as "package: what is wrong".
pub fn parse_audit(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| l.contains(" is affected by ")).map(|l| l.replacen(" is affected by ", ": ", 1)).collect()
}

impl App {
    pub fn new(backend: Box<dyn Backend>) -> App {
        let mut backend = backend;
        let facts = backend.facts();
        App { backend: Arc::new(Mutex::new(backend)), tab: Tab::Firewall, facts, rules: None, action: Action::Allow, dir: Dir::In, proto: Proto::Tcp, port: String::new(), from: String::new(), error: String::new(), scroll: 0, waiting: None, root: PathBuf::from("/"), audit: None, auditing: None, focus: 0, hits: vec![], order: vec![], mouse: (-1.0, -1.0), zoom: 1.0, tokens: Tokens::from_settings(&Settings::default()) }
    }
    pub fn busy(&self) -> bool {
        self.waiting.is_some()
    }
    /// Carry out requests in turn (a dialog may be waiting for a password), then read the state again.
    fn ask(&mut self, cmds: Vec<Cmd>) {
        if self.busy() {
            return;
        }
        if let Some(e) = cmds.iter().find_map(|c| c.validate().err()) {
            self.error = e.into();
            return;
        }
        self.error.clear();
        let (tx, rx) = channel();
        self.waiting = Some(rx);
        let backend = self.backend.clone();
        let read = self.rules.is_some() || cmds.contains(&Cmd::Status);
        std::thread::spawn(move || {
            let Ok(mut b) = backend.lock() else { return };
            let mut result = Ok(());
            for c in cmds.iter().filter(|c| **c != Cmd::Status) {
                result = b.call(c).map(|_| ());
                if result.is_err() {
                    break;
                }
            }
            let listing = if read && result.is_ok() { b.call(&Cmd::Status).map_err(|e| result = Err(e)).ok() } else { None };
            let _ = tx.send(Done { result, facts: b.facts(), listing });
        });
    }
    pub fn check_audit(&mut self) {
        if self.auditing.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.auditing = Some(rx);
        self.audit = None;
        std::thread::spawn(move || {
            let r = std::process::Command::new("timeout").args(["60", "arch-audit", "--color", "never"]).output();
            let _ = tx.send(match r {
                Ok(o) if o.status.success() => Ok(parse_audit(&String::from_utf8_lossy(&o.stdout))),
                Ok(o) if o.status.code() == Some(127) => Err("arch-audit is not installed".into()),
                Ok(_) => Err("Could not check. Is the computer online?".into()),
                Err(e) => Err(format!("Could not check: {e}")),
            });
        });
    }
    pub fn add_rule(&self) -> NewRule {
        NewRule { action: self.action, dir: self.dir, port: self.port.trim().to_string(), proto: self.proto, from: if self.from.trim().is_empty() { "any".into() } else { self.from.trim().to_string() } }
    }
    pub fn activate(&mut self, h: Hit) {
        if self.busy() && !matches!(h, Hit::Tab(_)) {
            return;
        }
        match h {
            Hit::Tab(t) => {
                (self.tab, self.focus) = (t, 0);
                self.error.clear();
            }
            Hit::Switch => self.ask(vec![if self.facts.enabled { Cmd::Disable } else { Cmd::Enable }]),
            Hit::Incoming(a) => self.ask(vec![Cmd::Default(a, Dir::In)]),
            Hit::Outgoing(a) => self.ask(vec![Cmd::Default(a, Dir::Out)]),
            Hit::Unlock => self.ask(vec![Cmd::Status]),
            Hit::Delete(i) => {
                if let Some(r) = self.rules.as_ref().and_then(|r| r.get(i)) {
                    self.ask(vec![Cmd::Delete { number: r.number, line: r.line.clone() }]);
                }
            }
            Hit::Action(a) => self.action = a,
            Hit::Dir(d) => self.dir = d,
            Hit::Proto(p) => self.proto = p,
            Hit::Port | Hit::From => {}
            Hit::Add => {
                let r = self.add_rule();
                if r.port.is_empty() {
                    self.error = "Enter the port to make a rule for".into();
                } else {
                    self.ask(vec![Cmd::Add(r)]);
                }
            }
            Hit::Preset(i) => {
                let cmds = PRESETS[i].1.iter().map(|(port, proto)| Cmd::Add(NewRule { action: Action::Allow, dir: Dir::In, port: port.to_string(), proto: *proto, from: "any".into() })).collect();
                self.ask(cmds);
            }
            Hit::CheckNow => self.check_audit(),
        }
    }
    fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(d) = self.waiting.as_ref().and_then(|r| r.try_recv().ok()) {
            self.waiting = None;
            self.facts = d.facts;
            if let Some(text) = d.listing {
                self.rules = Some(ufw::parse_status(&text).1);
            }
            match d.result {
                Ok(()) => {
                    self.port.clear();
                    self.from.clear();
                }
                Err(e) => self.error = e,
            }
            changed = true;
        }
        if let Some(r) = self.auditing.as_ref().and_then(|r| r.try_recv().ok()) {
            self.auditing = None;
            self.audit = Some(r);
            changed = true;
        }
        changed
    }
    /// The other protections: name, whether it is in place, what that means.
    pub fn protections(&self) -> Vec<(&'static str, bool, String)> {
        let read = |p: &str| std::fs::read_to_string(self.root.join(p)).unwrap_or_default();
        let armor = read("sys/module/apparmor/parameters/enabled").trim() == "Y";
        let cmdline = read("proc/cmdline");
        let encrypted = cmdline.contains("cryptdevice=") || cmdline.contains("rd.luks");
        let hardened = ["etc/sysctl.d/60-nacre-hardening.conf"].iter().any(|p| self.root.join(p).exists());
        vec![
            ("Firewall", self.facts.installed && self.facts.enabled, if !self.facts.installed { "ufw is not installed".into() } else if self.facts.enabled { "Blocks connections you have not allowed".to_string() } else { "Off: turn it on in the Firewall tab".into() }),
            ("App confinement (AppArmor)", armor, if armor { "Programs with profiles are held to what they need".into() } else { "Not active in this kernel start".into() }),
            ("Kernel hardening", hardened, if hardened { "Extra kernel protections are set".into() } else { "Nacre's settings are not in place".into() }),
            ("Disk encryption", encrypted, if encrypted { "The disk is unreadable without the passphrase".into() } else { "Chosen when installing; protects a lost computer".into() }),
        ]
    }

    // ------------------------------------------------------------------------------------------------ drawing
    fn control(&mut self, c: &mut Canvas, r: Rect, hit: Hit, label: &str, on: bool) {
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        let hov = r.contains(self.mouse.0, self.mouse.1);
        c.fill_rrect(r, 9.0, if on { t.accent } else if hov { t.control_hover } else { t.control_fill });
        if focused {
            c.stroke_rrect(r.inset(-1.5), 10.0, 2.0, t.text);
        }
        let label = c.ellipsize(label, 12.5, true, r.w - 10.0);
        let w = c.text_width(&label, 12.5, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 12.5, true, if on { t.accent_text } else { t.text });
    }
    fn input(&mut self, c: &mut Canvas, r: Rect, hit: Hit, placeholder: &str) {
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        c.fill_rrect(r, 9.0, t.wash(20));
        c.stroke_rrect(r.inset(0.5), 9.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else { t.wash(36) });
        let value = if hit == Hit::Port { &self.port } else { &self.from };
        let (shown, col) = if value.is_empty() { (placeholder.to_string(), t.text_dim) } else { (value.clone(), t.text) };
        let shown = c.ellipsize(&shown, 13.0, false, r.w - 22.0);
        let w = c.text(r.x + 10.0, r.y + r.h / 2.0 + 4.5, &shown, 13.0, false, col);
        if focused {
            let at = if value.is_empty() { 0.0 } else { w };
            c.fill_rrect(Rect::new(r.x + 11.0 + at, r.y + 6.0, 2.0, r.h - 12.0), 1.0, t.accent);
        }
    }
    fn page_firewall(&mut self, c: &mut Canvas, x: f32, cw: f32) {
        let t = self.tokens.clone();
        c.text(x, 40.0, "Firewall", 22.0, true, t.text);
        if !self.facts.installed {
            c.text(x, 74.0, "The firewall (ufw) is not installed on this computer.", 14.0, false, t.text);
            c.text(x, 98.0, "Add it with the Software app (package \"ufw\").", 13.0, false, t.text_dim);
            return;
        }
        let on = self.facts.enabled;
        let sub = if on { "On: other computers can only reach what you allow." } else { "Off: nothing is being blocked." };
        c.text(x, 62.0, sub, 12.5, false, if on { t.text_dim } else { t.danger });
        // the switch
        let sw = Rect::new(x + cw - 52.0, 24.0, 52.0, 30.0);
        self.order.push(Hit::Switch);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((sw, Hit::Switch));
        c.fill_rrect(sw, 15.0, if on { [60, 196, 112, 255] } else { t.wash(60) });
        c.fill_circle(if on { sw.right() - 15.0 } else { sw.x + 15.0 }, sw.y + 15.0, 12.5, [255, 255, 255, 255]);
        if focused {
            c.stroke_rrect(sw.inset(-2.0), 17.0, 2.0, t.text);
        }
        for (k, (label, current, hit)) in [("Incoming", self.facts.incoming, Hit::Incoming as fn(Action) -> Hit), ("Outgoing", self.facts.outgoing, Hit::Outgoing as fn(Action) -> Hit)].into_iter().enumerate() {
            let y = 80.0 + k as f32 * 38.0;
            c.text(x, y + 20.0, label, 13.5, true, t.text);
            for (i, (a, name)) in [(Action::Allow, "Allow"), (Action::Deny, "Block"), (Action::Reject, "Refuse")].into_iter().enumerate() {
                self.control(c, Rect::new(x + 96.0 + i as f32 * 90.0, y, 84.0, 30.0), hit(a), name, current == Some(a));
            }
        }
        c.text(x, 176.0, "Rules", 15.0, true, t.text);
        let list = Rect::new(x, 186.0, cw, 190.0);
        c.fill_rrect(list, 12.0, t.wash(12));
        match &self.rules {
            None => {
                c.text(list.x + 16.0, list.y + 38.0, "Reading and changing rules needs the administrator password.", 13.0, false, t.text_dim);
                self.control(c, Rect::new(list.x + 16.0, list.y + 58.0, 160.0, 32.0), Hit::Unlock, "Show the rules", true);
            }
            Some(_) if !on => {
                c.text(list.x + 16.0, list.y + 38.0, "Turn the firewall on to see its rules. Rules you add now will apply then.", 13.0, false, t.text_dim);
            }
            Some(r) if r.is_empty() => {
                c.text(list.x + 16.0, list.y + 38.0, "No rules: the defaults above decide everything.", 13.0, false, t.text_dim);
            }
            Some(r) => {
                let rules = r.clone();
                let room = 6;
                self.scroll = self.scroll.min(rules.len().saturating_sub(room));
                for (row, (i, rule)) in rules.iter().enumerate().skip(self.scroll).take(room).enumerate() {
                    let y = list.y + 5.0 + row as f32 * 30.0;
                    let col = if rule.action.starts_with("ALLOW") { [70, 190, 120, 255] } else if rule.action.starts_with("LIMIT") { [230, 170, 70, 255] } else { t.danger };
                    c.fill_circle(list.x + 16.0, y + 15.0, 4.5, col);
                    for (text, dx, w, bold) in [(&rule.to, 30.0, 170.0, true), (&rule.action, 208.0, 100.0, false), (&rule.from, 314.0, cw - 314.0 - 46.0, false)] {
                        let text = c.ellipsize(text, 12.5, bold, w);
                        c.text(list.x + dx, y + 20.0, &text, 12.5, bold, t.text);
                    }
                    self.control(c, Rect::new(list.right() - 36.0, y + 3.0, 26.0, 24.0), Hit::Delete(i), "×", false);
                }
                if rules.len() > room {
                    let more = format!("{} rules · scroll for more", rules.len());
                    let w = c.text_width(&more, 11.0, false);
                    c.text(list.right() - w, 176.0, &more, 11.0, false, t.text_dim);
                }
            }
        }
        c.text(x, 406.0, "New rule", 15.0, true, t.text);
        let mut bx = x;
        for (a, name) in [(Action::Allow, "Allow"), (Action::Deny, "Block"), (Action::Reject, "Refuse"), (Action::Limit, "Limit")] {
            self.control(c, Rect::new(bx, 416.0, 68.0, 30.0), Hit::Action(a), name, self.action == a);
            bx += 72.0;
        }
        bx += 12.0;
        for (d, name) in [(Dir::In, "Incoming"), (Dir::Out, "Outgoing")] {
            self.control(c, Rect::new(bx, 416.0, 82.0, 30.0), Hit::Dir(d), name, self.dir == d);
            bx += 86.0;
        }
        self.input(c, Rect::new(x, 454.0, 150.0, 32.0), Hit::Port, "Port, e.g. 8080");
        for (i, (p, name)) in [(Proto::Tcp, "TCP"), (Proto::Udp, "UDP"), (Proto::Any, "Both")].into_iter().enumerate() {
            self.control(c, Rect::new(x + 158.0 + i as f32 * 54.0, 455.0, 50.0, 30.0), Hit::Proto(p), name, self.proto == p);
        }
        self.input(c, Rect::new(x + 326.0, 454.0, cw - 326.0 - 90.0, 32.0), Hit::From, "From anywhere");
        self.control(c, Rect::new(x + cw - 82.0, 455.0, 82.0, 30.0), Hit::Add, "Add", true);
        c.text(x, 516.0, "Let in a common service", 12.5, false, t.text_dim);
        for (i, (name, _)) in PRESETS.iter().enumerate() {
            let w = cw / 3.0;
            self.control(c, Rect::new(x + (i % 3) as f32 * w, 524.0 + (i / 3) as f32 * 36.0, w - 8.0, 30.0), Hit::Preset(i), name, false);
        }
    }
    fn page_protection(&mut self, c: &mut Canvas, x: f32, cw: f32) {
        let t = self.tokens.clone();
        c.text(x, 40.0, "Protection", 22.0, true, t.text);
        c.text(x, 62.0, "What guards this computer.", 12.5, false, t.text_dim);
        for (i, (name, ok, what)) in self.protections().into_iter().enumerate() {
            let r = Rect::new(x, 80.0 + i as f32 * 62.0, cw, 54.0);
            c.fill_rrect(r, 12.0, t.wash(14));
            let (cx, cy) = (r.x + 28.0, r.y + 27.0);
            c.fill_circle(cx, cy, 13.0, if ok { [60, 190, 112, 255] } else { t.wash(60) });
            if ok {
                c.polyline(&[(cx - 6.0, cy), (cx - 1.5, cy + 4.5), (cx + 6.5, cy - 4.5)], 2.4, [255, 255, 255, 255]);
            } else {
                c.fill_rrect(Rect::new(cx - 6.0, cy - 1.2, 12.0, 2.4), 1.2, [255, 255, 255, 255]);
            }
            c.text(r.x + 54.0, r.y + 23.0, name, 14.0, true, t.text);
            let what = c.ellipsize(&what, 12.0, false, cw - 70.0);
            c.text(r.x + 54.0, r.y + 42.0, &what, 12.0, false, t.text_dim);
        }
        c.text(x, 358.0, "Known security problems", 15.0, true, t.text);
        let label = if self.auditing.is_some() { "Checking…" } else { "Check now" };
        self.control(c, Rect::new(x + cw - 110.0, 340.0, 110.0, 30.0), Hit::CheckNow, label, false);
        let area = Rect::new(x, 378.0, cw, 218.0);
        c.fill_rrect(area, 12.0, t.wash(12));
        match &self.audit {
            None => {
                c.text(area.x + 16.0, area.y + 30.0, "Compares installed packages with the Arch security tracker (needs internet).", 12.5, false, t.text_dim);
            }
            Some(Err(e)) => {
                let e = c.ellipsize(e, 13.0, false, cw - 30.0);
                c.text(area.x + 16.0, area.y + 30.0, &e, 13.0, false, t.danger);
            }
            Some(Ok(list)) if list.is_empty() => {
                c.text(area.x + 16.0, area.y + 30.0, "No installed package has a known problem.", 13.5, true, t.text);
            }
            Some(Ok(list)) => {
                let head = format!("{} package{} with known problems. Updating often fixes them.", list.len(), if list.len() == 1 { "" } else { "s" });
                c.text(area.x + 16.0, area.y + 26.0, &head, 13.0, true, t.text);
                let room = 8;
                self.scroll = self.scroll.min(list.len().saturating_sub(room));
                for (i, line) in list.iter().skip(self.scroll).take(room).enumerate() {
                    let line = c.ellipsize(line, 12.0, false, cw - 32.0);
                    c.text(area.x + 16.0, area.y + 50.0 + i as f32 * 21.0, &line, 12.0, false, t.text_dim);
                }
            }
        }
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-firewall"
    }
    fn title(&self) -> String {
        "Firewall".into()
    }
    fn initial_size(&self) -> (f32, f32) {
        (760.0, 620.0)
    }
    fn theme(&mut self, settings: &Settings) {
        self.tokens = Tokens::from_settings(settings);
    }
    fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        c.clear();
        let (w, h) = c.logical_size();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, if t.opaque || t.high_contrast { t.opaque_surface } else { [0, 0, 0, 0] });
        // designed for 760 x 620: scaled down when the window is smaller
        self.zoom = (w / 760.0).min(h / 620.0).min(1.0).max(0.3);
        let base = c.scale();
        c.set_scale(base * self.zoom);
        let (w, h) = c.logical_size();
        self.hits.clear();
        self.order.clear();
        let mouse = self.mouse;
        self.mouse = (mouse.0 / self.zoom, mouse.1 / self.zoom);
        let left = ((w - 760.0) / 2.0).max(0.0);
        for (i, (tab, name)) in [(Tab::Firewall, "Firewall"), (Tab::Protection, "Protection")].into_iter().enumerate() {
            self.control(c, Rect::new(left + 14.0, 20.0 + i as f32 * 40.0, 126.0, 32.0), Hit::Tab(tab), name, self.tab == tab);
        }
        c.fill_rrect(Rect::new(left + 154.0, 16.0, 1.0, h - 32.0), 0.0, t.wash(30));
        let x = left + 172.0;
        let cw = 570.0;
        match self.tab {
            Tab::Firewall => self.page_firewall(c, x, cw),
            Tab::Protection => self.page_protection(c, x, cw),
        }
        if self.busy() {
            c.text(left + 18.0, h - 24.0, "Working…", 12.5, true, t.text);
        } else if !self.error.is_empty() {
            let e = c.ellipsize(&self.error, 12.5, true, cw);
            c.text(x, h - 10.0, &e, 12.5, true, t.danger);
        }
        self.mouse = mouse;
        c.set_scale(base);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
    }
    fn press(&mut self, button: Button, x: f32, y: f32, _mods: Mods) {
        if button != Button::Left {
            return;
        }
        let (x, y) = (x / self.zoom, y / self.zoom);
        if let Some(h) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1) {
            if let Some(p) = self.order.iter().position(|o| *o == h) {
                self.focus = p;
            }
            self.activate(h);
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {}
    fn wheel(&mut self, lines: f32, _sideways: f32, _mods: Mods) {
        let step = lines.abs().ceil() as usize;
        self.scroll = if lines > 0.0 { self.scroll + step } else { self.scroll.saturating_sub(step) };
    }
    fn key(&mut self, key: Key, mods: Mods) {
        let n = self.order.len().max(1);
        let at = self.order.get(self.focus).copied();
        match key {
            Key::Tab => self.focus = if mods.shift { (self.focus + n - 1) % n } else { (self.focus + 1) % n },
            Key::Enter => match at {
                Some(Hit::Port | Hit::From) => self.activate(Hit::Add),
                Some(h) => self.activate(h),
                None => {}
            },
            Key::Backspace => {
                match at {
                    Some(Hit::Port) => drop(self.port.pop()),
                    Some(Hit::From) => drop(self.from.pop()),
                    _ => {}
                }
                self.error.clear();
            }
            Key::Char(ch) if !mods.ctrl && !mods.alt => {
                match at {
                    Some(Hit::Port) if self.port.len() < 11 && (ch.is_ascii_digit() || ch == ':') => self.port.push(ch),
                    Some(Hit::From) if self.from.len() < 50 && (ch.is_ascii_hexdigit() || ".:/".contains(ch)) => self.from.push(ch),
                    Some(h) if ch == ' ' => self.activate(h),
                    _ => {}
                }
                self.error.clear();
            }
            _ => {}
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let changed = self.poll();
        (changed, Duration::from_millis(if self.busy() || self.auditing.is_some() { 80 } else { 900 }))
    }
    fn requests(&mut self) -> Vec<Request> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Fake;
    fn settle(a: &mut App) {
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while (a.busy() || a.auditing.is_some()) && std::time::Instant::now() < end {
            a.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!a.busy());
    }
    fn press(a: &mut App, c: &mut Canvas, h: Hit) {
        a.render(c);
        let r = a.hits.iter().find(|(_, x)| *x == h).unwrap_or_else(|| panic!("{h:?} not shown: {:?}", a.hits.iter().map(|x| x.1).collect::<Vec<_>>())).0;
        a.press(Button::Left, (r.x + r.w / 2.0) * a.zoom, (r.y + r.h / 2.0) * a.zoom, Mods::default());
        settle(a);
        a.render(c);
    }
    fn shot(c: &Canvas, name: &str) {
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            c.save_png(&std::path::Path::new(&dir).join(format!("firewall-{name}.png"))).unwrap();
        }
    }

    #[test]
    fn rules_are_shown_added_and_deleted() {
        let mut a = App::new(Box::new(Fake::new()));
        let mut c = Canvas::new(760, 620);
        a.theme(&Settings { theme: 1, ..Default::default() });
        a.render(&mut c);
        shot(&c, "1-locked");
        assert!(a.rules.is_none(), "nothing asks for a password by itself");
        press(&mut a, &mut c, Hit::Unlock);
        assert_eq!(a.rules.as_ref().unwrap().len(), 2);
        // a bad entry is explained and nothing is sent
        press(&mut a, &mut c, Hit::Add);
        assert!(a.error.contains("port"));
        press(&mut a, &mut c, Hit::Port);
        for ch in "8080x".chars() {
            a.key(Key::Char(ch), Mods::default());
        }
        press(&mut a, &mut c, Hit::From);
        for ch in "10.0.0.0/8".chars() {
            a.key(Key::Char(ch), Mods::default());
        }
        a.key(Key::Enter, Mods::default());
        settle(&mut a);
        a.render(&mut c);
        assert_eq!(a.rules.as_ref().unwrap().len(), 3);
        assert!(a.port.is_empty() && a.error.is_empty());
        assert!(a.rules.as_ref().unwrap()[2].line.contains("8080/tcp ALLOW IN 10.0.0.0/8"), "{:?}", a.rules);
        press(&mut a, &mut c, Hit::Preset(1));
        assert_eq!(a.rules.as_ref().unwrap().len(), 5);
        shot(&c, "2-rules");
        press(&mut a, &mut c, Hit::Delete(0));
        assert_eq!(a.rules.as_ref().unwrap().len(), 4);
        press(&mut a, &mut c, Hit::Incoming(Action::Reject));
        assert_eq!(a.facts.incoming, Some(Action::Reject));
        press(&mut a, &mut c, Hit::Switch);
        assert!(!a.facts.enabled);
        shot(&c, "3-off");
    }

    #[test]
    fn a_refused_password_changes_nothing_and_protections_are_read() {
        let mut fake = Fake::new();
        fake.refuse = true;
        let mut a = App::new(Box::new(fake));
        let mut c = Canvas::new(760, 620);
        press(&mut a, &mut c, Hit::Switch);
        assert!(a.facts.enabled && a.error.contains("password") && a.rules.is_none());
        let root = std::env::temp_dir().join(format!("nacre-prot-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sys/module/apparmor/parameters")).unwrap();
        std::fs::create_dir_all(root.join("proc")).unwrap();
        std::fs::write(root.join("sys/module/apparmor/parameters/enabled"), "Y\n").unwrap();
        std::fs::write(root.join("proc/cmdline"), "root=/dev/mapper/nacre-root cryptdevice=UUID=1:nacre-root\n").unwrap();
        a.root = root.clone();
        let p = a.protections();
        assert_eq!(p.iter().map(|x| x.1).collect::<Vec<_>>(), [true, true, false, true]);
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(parse_audit("openssl is affected by denial of service. High risk!\nnoise\n"), ["openssl: denial of service. High risk!"]);
        a.theme(&Settings { theme: 1, ..Default::default() });
        press(&mut a, &mut c, Hit::Tab(Tab::Protection));
        a.audit = Some(Ok(vec!["openssl: something. High risk!".into(); 3]));
        a.render(&mut c);
        shot(&c, "4-protection");
        // everything stays inside smaller windows
        for (w, h) in [(560u32, 460u32), (760, 620), (1400, 900)] {
            let mut c = Canvas::new(w, h);
            for tab in [Tab::Firewall, Tab::Protection] {
                a.tab = tab;
                a.render(&mut c);
                for (r, hit) in &a.hits {
                    assert!(r.x >= 0.0 && r.right() * a.zoom <= w as f32 + 0.5 && r.bottom() * a.zoom <= h as f32 + 0.5, "{w}x{h} {hit:?} {r:?}");
                }
            }
        }
    }
}
