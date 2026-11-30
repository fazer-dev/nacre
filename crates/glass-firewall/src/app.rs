//! The window: the firewall and its rules, and the state of the other protections.
use crate::backend::Backend;
use crate::ufw::{self, Action, Blocked, Cmd, Dir, Facts, Listener, NewRule, PRESETS, Proto, Rule, Scope};
use glass_app::{Button, Program, Request};
use glass_ui::caret::{Caret, Style};
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Firewall,
    Ports,
    Blocked,
    Protection,
}
/// The design size of the window.
const SIZE: (f32, f32) = (760.0, 680.0);
const LEVELS: [(&str, &str); 4] = [("off", "Off"), ("low", "Low"), ("medium", "Medium"), ("high", "High")];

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
    /// Who services and ports are opened to.
    Scope(Scope),
    /// The answer to "let others use this service?".
    Offer(Scope),
    NotNow,
    /// A listening program's port: open it, or close it.
    OpenPort(usize),
    ClosePort(usize),
    /// A turned-away connection: block the address entirely, or let it reach that port.
    BlockAddress(usize),
    LetIn(usize),
    Logging(usize),
    Refresh,
}

/// What the open-ports and blocked pages read.
enum Look {
    Networks(Vec<String>),
    Listeners(Vec<Listener>),
    Blocked(Result<Vec<Blocked>, String>),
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
    /// The cursors of those two boxes.
    carets: [Caret; 2],
    pub error: String,
    scroll: usize,
    waiting: Option<Receiver<Done>>,
    /// Where the system is read from (tests give a folder of their own).
    pub root: PathBuf,
    /// Where `ss`, `journalctl` and `ip` are (tests: a folder of stand-ins; none: the system's).
    tools: Option<PathBuf>,
    pub scope: Scope,
    /// The private networks this computer is on.
    pub networks: Vec<String>,
    /// A service another program asked to open (index into `PRESETS`).
    pub offer: Option<usize>,
    pub listeners: Option<Vec<Listener>>,
    pub blocked: Option<Result<Vec<Blocked>, String>>,
    looking: Vec<Receiver<Look>>,
    /// Packages with known problems: none checked, checking, or the answer.
    pub audit: Option<Result<Vec<String>, String>>,
    auditing: Option<Receiver<Result<Vec<String>, String>>>,
    pub focus: usize,
    pub hits: Vec<(Rect, Hit)>,
    order: Vec<Hit>,
    mouse: (f32, f32),
    zoom: f32,
    tokens: Tokens,
    requests: Vec<Request>,
}

/// Lines of `arch-audit` as "package: what is wrong".
pub fn parse_audit(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| l.contains(" is affected by ")).map(|l| l.replacen(" is affected by ", ": ", 1)).collect()
}

impl App {
    pub fn new(backend: Box<dyn Backend>) -> App {
        let mut backend = backend;
        let facts = backend.facts();
        App { backend: Arc::new(Mutex::new(backend)), tab: Tab::Firewall, facts, rules: None, action: Action::Allow, dir: Dir::In, proto: Proto::Tcp, port: String::new(), from: String::new(), carets: Default::default(), error: String::new(), scroll: 0, waiting: None, root: PathBuf::from("/"), tools: None, scope: Scope::Local, networks: vec![], offer: None, listeners: None, blocked: None, looking: vec![], audit: None, auditing: None, focus: 0, hits: vec![], order: vec![], mouse: (-1.0, -1.0), zoom: 1.0, tokens: Tokens::from_settings(&Settings::default()), requests: vec![] }
    }
    /// Where the helper programs are, and read the local networks.
    pub fn use_tools(&mut self, dir: Option<PathBuf>) {
        self.tools = dir;
        self.look(Tab::Firewall);
    }
    /// Ask to open a service by its word ("ssh", "remote-desktop-tailscale"). False if there is no such service.
    pub fn offer_service(&mut self, word: &str) -> bool {
        let (word, tailscale) = word.strip_suffix("-tailscale").map_or((word, false), |w| (w, true));
        let Some(i) = PRESETS.iter().position(|p| p.0 == word) else { return false };
        self.offer = Some(i);
        if tailscale {
            self.scope = Scope::Tailscale;
        }
        // Enter answers with the choice that is lit
        self.focus = usize::from(self.scope == Scope::Tailscale);
        true
    }
    fn look(&mut self, tab: Tab) {
        let dir = self.tools.clone();
        let program = move |name: &str| dir.as_ref().map_or_else(|| name.to_string(), |d| d.join(name).display().to_string());
        let (tx, rx) = channel();
        self.looking.push(rx);
        std::thread::spawn(move || {
            let run = |name: &str, args: &[&str]| std::process::Command::new(program(name)).args(args).env("LC_ALL", "C").stdin(std::process::Stdio::null()).output();
            let nets = run("ip", &["-brief", "-4", "address"]).map(|o| ufw::local_networks(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default();
            let _ = tx.send(Look::Networks(nets));
            match tab {
                Tab::Ports => {
                    let list = run("ss", &["-H", "-tulnp"]).map(|o| ufw::parse_listeners(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default();
                    let _ = tx.send(Look::Listeners(list));
                }
                Tab::Blocked => {
                    let r = match run("journalctl", &["-k", "--no-pager", "-n", "5000", "-o", "short-iso"]) {
                        // the journal says so when this user may not read the system's messages
                        Ok(o) if o.status.success() && !String::from_utf8_lossy(&o.stderr).contains("not seeing messages") => Ok(ufw::parse_blocked(&String::from_utf8_lossy(&o.stdout))),
                        Ok(_) => Err("The system log could not be read: your user needs to be in the \"systemd-journal\" or \"wheel\" group.".to_string()),
                        Err(e) => Err(format!("The system log could not be read: {e}")),
                    };
                    let _ = tx.send(Look::Blocked(r));
                }
                _ => {}
            }
        });
    }
    /// Open a service's ports to a scope.
    fn open_service(&mut self, preset: usize, scope: Scope) {
        match ufw::open_rules(PRESETS[preset].2, scope, &self.networks) {
            Ok(rules) => self.ask(rules.into_iter().map(Cmd::Add).collect()),
            Err(e) => self.error = e,
        }
    }
    pub fn looking(&self) -> bool {
        !self.looking.is_empty()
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
        let port = self.port.trim().to_string();
        let from = if self.from.trim().is_empty() { "any".to_string() } else { self.from.trim().to_string() };
        // no port, but an address: the rule is about everything from there
        let proto = if port.is_empty() { Proto::Any } else { self.proto };
        NewRule { action: self.action, dir: self.dir, port, proto, from, on: String::new(), first: false }
    }
    pub fn activate(&mut self, h: Hit) {
        if self.busy() && !matches!(h, Hit::Tab(_)) {
            return;
        }
        match h {
            Hit::Tab(t) => {
                (self.tab, self.focus, self.scroll) = (t, 0, 0);
                self.error.clear();
                if matches!(t, Tab::Ports | Tab::Blocked) {
                    self.look(t);
                }
            }
            Hit::Scope(s) => self.scope = s,
            Hit::Offer(s) => {
                if let Some(i) = self.offer.take() {
                    self.scope = s;
                    self.open_service(i, s);
                }
            }
            Hit::NotNow => self.offer = None,
            Hit::OpenPort(i) | Hit::ClosePort(i) => {
                if let Some(l) = self.listeners.as_ref().and_then(|l| l.get(i)).cloned() {
                    let port = l.port.to_string();
                    if matches!(h, Hit::OpenPort(_)) {
                        match ufw::open_rules(&[(&port, l.proto)], self.scope, &self.networks) {
                            Ok(rules) => self.ask(rules.into_iter().map(Cmd::Add).collect()),
                            Err(e) => self.error = e,
                        }
                    } else {
                        self.ask(vec![Cmd::Add(NewRule { action: Action::Deny, dir: Dir::In, port, proto: l.proto, from: "any".into(), on: String::new(), first: true })]);
                    }
                }
            }
            Hit::BlockAddress(i) | Hit::LetIn(i) => {
                let Some(b) = self.blocked.as_ref().and_then(|b| b.as_ref().ok()).and_then(|b| b.get(i)).cloned() else { return };
                let rule = if matches!(h, Hit::BlockAddress(_)) {
                    NewRule { action: Action::Deny, dir: Dir::In, port: String::new(), proto: Proto::Any, from: b.from, on: String::new(), first: true }
                } else {
                    let proto = match b.proto.as_str() {
                        "TCP" => Proto::Tcp,
                        "UDP" => Proto::Udp,
                        _ => return self.error = "Only TCP and UDP connections can be let in here".into(),
                    };
                    NewRule::allow(&b.port.to_string(), proto, &b.from, "")
                };
                self.ask(vec![Cmd::Add(rule)]);
            }
            Hit::Logging(k) => self.ask(vec![Cmd::Logging(LEVELS[k.min(3)].0.into())]),
            Hit::Refresh => self.look(self.tab),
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
                if r.port.is_empty() && r.from == "any" {
                    self.error = "Enter the port to make a rule for (or an address, for everything from it)".into();
                } else {
                    self.ask(vec![Cmd::Add(r)]);
                }
            }
            Hit::Preset(i) => self.open_service(i, self.scope),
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
        let mut seen = vec![];
        self.looking.retain(|rx| loop {
            match rx.try_recv() {
                Ok(l) => seen.push(l),
                Err(std::sync::mpsc::TryRecvError::Empty) => break true,
                Err(_) => break false,
            }
        });
        for l in seen {
            changed = true;
            match l {
                Look::Networks(n) => self.networks = n,
                Look::Listeners(l) => self.listeners = Some(l),
                Look::Blocked(b) => self.blocked = Some(b),
            }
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
        c.cursor_area(r, "pointer");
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
        let area = Rect::new(r.x + 10.0, r.y, (r.w - 22.0).max(1.0), r.h);
        let (caret, value) = if hit == Hit::Port { (&mut self.carets[0], &self.port) } else { (&mut self.carets[1], &self.from) };
        caret.draw(c, area, value, &Style::new(&t, 13.0, placeholder), focused);
    }
    /// A box, its cursor, how long its words may be and which characters belong in it.
    fn box_of(&mut self, hit: Hit) -> Option<(&mut Caret, &mut String, usize, fn(char) -> bool)> {
        match hit {
            Hit::Port => Some((&mut self.carets[0], &mut self.port, 11, |c| c.is_ascii_digit() || c == ':')),
            Hit::From => Some((&mut self.carets[1], &mut self.from, 50, |c| c.is_ascii_hexdigit() || ".:/".contains(c))),
            _ => None,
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
        c.text(x, 522.0, "Let in a common service, from", 12.5, false, t.text_dim);
        self.scopes(c, x + cw - 330.0, 506.0);
        for (i, (_, name, _)) in PRESETS.iter().enumerate() {
            let w = cw / 3.0;
            self.control(c, Rect::new(x + (i % 3) as f32 * w, 544.0 + (i / 3) as f32 * 36.0, w - 8.0, 30.0), Hit::Preset(i), name, false);
        }
    }
    fn scopes(&mut self, c: &mut Canvas, x: f32, y: f32) {
        let mut bx = x;
        for (s, name, w) in [(Scope::Local, "Local network", 116.0), (Scope::Tailscale, "Tailscale", 96.0), (Scope::Anywhere, "Anywhere", 100.0)] {
            self.control(c, Rect::new(bx, y, w, 28.0), Hit::Scope(s), name, self.scope == s);
            bx += w + 9.0;
        }
    }
    fn page_ports(&mut self, c: &mut Canvas, x: f32, cw: f32) {
        let t = self.tokens.clone();
        c.text(x, 40.0, "Open ports", 22.0, true, t.text);
        c.text(x, 62.0, "Programs on this computer waiting for connections. The firewall decides who reaches them.", 12.5, false, t.text_dim);
        self.control(c, Rect::new(x + cw - 96.0, 24.0, 96.0, 28.0), Hit::Refresh, if self.looking() { "Reading…" } else { "Refresh" }, false);
        c.text(x, 94.0, "Open to", 12.5, false, t.text_dim);
        self.scopes(c, x + 62.0, 78.0);
        let list = Rect::new(x, 116.0, cw, 530.0);
        c.fill_rrect(list, 12.0, t.wash(12));
        let Some(all) = self.listeners.clone() else {
            c.text(list.x + 16.0, list.y + 34.0, "Reading…", 13.0, false, t.text_dim);
            return;
        };
        if all.is_empty() {
            c.text(list.x + 16.0, list.y + 34.0, "Nothing is waiting for connections.", 13.0, false, t.text_dim);
        }
        let room = 11;
        self.scroll = self.scroll.min(all.len().saturating_sub(room));
        for (row, (i, l)) in all.iter().enumerate().skip(self.scroll).take(room).enumerate() {
            let y = list.y + 8.0 + row as f32 * 47.0;
            c.fill_circle(list.x + 18.0, y + 20.0, 4.5, if l.own_only { t.wash(90) } else { [230, 170, 70, 255] });
            c.text(list.x + 34.0, y + 17.0, &format!("{} {}", l.port, l.proto.word().to_uppercase()), 13.5, true, t.text);
            let who = if l.program.is_empty() { "A system or other user's program" } else { &l.program };
            let what = format!("{who}  ·  {}", if l.own_only { "only this computer can reach it" } else { "listening to the network" });
            let what = c.ellipsize(&what, 11.5, false, cw - if l.own_only { 60.0 } else { 220.0 });
            c.text(list.x + 34.0, y + 35.0, &what, 11.5, false, t.text_dim);
            if !l.own_only {
                self.control(c, Rect::new(list.right() - 168.0, y + 6.0, 76.0, 28.0), Hit::OpenPort(i), "Open", false);
                self.control(c, Rect::new(list.right() - 86.0, y + 6.0, 74.0, 28.0), Hit::ClosePort(i), "Close", false);
            }
        }
        if all.len() > room {
            c.text(x, 664.0, &format!("{} ports · scroll for more", all.len()), 11.0, false, t.text_dim);
        }
    }
    fn page_blocked(&mut self, c: &mut Canvas, x: f32, cw: f32) {
        let t = self.tokens.clone();
        c.text(x, 40.0, "Turned away", 22.0, true, t.text);
        c.text(x, 62.0, "Connections the firewall blocked, from the system log. Most are harmless background noise.", 12.5, false, t.text_dim);
        self.control(c, Rect::new(x + cw - 96.0, 24.0, 96.0, 28.0), Hit::Refresh, if self.looking() { "Reading…" } else { "Refresh" }, false);
        c.text(x, 94.0, "Logging", 12.5, false, t.text_dim);
        for (k, (word, name)) in LEVELS.iter().enumerate() {
            self.control(c, Rect::new(x + 62.0 + k as f32 * 82.0, 78.0, 76.0, 28.0), Hit::Logging(k), name, self.facts.logging == *word);
        }
        let list = Rect::new(x, 116.0, cw, 530.0);
        c.fill_rrect(list, 12.0, t.wash(12));
        let words = match &self.blocked {
            None => Some("Reading…".to_string()),
            Some(Err(e)) => Some(e.clone()),
            Some(Ok(b)) if b.is_empty() => Some(if self.facts.logging == "off" { "Nothing is listed: logging is off." } else { "Nothing has been turned away in the log." }.to_string()),
            Some(Ok(_)) => None,
        };
        if let Some(words) = words {
            for (k, (a, b)) in glass_ui::field::wrap(&words, cw - 32.0, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 13.0, false)).into_iter().enumerate() {
                c.text(list.x + 16.0, list.y + 34.0 + k as f32 * 19.0, &words[a..b], 13.0, false, t.text_dim);
            }
            return;
        }
        let all = self.blocked.clone().and_then(Result::ok).unwrap_or_default();
        let room = 11;
        self.scroll = self.scroll.min(all.len().saturating_sub(room));
        for (row, (i, b)) in all.iter().enumerate().skip(self.scroll).take(room).enumerate() {
            let y = list.y + 8.0 + row as f32 * 47.0;
            let from = c.ellipsize(&b.from, 13.5, true, cw - 260.0);
            c.text(list.x + 16.0, y + 17.0, &from, 13.5, true, t.text);
            let to = if b.port == 0 { b.proto.clone() } else { format!("port {} {}", b.port, b.proto) };
            let what = c.ellipsize(&format!("{to}  ·  {} time{}  ·  {}", b.times, if b.times == 1 { "" } else { "s" }, b.last), 11.5, false, cw - 260.0);
            c.text(list.x + 16.0, y + 35.0, &what, 11.5, false, t.text_dim);
            self.control(c, Rect::new(list.right() - 218.0, y + 6.0, 120.0, 28.0), Hit::BlockAddress(i), "Block address", false);
            if b.port != 0 {
                self.control(c, Rect::new(list.right() - 90.0, y + 6.0, 78.0, 28.0), Hit::LetIn(i), "Let in", false);
            }
        }
    }
    fn draw_offer(&mut self, c: &mut Canvas, preset: usize) {
        let t = self.tokens.clone();
        let (w, h) = c.logical_size();
        // only the question can be answered while it is shown
        self.hits.clear();
        self.order.clear();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, [0, 0, 0, 150]);
        let r = Rect::new((w - 520.0) / 2.0, (h - 240.0) / 2.0, 520.0, 240.0);
        c.fill_rrect(r, 16.0, [t.opaque_surface[0], t.opaque_surface[1], t.opaque_surface[2], 255]);
        c.stroke_rrect(r.inset(0.5), 16.0, 1.0, t.accent);
        c.text(r.x + 24.0, r.y + 40.0, &format!("Let other computers use {}?", PRESETS[preset].1), 17.0, true, t.text);
        let mut ports: Vec<String> = PRESETS[preset].2.iter().map(|(p, proto)| if *proto == Proto::Any { p.to_string() } else { format!("{p}/{}", proto.word()) }).collect();
        ports.dedup();
        let ports = c.ellipsize(&format!("Opens {}", ports.join(", ")), 12.5, false, r.w - 48.0);
        c.text(r.x + 24.0, r.y + 66.0, &ports, 12.5, false, t.text_dim);
        let note = if self.facts.enabled { "Choose who may connect. Rules you can delete again are added." } else { "The firewall is off now; the rules apply when it is turned on." };
        c.text(r.x + 24.0, r.y + 90.0, note, 12.5, false, t.text_dim);
        let first = self.scope;
        self.control(c, Rect::new(r.x + 24.0, r.y + 112.0, 230.0, 34.0), Hit::Offer(Scope::Local), "From my local network", first == Scope::Local);
        self.control(c, Rect::new(r.x + 266.0, r.y + 112.0, 230.0, 34.0), Hit::Offer(Scope::Tailscale), "From Tailscale only", first == Scope::Tailscale);
        self.control(c, Rect::new(r.x + 24.0, r.y + 156.0, 230.0, 34.0), Hit::Offer(Scope::Anywhere), "From anywhere", false);
        self.control(c, Rect::new(r.x + 266.0, r.y + 156.0, 230.0, 34.0), Hit::NotNow, "Not now", false);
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
        SIZE
    }
    fn theme(&mut self, settings: &Settings) {
        self.tokens = Tokens::from_settings(settings);
    }
    fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        c.clear();
        let (w, h) = c.logical_size();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, if t.opaque || t.high_contrast { t.opaque_surface } else { [0, 0, 0, 0] });
        // designed for one size: scaled down when the window is smaller
        self.zoom = (w / SIZE.0).min(h / SIZE.1).min(1.0).max(0.3);
        let base = c.scale();
        c.set_scale(base * self.zoom);
        let (w, h) = c.logical_size();
        self.hits.clear();
        self.order.clear();
        let mouse = self.mouse;
        self.mouse = (mouse.0 / self.zoom, mouse.1 / self.zoom);
        let left = ((w - SIZE.0) / 2.0).max(0.0);
        for (i, (tab, name)) in [(Tab::Firewall, "Firewall"), (Tab::Ports, "Open ports"), (Tab::Blocked, "Turned away"), (Tab::Protection, "Protection")].into_iter().enumerate() {
            self.control(c, Rect::new(left + 14.0, 20.0 + i as f32 * 40.0, 126.0, 32.0), Hit::Tab(tab), name, self.tab == tab);
        }
        c.fill_rrect(Rect::new(left + 154.0, 16.0, 1.0, h - 32.0), 0.0, t.wash(30));
        let x = left + 172.0;
        let cw = 570.0;
        match self.tab {
            Tab::Firewall => self.page_firewall(c, x, cw),
            Tab::Ports => self.page_ports(c, x, cw),
            Tab::Blocked => self.page_blocked(c, x, cw),
            Tab::Protection => self.page_protection(c, x, cw),
        }
        if self.busy() {
            c.text(left + 18.0, h - 24.0, "Working…", 12.5, true, t.text);
        } else if !self.error.is_empty() {
            let e = c.ellipsize(&self.error, 12.5, true, cw);
            c.text(x, h - 10.0, &e, 12.5, true, t.danger);
        }
        if let Some(i) = self.offer {
            self.draw_offer(c, i);
        }
        self.mouse = mouse;
        c.set_scale(base);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        let x = x / self.zoom;
        self.carets[0].drag(&self.port, x);
        self.carets[1].drag(&self.from, x);
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        if button != Button::Left {
            return;
        }
        let (x, y) = (x / self.zoom, y / self.zoom);
        if let Some(h) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1) {
            if let Some(p) = self.order.iter().position(|o| *o == h) {
                self.focus = p;
            }
            if let Some((caret, value, ..)) = self.box_of(h) {
                caret.press(value, x, mods.shift);
            }
            self.activate(h);
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {
        self.carets.iter_mut().for_each(Caret::release);
    }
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
            Key::Char(' ') if !mods.ctrl && !mods.alt && !matches!(at, Some(Hit::Port | Hit::From)) => {
                if let Some(h) = at {
                    self.activate(h);
                }
                self.error.clear();
            }
            _ => {
                if let Some((caret, value, max, allowed)) = at.and_then(|h| self.box_of(h)) {
                    let outcome = match key {
                        // only what belongs there is typed
                        Key::Char(ch) if !mods.ctrl && !allowed(ch) => Outcome::Ignored,
                        _ => caret.key(value, key, mods, max, false),
                    };
                    match outcome {
                        Outcome::Copy(text, _) => self.requests.push(Request::Copy(text)),
                        Outcome::Paste => self.requests.push(Request::Paste),
                        Outcome::Handled => self.error.clear(),
                        Outcome::Ignored => {}
                    }
                }
            }
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let changed = self.poll();
        (changed, Duration::from_millis(if self.busy() || self.looking() || self.auditing.is_some() { 80 } else { 900 }))
    }
    fn paste(&mut self, text: Option<String>) {
        let Some(h) = self.order.get(self.focus).copied() else { return };
        if let (Some(text), Some((caret, value, max, allowed))) = (text, self.box_of(h)) {
            let kept: String = text.trim().chars().filter(|c| allowed(*c)).collect();
            caret.insert(value, &kept, max);
        }
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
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
    fn a_click_moves_the_cursor_in_the_boxes() {
        let mut a = App::new(Box::new(Fake::new()));
        let mut c = Canvas::new(760, 680);
        a.theme(&Settings { theme: 1, ..Default::default() });
        press(&mut a, &mut c, Hit::Unlock);
        press(&mut a, &mut c, Hit::Port);
        for ch in "8090".chars() {
            a.key(Key::Char(ch), Mods::default());
        }
        a.render(&mut c);
        let r = a.hits.iter().find(|(_, h)| *h == Hit::Port).unwrap().0;
        let x = r.x + 10.0 + c.text_width("80", 13.0, false);
        a.press(Button::Left, x * a.zoom, (r.y + r.h / 2.0) * a.zoom, Mods::default());
        a.release(Button::Left, 0.0, 0.0);
        a.key(Key::Char('x'), Mods::default());
        a.key(Key::Char('7'), Mods::default());
        assert_eq!(a.port, "80790");
        a.key(Key::Delete, Mods::default());
        assert_eq!(a.port, "8070");
        a.paste(Some(" 12ab ".into()));
        assert_eq!(a.port, "807120");
    }
    #[test]
    fn rules_are_shown_added_and_deleted() {
        let mut a = App::new(Box::new(Fake::new()));
        let mut c = Canvas::new(760, 680);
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
        // a service from anywhere: its two rules
        press(&mut a, &mut c, Hit::Scope(Scope::Anywhere));
        press(&mut a, &mut c, Hit::Preset(2));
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
        for (w, h) in [(560u32, 460u32), (760, 680), (1400, 900)] {
            let mut c = Canvas::new(w, h);
            for tab in [Tab::Firewall, Tab::Ports, Tab::Blocked, Tab::Protection] {
                a.tab = tab;
                a.render(&mut c);
                for (r, hit) in &a.hits {
                    assert!(r.x >= 0.0 && r.right() * a.zoom <= w as f32 + 0.5 && r.bottom() * a.zoom <= h as f32 + 0.5, "{w}x{h} {hit:?} {r:?}");
                }
            }
        }
    }

    #[test]
    fn services_ports_and_turned_away_connections() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("nacre-fw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = |name: &str, body: &str| {
            let p = dir.join(name);
            std::fs::write(&p, format!("#!/bin/sh\ncat <<'END'\n{body}\nEND\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        script("ip", "lo UNKNOWN 127.0.0.1/8\nwlan0 UP 192.168.1.20/24");
        script("ss", "tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:((\"sshd\",pid=1,fd=3))\ntcp LISTEN 0 5 127.0.0.1:631 0.0.0.0:*");
        script("journalctl", "2026-11-29T10:00:00+0000 box kernel: [UFW BLOCK] IN=wlan0 OUT= SRC=203.0.113.7 DST=192.168.1.20 PROTO=TCP SPT=5 DPT=3389");
        let mut a = App::new(Box::new(Fake::new()));
        a.use_tools(Some(dir.clone()));
        a.theme(&Settings { theme: 1, ..Default::default() });
        let mut c = Canvas::new(760, 680);
        settle_looks(&mut a);
        assert_eq!(a.networks, ["192.168.1.0/24"]);
        // asked by another program: nothing happens until a choice is made, and nothing else can be pressed
        assert!(a.offer_service("remote-desktop-tailscale") && !a.offer_service("telnet"));
        a.render(&mut c);
        shot(&c, "5-offer");
        assert!(a.hits.iter().all(|h| matches!(h.1, Hit::Offer(_) | Hit::NotNow)));
        press(&mut a, &mut c, Hit::NotNow);
        assert!(a.offer.is_none() && a.rules.is_none());
        press(&mut a, &mut c, Hit::Unlock);
        a.offer_service("remote-desktop-tailscale");
        press(&mut a, &mut c, Hit::Offer(Scope::Tailscale));
        let lines: Vec<String> = a.rules.as_ref().unwrap().iter().map(|r| r.line.clone()).collect();
        assert_eq!(lines.iter().filter(|l| l.contains("on tailscale0")).count(), 6, "{lines:?}");
        // a service from the local network only
        press(&mut a, &mut c, Hit::Scope(Scope::Local));
        press(&mut a, &mut c, Hit::Preset(0));
        assert!(a.rules.as_ref().unwrap().last().unwrap().line.contains("22/tcp ALLOW IN 192.168.1.0/24"));
        press(&mut a, &mut c, Hit::Tab(Tab::Ports));
        settle_looks(&mut a);
        a.render(&mut c);
        shot(&c, "6-ports");
        assert!(a.hits.iter().any(|h| h.1 == Hit::OpenPort(0)) && !a.hits.iter().any(|h| h.1 == Hit::OpenPort(1)), "a port only this computer reaches has no buttons");
        press(&mut a, &mut c, Hit::ClosePort(0));
        assert!(a.rules.as_ref().unwrap()[0].line.starts_with("22/tcp DENY IN"), "a block goes first");
        press(&mut a, &mut c, Hit::Tab(Tab::Blocked));
        settle_looks(&mut a);
        a.render(&mut c);
        shot(&c, "7-blocked");
        press(&mut a, &mut c, Hit::BlockAddress(0));
        assert!(a.rules.as_ref().unwrap()[0].line.contains("DENY IN 203.0.113.7"));
        press(&mut a, &mut c, Hit::LetIn(0));
        assert!(a.rules.as_ref().unwrap().last().unwrap().line.contains("3389/tcp ALLOW IN 203.0.113.7"));
        press(&mut a, &mut c, Hit::Logging(2));
        assert_eq!(a.facts.logging, "medium");
        // an unreadable log is said
        script("journalctl", "");
        std::fs::write(dir.join("journalctl"), "#!/bin/sh\necho 'Hint: You are currently not seeing messages from other users' >&2\n").unwrap();
        press(&mut a, &mut c, Hit::Refresh);
        settle_looks(&mut a);
        assert!(matches!(&a.blocked, Some(Err(e)) if e.contains("systemd-journal")));
        for tab in [Tab::Firewall, Tab::Ports, Tab::Blocked, Tab::Protection] {
            a.tab = tab;
            let mut c = Canvas::new(760, 680);
            c.start_audit();
            a.render(&mut c);
            assert!(c.text_faults().is_empty(), "{tab:?}: {:?}", c.text_faults());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    fn settle_looks(a: &mut App) {
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while a.looking() && std::time::Instant::now() < end {
            a.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!a.looking());
    }
}
