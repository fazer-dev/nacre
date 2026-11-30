//! The window: saved computers on the left, the chosen one on the right, and a tab with a real terminal for every
//! connection.
use crate::model::{self, Action, Book, Host, KeyFile};
use glass_app::{Button, Program, Request};
use glass_term::Terminal;
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::picker::{self, Browse};
use glass_ui::field::{Field, wrap};
use glass_ui::tailnet::{self, Tailnet};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

pub const NAME: usize = 0;
pub const ADDRESS: usize = 1;
pub const USER: usize = 2;
pub const PORT: usize = 3;
pub const KEY: usize = 4;
pub const JUMP: usize = 5;
pub const FORWARDS: usize = 6;
pub const SEARCH: usize = 7;
pub const KEYNAME: usize = 8;
const FIELDS: usize = 9;
/// The size the window is laid out for; smaller ones show it scaled down.
const SIZE: (f32, f32) = (1000.0, 680.0);

/// The programs this one runs; tests point `dir` at stand-ins.
#[derive(Clone, Debug, Default)]
pub struct Tools {
    pub dir: Option<PathBuf>,
}
impl Tools {
    pub fn program(&self, name: &str) -> String {
        self.dir.as_ref().map_or_else(|| name.to_string(), |d| d.join(name).display().to_string())
    }
    /// A command whose first word is a program name.
    fn resolve(&self, mut argv: Vec<String>) -> Vec<String> {
        if let Some(first) = argv.first_mut() {
            *first = self.program(first);
        }
        argv
    }
    fn output(&self, argv: &[&str]) -> Result<std::process::Output, String> {
        std::process::Command::new(self.program(argv[0])).args(&argv[1..]).stdin(std::process::Stdio::null()).output().map_err(|e| format!("{}: {e}", argv[0]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Computers,
    Keys,
    ThisComputer,
    Session(usize),
}

pub struct Session {
    pub id: usize,
    pub title: String,
    argv: Vec<String>,
    pub term: Terminal,
    /// Pressing × on a live connection asks once.
    closing: bool,
}

/// This computer as an SSH server.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Server {
    pub installed: bool,
    pub running: bool,
    pub at_boot: bool,
    pub addresses: Vec<String>,
    pub allowed_keys: usize,
}

enum Msg {
    Tested(u32, Result<(), String>),
    Fingerprint(PathBuf, String),
    Tailnet(Tailnet),
    Server(Server),
    Done(Result<String, String>),
}

pub struct App {
    home: PathBuf,
    tools: Tools,
    pub book: Book,
    pub config_hosts: Vec<Host>,
    pub tailnet: Tailnet,
    /// The computer being shown (id 0: not saved).
    pub draft: Host,
    fields: Vec<Field>,
    /// The pointer is held down in this box, selecting.
    dragging: Option<usize>,
    /// The file picker, choosing a key file.
    pub browse: Browse<()>,
    pub focus: Option<usize>,
    pub view: View,
    pub sessions: Vec<Session>,
    next_session: usize,
    pub keys: Vec<KeyFile>,
    fingerprints: HashMap<PathBuf, String>,
    pub server: Option<Server>,
    pub message: String,
    pub bad: bool,
    /// A button waiting for a second press.
    pub armed: Option<String>,
    waiting: Vec<Receiver<Msg>>,
    scroll: f32,
    pub hits: Vec<(String, Rect)>,
    mouse: (f32, f32),
    term_area: Rect,
    selecting: bool,
    zoom: f32,
    active: Instant,
    tokens: Tokens,
    requests: Vec<Request>,
}

impl App {
    pub fn new(config: PathBuf, home: PathBuf, tools: Tools) -> App {
        let (book, notice) = Book::load(&config);
        let config_hosts = model::from_ssh_config(&home);
        let mut a = App { dragging: None, browse: Default::default(), home, tools, config_hosts, tailnet: Tailnet::default(), draft: Host::default(), fields: (0..FIELDS).map(|i| Field::new("", i == FORWARDS)).collect(), focus: None, view: View::Computers, sessions: vec![], next_session: 1, keys: vec![], fingerprints: HashMap::new(), server: None, bad: notice.is_some(), message: notice.unwrap_or_default(), armed: None, waiting: vec![], scroll: 0.0, hits: vec![], mouse: (-1.0, -1.0), term_area: Rect::new(0.0, 0.0, 0.0, 0.0), selecting: false, zoom: 1.0, active: Instant::now(), tokens: Tokens::from_settings(&Settings::default()), requests: vec![], book };
        let first = a.book.hosts.first().or(a.config_hosts.first()).cloned().unwrap_or_default();
        a.show(first);
        a.read_keys();
        let tools = a.tools.clone();
        a.background(move || Msg::Tailnet(tailnet::read(&tools.program("tailscale"))));
        a
    }
    fn background(&mut self, work: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        self.waiting.push(rx);
    }
    fn say(&mut self, r: Result<String, String>) {
        (self.message, self.bad) = match r {
            Ok(m) => (m, false),
            Err(e) => (e, true),
        };
    }
    /// Open a computer in the form.
    pub fn show(&mut self, h: Host) {
        let text = [h.name.clone(), h.address.clone(), h.user.clone(), if h.port == 0 { String::new() } else { h.port.to_string() }, h.key.clone(), h.jump.clone(), h.forwards.join("\n")];
        for (i, t) in text.iter().enumerate() {
            self.fields[i].set(t);
        }
        self.draft = h;
        self.focus = None;
        self.armed = None;
    }
    /// What the form says now.
    fn typed(&mut self) -> Result<Host, String> {
        // a computer from the SSH configuration is used as ssh knows it
        if self.draft.from_config {
            return Ok(self.draft.clone());
        }
        let get = |i: usize| self.fields[i].text().trim().to_string();
        let port = get(PORT);
        let port = if port.is_empty() { 0 } else { port.parse::<u16>().ok().filter(|p| *p > 0).ok_or("The port is a number from 1 to 65535.")? };
        let host = Host { id: self.draft.id, name: get(NAME), address: get(ADDRESS), user: get(USER), port, key: get(KEY), jump: get(JUMP).replace(' ', ""), forwards: get(FORWARDS).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect(), from_config: false };
        self.draft = host.clone();
        Ok(host)
    }
    pub fn save(&mut self) -> bool {
        match self.typed().and_then(|h| self.book.save(h)) {
            Ok(id) => {
                self.draft.id = id;
                self.draft.from_config = false;
                self.say(Ok("Saved.".into()));
                true
            }
            Err(e) => {
                self.say(Err(e));
                false
            }
        }
    }
    /// A new tab running `argv`.
    fn open_session(&mut self, title: String, argv: Vec<String>) {
        let argv = self.tools.resolve(argv);
        match Terminal::spawn(&argv, &self.home, &[], 100, 30) {
            Ok(term) => {
                let id = self.next_session;
                self.next_session += 1;
                self.sessions.push(Session { id, title, argv, term, closing: false });
                self.view = View::Session(id);
                self.focus = None;
                self.active = Instant::now();
            }
            Err(e) => self.say(Err(e)),
        }
    }
    pub fn act(&mut self, action: Action) {
        let public = self.keys.iter().find(|k| k.name == "id_ed25519").or(self.keys.first()).map(|k| k.public.clone()).filter(|_| self.draft.key.is_empty());
        let argv = self.typed().and_then(|h| Ok((h.command(action, &self.home, public.as_deref())?, h)));
        let (argv, host) = match argv {
            Ok(v) => v,
            Err(e) => return self.say(Err(e)),
        };
        if action == Action::Test {
            self.say(Ok(format!("Trying {}…", host.title())));
            let (tools, id) = (self.tools.clone(), host.id);
            return self.background(move || {
                let argv = tools.resolve(argv);
                let out = std::process::Command::new(&argv[0]).args(&argv[1..]).stdin(std::process::Stdio::null()).output();
                Msg::Tested(id, match out {
                    Ok(o) if o.status.success() => Ok(()),
                    Ok(o) => Err(model::explain(&String::from_utf8_lossy(&o.stderr))),
                    Err(e) => Err(format!("ssh: {e}")),
                })
            });
        }
        let what = match action {
            Action::Files => "files",
            Action::Tunnel => "tunnel",
            Action::CopyKey => "copy key",
            _ => "",
        };
        let title = if what.is_empty() { host.title().to_string() } else { format!("{} · {what}", host.title()) };
        self.message.clear();
        self.open_session(title, argv);
    }
    pub fn read_keys(&mut self) {
        self.keys = model::keys(&self.home);
        for k in self.keys.clone() {
            if !self.fingerprints.contains_key(&k.public) {
                let tools = self.tools.clone();
                self.background(move || {
                    let out = tools.output(&["ssh-keygen", "-l", "-f", &k.public.display().to_string()]);
                    let words = out.ok().filter(|o| o.status.success()).and_then(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().nth(1).map(str::to_string)).unwrap_or_default();
                    Msg::Fingerprint(k.public, words)
                });
            }
        }
    }
    fn read_server(&mut self) {
        let (tools, home) = (self.tools.clone(), self.home.clone());
        self.background(move || {
            let says = |args: &[&str]| tools.output(args).ok().map(|o| (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned()));
            let installed = says(&["systemctl", "cat", "sshd.service"]).is_some_and(|o| o.0);
            let running = says(&["systemctl", "is-active", "sshd.service"]).is_some_and(|o| o.0);
            let at_boot = says(&["systemctl", "is-enabled", "sshd.service"]).is_some_and(|o| o.0);
            let addresses = says(&["ip", "-brief", "address"]).map(|o| addresses(&o.1)).unwrap_or_default();
            let allowed_keys = std::fs::read_to_string(home.join(".ssh/authorized_keys")).map(|t| t.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).count()).unwrap_or(0);
            Msg::Server(Server { installed, running, at_boot, addresses, allowed_keys })
        });
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for s in &mut self.sessions {
            if s.term.poll() {
                changed = true;
                if self.view == View::Session(s.id) {
                    self.active = Instant::now();
                }
            }
            if let Some(text) = s.term.copied.take() {
                self.requests.push(Request::Copy(text));
            }
        }
        if let Some((_, chosen)) = self.browse.poll() {
            changed = true;
            if let Some(path) = chosen.into_iter().next() {
                let shown = path.strip_prefix(&self.home).map_or_else(|_| path.display().to_string(), |rest| format!("~/{}", rest.display()));
                self.fields[KEY].set(&shown);
            }
        }
        let mut messages = vec![];
        self.waiting.retain(|rx| match rx.try_recv() {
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
                Msg::Tested(id, r) => {
                    glass_ui::sound::cue(if r.is_ok() { glass_ui::sound::Sfx::Success } else { glass_ui::sound::Sfx::Error });
                    // said about the computer it was about, even if another is shown by now
                    let name = self.book.hosts.iter().find(|h| h.id == id).map(|h| format!("{}: ", h.title())).unwrap_or_default();
                    self.say(r.map(|()| format!("{name}It answers and your key signs in.")).map_err(|e| format!("{name}{e}")));
                }
                Msg::Fingerprint(p, f) => {
                    self.fingerprints.insert(p, f);
                }
                Msg::Tailnet(t) => self.tailnet = t,
                Msg::Server(s) => self.server = Some(s),
                Msg::Done(r) => {
                    self.say(r);
                    self.read_server();
                }
            }
        }
        changed
    }
    fn close_session(&mut self, id: usize) {
        let Some(i) = self.sessions.iter().position(|s| s.id == id) else { return };
        if self.sessions[i].term.exited.is_none() && !self.sessions[i].closing {
            self.sessions[i].closing = true;
            return self.say(Ok("Still connected. Press × again to end it.".into()));
        }
        self.sessions.remove(i);
        if self.view == View::Session(id) {
            self.view = View::Computers;
        }
        // keys may have been made or computers learnt in the meantime
        self.read_keys();
    }
    fn go(&mut self, view: View) {
        self.view = view;
        self.focus = None;
        self.armed = None;
        self.scroll = 0.0;
        self.message.clear();
        match view {
            View::Keys => self.read_keys(),
            View::ThisComputer => self.read_server(),
            _ => {}
        }
    }
    /// True the second time the same dangerous button is pressed.
    fn sure(&mut self, hit: &str) -> bool {
        if self.armed.as_deref() == Some(hit) {
            self.armed = None;
            return true;
        }
        self.armed = Some(hit.to_string());
        false
    }
    pub fn press_on(&mut self, hit: &str) {
        let (kind, rest) = hit.split_once(':').unwrap_or((hit, ""));
        if self.armed.as_deref().is_some_and(|a| a != hit) {
            self.armed = None;
        }
        if !matches!(kind, "session" | "close") {
            self.sessions.iter_mut().for_each(|s| s.closing = false);
        }
        match kind {
            "view" => self.go(match rest {
                "keys" => View::Keys,
                "this" => View::ThisComputer,
                _ => View::Computers,
            }),
            "session" => {
                if let Ok(id) = rest.parse() {
                    self.view = View::Session(id);
                    self.focus = None;
                }
            }
            "close" => {
                if let Ok(id) = rest.parse() {
                    self.close_session(id);
                }
            }
            "again" => {
                if let Some(s) = rest.parse::<usize>().ok().and_then(|id| self.sessions.iter().position(|s| s.id == id)) {
                    let (title, argv, id) = (self.sessions[s].title.clone(), self.sessions[s].argv.clone(), self.sessions[s].id);
                    // already resolved
                    match Terminal::spawn(&argv, &self.home, &[], 100, 30) {
                        Ok(term) => self.sessions[s] = Session { id, title, argv, term, closing: false },
                        Err(e) => self.say(Err(e)),
                    }
                }
            }
            "host" => {
                if let Some(h) = rest.parse::<u32>().ok().and_then(|id| self.book.hosts.iter().find(|h| h.id == id)).cloned() {
                    self.message.clear();
                    self.show(h);
                }
            }
            "config" => {
                if let Some(h) = self.config_hosts.iter().find(|h| h.address == rest).cloned() {
                    self.message.clear();
                    self.show(h);
                }
            }
            "peer" => {
                if let Some(p) = self.tailnet.peers.iter().find(|p| p.address() == rest).cloned() {
                    // a saved computer with this address, else a new one filled in
                    let h = self.book.hosts.iter().find(|h| h.address == p.address() || h.address == p.ip).cloned().unwrap_or_else(|| Host { name: p.name.clone(), address: p.address().to_string(), ..Default::default() });
                    self.message.clear();
                    self.show(h);
                }
            }
            "new" => {
                self.message.clear();
                self.show(Host::default());
                self.focus = Some(ADDRESS);
            }
            "copy-host" => {
                let h = Host { id: 0, name: self.draft.address.clone(), from_config: false, user: self.draft.user.clone(), ..self.draft.clone() };
                self.show(h);
                self.say(Ok("A copy to change. The alias still follows your SSH configuration.".into()));
            }
            "save" => drop(self.save()),
            "delete" => {
                if self.sure(hit) {
                    let id = self.draft.id;
                    match self.book.delete(id) {
                        Ok(()) => {
                            let next = self.book.hosts.first().cloned().unwrap_or_default();
                            self.show(next);
                            self.say(Ok("Removed from the list.".into()));
                        }
                        Err(e) => self.say(Err(e)),
                    }
                }
            }
            "forget" => {
                if self.sure(hit) {
                    let host = match self.typed().and_then(|h| h.check().map(|()| h)) {
                        Ok(h) => h,
                        Err(e) => return self.say(Err(e)),
                    };
                    let name = if host.port == 0 || host.port == 22 { host.address.clone() } else { format!("[{}]:{}", host.address, host.port) };
                    let tools = self.tools.clone();
                    self.background(move || Msg::Done(tools.output(&["ssh-keygen", "-R", &name]).and_then(|o| if o.status.success() { Ok(format!("The identity remembered for {name} was forgotten. Check the new fingerprint when you connect.")) } else { Err(format!("Nothing was remembered for {name}.")) })));
                }
            }
            "connect" => self.act(Action::Shell),
            "tunnel" => self.act(Action::Tunnel),
            "files" => self.act(Action::Files),
            "copy-key" => self.act(Action::CopyKey),
            "test" => self.act(Action::Test),
            "copy-public" => {
                if let Some(k) = self.keys.iter().find(|k| k.name == rest) {
                    self.requests.push(Request::Copy(k.line.clone()));
                    self.say(Ok(format!("The public key {rest} was copied. It is safe to share; the private one is not.")));
                }
            }
            "agent" => {
                if let Some(k) = self.keys.iter().find(|k| k.name == rest) {
                    let file = k.public.with_extension("").display().to_string();
                    self.open_session(format!("ssh-add {rest}"), vec!["ssh-add".into(), file]);
                }
            }
            "choose-key" => {
                let typed = self.fields[KEY].text().trim().to_string();
                let mut r = picker::Request::open("Choose a private key file");
                let at = if typed.is_empty() { self.home.join(".ssh") } else { model::expand(&typed, &self.home) };
                r.dir = at.ancestors().find(|p| p.is_dir()).map(Path::to_path_buf);
                if let Err(e) = self.browse.ask((), &r) {
                    self.say(Err(e));
                }
            }
            "use-key" => {
                if let Some(k) = self.keys.iter().find(|k| k.name == rest) {
                    let path = format!("~/.ssh/{}", k.name);
                    if !self.draft.from_config {
                        self.fields[KEY].set(&path);
                        self.go(View::Computers);
                        self.say(Ok(format!("{path} is filled in for this computer. Save to keep it.")));
                    } else {
                        self.say(Err("This computer takes its key from your SSH configuration.".into()));
                    }
                }
            }
            "make-key" => {
                let name = self.fields[KEYNAME].text().trim().to_string();
                let name = if name.is_empty() { "id_ed25519".to_string() } else { name };
                let comment = std::env::var("USER").unwrap_or_default() + "@nacre";
                match model::new_key(&self.home, &name, &comment) {
                    Ok(argv) => {
                        let dir = self.home.join(".ssh");
                        if !dir.is_dir() {
                            use std::os::unix::fs::DirBuilderExt;
                            if let Err(e) = std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                                return self.say(Err(format!("{}: {e}", dir.display())));
                            }
                        }
                        self.fields[KEYNAME].set("");
                        self.open_session(format!("new key {name}"), argv);
                    }
                    Err(e) => self.say(Err(e)),
                }
            }
            "server" => {
                let verb = if rest == "on" { "enable" } else { "disable" };
                if rest == "on" || self.sure(hit) {
                    self.say(Ok("Waiting for the administrator password…".into()));
                    let tools = self.tools.clone();
                    let systemctl = tools.program("systemctl");
                    let done = if rest == "on" { "Others can now sign in to this computer with your user name." } else { "The SSH server is off." };
                    self.background(move || Msg::Done(tools.output(&["pkexec", &systemctl, verb, "--now", "sshd.service"]).and_then(|o| if o.status.success() { Ok(done.to_string()) } else { Err("Nothing was changed.".into()) })));
                }
            }
            "firewall" => self.requests.push(Request::Spawn(vec![glass_ui::beside_program("glass-firewall")])),
            "copy-text" => {
                self.requests.push(Request::Copy(rest.to_string()));
                self.say(Ok("Copied.".into()));
            }
            "field" => self.focus = rest.parse().ok(),
            _ => {}
        }
    }

    // ------------------------------------------------------------------------------------------------ drawing
    fn button(&mut self, c: &mut Canvas, hit: &str, r: Rect, label: &str, on: bool) {
        c.cursor_area(r, "pointer");
        let t = self.tokens.clone();
        let hov = r.contains(self.mouse.0, self.mouse.1);
        let armed = self.armed.as_deref() == Some(hit);
        c.fill_rrect(r, 8.0, if armed { [t.danger[0], t.danger[1], t.danger[2], 120] } else if on { t.accent } else if hov { t.control_hover } else { t.control_fill });
        let label = c.ellipsize(if armed { "Sure?" } else { label }, 12.5, true, r.w - 10.0);
        let w = c.text_width(&label, 12.5, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 12.5, true, if on && !armed { t.accent_text } else { t.text });
        self.hits.push((hit.into(), r));
    }
    fn caption(&self, c: &mut Canvas, x: f32, y: f32, text: &str) {
        c.text(x, y, text, 11.0, true, self.tokens.text_dim);
    }
    fn field(&mut self, c: &mut Canvas, i: usize, r: Rect, hint: &str) {
        let t = self.tokens.clone();
        self.fields[i].draw(c, &t, r, hint, self.focus == Some(i));
        self.hits.push((format!("field:{i}"), r));
    }
    fn paragraph(c: &mut Canvas, x: f32, y: &mut f32, w: f32, text: &str, color: [u8; 4]) {
        for (a, b) in wrap(text, w, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 12.5, false)) {
            c.text(x, *y, &text[a..b], 12.5, false, color);
            *y += 18.0;
        }
    }
    fn draw_tabs(&mut self, c: &mut Canvas, w: f32) {
        let t = self.tokens.clone();
        let mut x = 14.0;
        for (hit, label, on) in [("view:computers", "Computers", self.view == View::Computers), ("view:keys", "Keys", self.view == View::Keys), ("view:this", "This computer", self.view == View::ThisComputer)] {
            let bw = c.text_width(label, 12.5, true) + 28.0;
            self.button(c, hit, Rect::new(x, 12.0, bw, 30.0), label, on);
            x += bw + 6.0;
        }
        x += 10.0;
        let n = self.sessions.len() as f32;
        let room = (w - x - 14.0).max(40.0);
        let each = (room / n.max(1.0) - 4.0).min(190.0);
        let list: Vec<(usize, String, bool)> = self.sessions.iter().map(|s| (s.id, s.title.clone(), s.term.exited.is_some())).collect();
        for (id, title, ended) in list {
            let r = Rect::new(x, 12.0, each, 30.0);
            let on = self.view == View::Session(id);
            c.fill_rrect(r, 8.0, if on { [t.accent[0], t.accent[1], t.accent[2], 80] } else { t.wash(if r.contains(self.mouse.0, self.mouse.1) { 30 } else { 16 }) });
            c.fill_circle(r.x + 11.0, r.y + 15.0, 3.5, if ended { t.text_dim } else { [90, 210, 130, 255] });
            self.hits.push((format!("session:{id}"), r));
            if each > 60.0 {
                let shown = c.ellipsize(&title, 12.0, on, each - 46.0);
                c.text(r.x + 20.0, r.y + 19.5, &shown, 12.0, on, t.text);
            }
            let close = Rect::new(r.right() - 24.0, r.y + 5.0, 20.0, 20.0);
            c.text(close.x + 6.0, close.y + 14.5, "×", 14.0, false, t.text_dim);
            self.hits.push((format!("close:{id}"), close));
            x += each + 4.0;
        }
    }
    fn draw_list(&mut self, c: &mut Canvas, h: f32) {
        let t = self.tokens.clone();
        self.field(c, SEARCH, Rect::new(14.0, 54.0, 232.0, 32.0), "Search");
        let q = self.fields[SEARCH].text().to_lowercase();
        let area = Rect::new(10.0, 94.0, 240.0, h - 94.0 - 54.0);
        // (heading or hit, title, line under it, chosen, online dot)
        let mut rows: Vec<(String, String, String, bool, Option<bool>)> = vec![];
        let fits = |a: &str, b: &str| q.is_empty() || a.to_lowercase().contains(&q) || b.to_lowercase().contains(&q);
        let heading = |s: &str| (String::new(), s.to_string(), String::new(), false, None);
        let saved: Vec<_> = self.book.hosts.iter().filter(|h| fits(h.title(), &h.target())).map(|h| (format!("host:{}", h.id), h.title().to_string(), h.target(), !self.draft.from_config && self.draft.id == h.id, None)).collect();
        if !saved.is_empty() {
            rows.push(heading("SAVED"));
            rows.extend(saved);
        }
        let config: Vec<_> = self.config_hosts.iter().filter(|h| fits(&h.name, &h.address)).map(|h| (format!("config:{}", h.address), h.address.clone(), if h.user.is_empty() { h.name.clone() } else { format!("{} as {}", h.name, h.user) }, self.draft.from_config && self.draft.address == h.address, None)).collect();
        if !config.is_empty() {
            rows.push(heading("FROM YOUR SSH CONFIGURATION"));
            rows.extend(config);
        }
        let peers: Vec<_> = self.tailnet.peers.iter().filter(|p| fits(&p.name, p.address())).map(|p| (format!("peer:{}", p.address()), p.name.clone(), format!("{}{}", p.ip, if p.online { "" } else { " · offline" }), false, Some(p.online))).collect();
        if !peers.is_empty() {
            rows.push(heading("ON YOUR TAILSCALE NETWORK"));
            rows.extend(peers);
        }
        let height = |hit: &str| if hit.is_empty() { 26.0 } else { 48.0 };
        let total: f32 = rows.iter().map(|r| height(&r.0)).sum();
        self.scroll = self.scroll.clamp(0.0, (total - area.h).max(0.0));
        c.push_clip(area);
        let mut y = area.y - self.scroll;
        for (hit, title, sub, on, dot) in rows {
            let rh = height(&hit);
            if y + rh >= area.y && y <= area.bottom() {
                if hit.is_empty() {
                    let title = c.ellipsize(&title, 10.5, true, area.w - 12.0);
                    c.text(area.x + 8.0, y + 17.0, &title, 10.5, true, t.text_dim);
                } else {
                    let r = Rect::new(area.x + 4.0, y + 2.0, area.w - 8.0, rh - 4.0);
                    c.fill_rrect(r, 10.0, if on { [t.accent[0], t.accent[1], t.accent[2], 70] } else { t.wash(if r.contains(self.mouse.0, self.mouse.1) { 28 } else { 12 }) });
                    let indent = if let Some(online) = dot {
                        c.fill_circle(r.x + 13.0, r.y + 15.0, 4.0, if online { [90, 210, 130, 255] } else { t.wash(90) });
                        14.0
                    } else {
                        0.0
                    };
                    let title = c.ellipsize(&title, 13.0, true, r.w - 20.0 - indent);
                    c.text(r.x + 10.0 + indent, r.y + 19.0, &title, 13.0, true, t.text);
                    let sub = c.ellipsize(&sub, 11.0, false, r.w - 20.0);
                    c.text(r.x + 10.0, r.y + 36.0, &sub, 11.0, false, t.text_dim);
                    if r.y >= area.y && r.bottom() <= area.bottom() + 1.0 {
                        self.hits.push((hit, r));
                    }
                }
            }
            y += rh;
        }
        c.pop_clip();
        let on = !self.draft.from_config && self.draft.id == 0;
        self.button(c, "new", Rect::new(14.0, h - 46.0, 232.0, 32.0), "New computer", on);
    }
    fn draw_computers(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let t = self.tokens.clone();
        self.draw_list(c, h);
        c.fill_rrect(Rect::new(258.0, 56.0, 1.0, h - 70.0), 0.0, t.wash(30));
        let x = 276.0;
        let cw = w - x - 20.0;
        if self.draft.from_config {
            c.text(x, 80.0, &self.draft.address.clone(), 19.0, true, t.text);
            let mut y = 106.0;
            Self::paragraph(c, x, &mut y, cw, "This computer is described in ~/.ssh/config. Nacre reads that file and never changes it; ssh follows it when connecting.", t.text_dim);
            y += 8.0;
            let name = self.draft.name.clone();
            c.text(x, y, &name, 13.0, false, t.text);
        } else {
            self.caption(c, x, 70.0, "NAME");
            self.field(c, NAME, Rect::new(x, 76.0, cw, 32.0), "What you call it");
            self.caption(c, x, 130.0, "ADDRESS");
            self.field(c, ADDRESS, Rect::new(x, 136.0, cw - 330.0, 32.0), "box.local, 192.168.1.20, or a Tailscale name");
            self.caption(c, x + cw - 316.0, 130.0, "USER");
            self.field(c, USER, Rect::new(x + cw - 316.0, 136.0, 200.0, 32.0), "yours");
            self.caption(c, x + cw - 104.0, 130.0, "PORT");
            self.field(c, PORT, Rect::new(x + cw - 104.0, 136.0, 104.0, 32.0), "22");
            self.caption(c, x, 190.0, "KEY FILE (EMPTY: SSH'S USUAL CHOICE)");
            self.field(c, KEY, Rect::new(x, 196.0, (cw - 12.0) / 2.0 - 90.0, 32.0), "~/.ssh/id_ed25519");
            self.button(c, "choose-key", Rect::new(x + (cw - 12.0) / 2.0 - 82.0, 196.0, 82.0, 32.0), "Choose…", false);
            self.caption(c, x + (cw + 12.0) / 2.0, 190.0, "GO THROUGH (JUMP HOSTS)");
            self.field(c, JUMP, Rect::new(x + (cw + 12.0) / 2.0, 196.0, (cw - 12.0) / 2.0, 32.0), "user@gateway");
            self.caption(c, x, 250.0, "PORT FORWARDS, ONE PER LINE");
            self.field(c, FORWARDS, Rect::new(x, 256.0, cw, 76.0), "L 8080:localhost:80 (their port 80 here on 8080)   or   D 1080 (SOCKS proxy)");
        }
        let y = 346.0;
        self.button(c, "connect", Rect::new(x, y, 130.0, 36.0), "Connect", true);
        self.button(c, "files", Rect::new(x + 138.0, y, 90.0, 36.0), "Files", false);
        self.button(c, "tunnel", Rect::new(x + 236.0, y, 110.0, 36.0), "Tunnel only", false);
        self.button(c, "copy-key", Rect::new(x + 354.0, y, 120.0, 36.0), "Copy my key", false);
        self.button(c, "test", Rect::new(x + 482.0, y, 80.0, 36.0), "Test", false);
        let y = 392.0;
        if self.draft.from_config {
            self.button(c, "copy-host", Rect::new(x, y, 160.0, 32.0), "Make a saved copy", false);
        } else {
            self.button(c, "save", Rect::new(x, y, 100.0, 32.0), "Save", false);
            if self.draft.id != 0 {
                self.button(c, "delete", Rect::new(x + 108.0, y, 100.0, 32.0), "Remove", false);
            }
        }
        self.button(c, "forget", Rect::new(x + cw - 150.0, y, 150.0, 32.0), "Forget identity", false);
        let mut y = 452.0;
        if !self.message.is_empty() {
            let (m, bad) = (self.message.clone(), self.bad);
            Self::paragraph(c, x, &mut y, cw, &m, if bad { t.danger } else { t.text });
            y += 8.0;
        }
        for line in ["Connect opens a tab with a terminal; passwords and passphrases are typed there and never stored.", "Files opens sftp (get, put, ls, cd). Copy my key lets you sign in to that computer without a password.", "Reaching a computer from another network: add both to the same Tailscale network and use its name above."] {
            if y < h - 24.0 {
                Self::paragraph(c, x, &mut y, cw, line, t.text_dim);
                y += 4.0;
            }
        }
    }
    fn draw_keys(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let t = self.tokens.clone();
        let (x, cw) = (24.0, w - 48.0);
        c.text(x, 78.0, "Your keys", 17.0, true, t.text);
        let mut y = 92.0;
        Self::paragraph(c, x, &mut { y += 8.0; y }, cw, "A key signs you in without a password. Give other computers the public half; never give anyone the private one.", t.text_dim);
        y = 124.0;
        let keys = self.keys.clone();
        let list = Rect::new(x, y, cw, (h - y - 150.0).max(60.0));
        self.scroll = self.scroll.clamp(0.0, (keys.len() as f32 * 62.0 - list.h).max(0.0));
        c.push_clip(list);
        if keys.is_empty() {
            c.text(x, y + 24.0, "There are no keys in ~/.ssh yet. Make one below.", 13.0, false, t.text);
        }
        for (i, k) in keys.iter().enumerate() {
            let r = Rect::new(x, list.y + i as f32 * 62.0 - self.scroll, cw, 56.0);
            if r.y < list.y - 1.0 || r.bottom() > list.bottom() + 1.0 {
                continue;
            }
            c.fill_rrect(r, 10.0, t.wash(14));
            let title = c.ellipsize(&format!("{}  ·  {}{}", k.name, k.kind, if k.has_private { "" } else { "  ·  public half only" }), 13.5, true, cw - 390.0);
            c.text(r.x + 14.0, r.y + 23.0, &title, 13.5, true, t.text);
            let print = self.fingerprints.get(&k.public).cloned().unwrap_or_default();
            let print = c.ellipsize(&print, 11.5, false, cw - 390.0);
            c.text(r.x + 14.0, r.y + 42.0, &print, 11.5, false, t.text_dim);
            self.button(c, &format!("copy-public:{}", k.name), Rect::new(r.right() - 364.0, r.y + 12.0, 130.0, 32.0), "Copy public key", false);
            if k.has_private {
                self.button(c, &format!("agent:{}", k.name), Rect::new(r.right() - 226.0, r.y + 12.0, 108.0, 32.0), "Add to agent", false);
                self.button(c, &format!("use-key:{}", k.name), Rect::new(r.right() - 110.0, r.y + 12.0, 98.0, 32.0), "Use here", false);
            }
        }
        c.pop_clip();
        let y = h - 132.0;
        self.caption(c, x, y, "MAKE A NEW KEY (ED25519)");
        self.field(c, KEYNAME, Rect::new(x, y + 8.0, 320.0, 32.0), "id_ed25519");
        self.button(c, "make-key", Rect::new(x + 332.0, y + 8.0, 120.0, 32.0), "Make key", true);
        let mut y = y + 64.0;
        let (m, color) = if self.message.is_empty() { ("You are asked for a passphrase in the terminal that opens. It protects the key if the file is copied.".to_string(), t.text_dim) } else { (self.message.clone(), if self.bad { t.danger } else { t.text }) };
        Self::paragraph(c, x, &mut y, cw, &m, color);
    }
    fn draw_this(&mut self, c: &mut Canvas, w: f32, _h: f32) {
        let t = self.tokens.clone();
        let (x, cw) = (24.0, w - 48.0);
        c.text(x, 78.0, "Signing in to this computer", 17.0, true, t.text);
        let Some(s) = self.server.clone() else {
            c.text(x, 110.0, "Looking…", 13.0, false, t.text_dim);
            return;
        };
        let mut y = 106.0;
        if !s.installed {
            Self::paragraph(c, x, &mut y, cw, "The SSH server is not installed (the package is called openssh).", t.text);
            return;
        }
        c.fill_circle(x + 6.0, y - 4.0, 6.0, if s.running { [90, 210, 130, 255] } else { t.wash(110) });
        let words = match (s.running, s.at_boot) {
            (true, true) => "On, and starts with the computer.",
            (true, false) => "On until the computer is restarted.",
            (false, true) => "Off now; set to start with the computer.",
            _ => "Off. Nobody can sign in over the network.",
        };
        c.text(x + 22.0, y, words, 13.5, true, t.text);
        y += 18.0;
        self.button(c, "server:on", Rect::new(x, y, 130.0, 34.0), "Turn on", !s.running);
        self.button(c, "server:off", Rect::new(x + 138.0, y, 130.0, 34.0), "Turn off", false);
        self.button(c, "firewall", Rect::new(x + 276.0, y, 160.0, 34.0), "Open Firewall…", false);
        y += 62.0;
        if !self.message.is_empty() {
            let (m, bad) = (self.message.clone(), self.bad);
            Self::paragraph(c, x, &mut y, cw, &m, if bad { t.danger } else { t.text });
            y += 12.0;
        }
        self.caption(c, x, y, "REACH IT WITH");
        y += 14.0;
        let user = std::env::var("USER").unwrap_or_else(|_| "you".into());
        let mut all: Vec<(String, String)> = s.addresses.iter().map(|a| (format!("ssh {user}@{a}"), "On the same network".to_string())).collect();
        if !self.tailnet.me.address().is_empty() && self.tailnet.state == tailnet::State::On {
            all.push((format!("ssh {user}@{}", self.tailnet.me.address()), "From anywhere on your Tailscale network".into()));
        }
        for (command, whence) in all.into_iter().take(6) {
            let r = Rect::new(x, y, cw, 44.0);
            c.fill_rrect(r, 10.0, t.wash(14));
            let command_shown = c.ellipsize(&command, 13.0, true, cw - 110.0);
            c.text(r.x + 14.0, r.y + 19.0, &command_shown, 13.0, true, t.text);
            c.text(r.x + 14.0, r.y + 35.0, &whence, 11.0, false, t.text_dim);
            self.button(c, &format!("copy-text:{command}"), Rect::new(r.right() - 84.0, r.y + 7.0, 72.0, 30.0), "Copy", false);
            y += 50.0;
        }
        y += 14.0;
        let keys = match s.allowed_keys {
            0 => "No keys are allowed yet: others need your password. To allow a key, add its public half to ~/.ssh/authorized_keys (Copy my key does that from the other computer).".to_string(),
            1 => "1 key may sign in without a password (~/.ssh/authorized_keys).".into(),
            n => format!("{n} keys may sign in without a password (~/.ssh/authorized_keys)."),
        };
        Self::paragraph(c, x, &mut y, cw, &keys, t.text_dim);
    }
    fn draw_session(&mut self, c: &mut Canvas, w: f32, h: f32, id: usize) {
        let t = self.tokens.clone();
        let body = Rect::new(10.0, 52.0, w - 20.0, h - 62.0);
        c.fill_rrect(body, 12.0, glass_term::BACKGROUND);
        let mut screen = body.inset(10.0);
        let Some(i) = self.sessions.iter().position(|s| s.id == id) else { return };
        let ended = self.sessions[i].term.exited;
        if ended.is_some() {
            screen.h = (screen.h - 46.0).max(40.0);
        }
        c.push_clip(screen);
        let focused = self.focus.is_none();
        self.sessions[i].term.draw(c, screen, focused);
        c.pop_clip();
        self.term_area = screen;
        if let Some(code) = ended {
            let y = body.bottom() - 42.0;
            let words = match code {
                Some(0) => "Finished.".to_string(),
                Some(255) => "The connection ended with an error (see above).".to_string(),
                Some(n) => format!("Ended with code {n}."),
                None => "Ended.".to_string(),
            };
            c.text(body.x + 16.0, y + 21.0, &words, 13.0, true, [236, 230, 222, 255]);
            self.button(c, &format!("again:{id}"), Rect::new(body.right() - 130.0, y, 120.0, 32.0), "Run again", true);
        } else if !self.message.is_empty() {
            let m = c.ellipsize(&self.message, 12.0, true, body.w - 20.0);
            c.text(body.x + 12.0, body.bottom() - 6.0, &m, 12.0, true, t.text);
        }
    }
    fn draw(&mut self, c: &mut Canvas) {
        let (w, h) = c.logical_size();
        self.hits.clear();
        self.term_area = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.draw_tabs(c, w);
        match self.view {
            View::Computers => self.draw_computers(c, w, h),
            View::Keys => self.draw_keys(c, w, h),
            View::ThisComputer => self.draw_this(c, w, h),
            View::Session(id) => self.draw_session(c, w, h, id),
        }
    }
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| Rect::new(h.1.x * self.zoom, h.1.y * self.zoom, h.1.w * self.zoom, h.1.h * self.zoom))
    }
    pub fn field_text(&self, i: usize) -> &str {
        self.fields[i].text()
    }
    pub fn session(&self) -> Option<&Session> {
        match self.view {
            View::Session(id) => self.sessions.iter().find(|s| s.id == id),
            _ => None,
        }
    }
    fn session_mut(&mut self) -> Option<&mut Session> {
        match self.view {
            View::Session(id) => self.sessions.iter_mut().find(|s| s.id == id),
            _ => None,
        }
    }
}

/// The addresses in `ip -brief address` worth giving to someone: not the loopback or container ones.
pub fn addresses(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| {
        let mut p = l.split_whitespace();
        let name = p.next()?;
        if ["lo", "docker", "veth", "br-", "virbr", "tailscale"].iter().any(|s| name.starts_with(s)) {
            return None;
        }
        let up = p.next()? != "DOWN";
        up.then(|| p.filter_map(|a| a.split('/').next()).filter(|a| a.contains('.')).map(str::to_string).collect::<Vec<_>>())
    }).flatten().collect()
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-ssh"
    }
    fn title(&self) -> String {
        self.session().map_or_else(|| "SSH".into(), |s| format!("SSH: {}", s.title))
    }
    fn initial_size(&self) -> (f32, f32) {
        SIZE
    }
    fn theme(&mut self, settings: &Settings) {
        self.tokens = Tokens::from_settings(settings);
    }
    fn render(&mut self, c: &mut Canvas) {
        let (w, h) = c.logical_size();
        self.zoom = (w / SIZE.0).min(h / SIZE.1).min(1.0);
        c.clear();
        if self.zoom < 1.0 {
            let scale = c.scale();
            c.set_scale(scale * self.zoom);
            self.draw(c);
            c.set_scale(scale);
        } else {
            self.draw(c);
        }
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        let (x, y) = (x / self.zoom, y / self.zoom);
        self.mouse = (x, y);
        if self.selecting {
            if let Some(t) = self.session_mut() {
                t.term.drag(x, y);
            }
        } else if let Some(i) = self.dragging {
            // dragging inside a field selects
            self.fields[i].point(x, y, true);
        } else if let Some(s) = self.session_mut() {
            s.term.pointer_moved(x, y);
        }
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        let (x, y) = (x / self.zoom, y / self.zoom);
        self.mouse = (x, y);
        let hit = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone());
        match button {
            Button::Left => {
                if let Some(name) = hit {
                    self.press_on(&name);
                    if let Some(i) = name.strip_prefix("field:").and_then(|i| i.parse::<usize>().ok()) {
                        self.fields[i].point(x, y, mods.shift);
                        self.dragging = Some(i);
                    }
                    return;
                }
                if self.term_area.contains(x, y) {
                    if let Some(s) = self.session_mut() {
                        // an editor or other program over there may take the mouse itself
                        if !s.term.pointer_down(x, y, mods) {
                            s.term.select(x, y, false);
                            self.selecting = true;
                        }
                    }
                } else {
                    self.focus = None;
                }
            }
            Button::Right if self.term_area.contains(x, y) => match self.session().and_then(|s| s.term.selected()) {
                Some(text) => self.requests.push(Request::Copy(text)),
                None => self.requests.push(Request::Paste),
            },
            Button::Back => self.go(View::Computers),
            _ => {}
        }
    }
    fn release(&mut self, button: Button, x: f32, y: f32) {
        let (x, y) = (x / self.zoom, y / self.zoom);
        if button == Button::Left {
            if let Some(s) = self.session_mut() {
                s.term.pointer_up(x, y);
            }
        }
        (self.selecting, self.dragging) = (false, None);
    }
    fn wheel(&mut self, lines: f32, _sideways: f32, mods: Mods) {
        let (x, y) = self.mouse;
        if matches!(self.view, View::Session(_)) {
            if let Some(s) = self.session_mut() {
                let n = if lines.abs() < 1.0 { lines.signum() as i32 } else { (lines * 3.0) as i32 };
                s.term.wheel(n, x, y, mods);
            }
        } else {
            self.scroll = (self.scroll + lines * 40.0).max(0.0);
        }
    }
    fn key(&mut self, key: Key, mods: Mods) {
        self.active = Instant::now();
        if matches!(self.view, View::Session(_)) {
            match key {
                Key::Char(c) if mods.ctrl && mods.shift && c.eq_ignore_ascii_case(&'c') => {
                    if let Some(text) = self.session().and_then(|s| s.term.selected()) {
                        self.requests.push(Request::Copy(text));
                    }
                }
                Key::Char(c) if mods.ctrl && mods.shift && c.eq_ignore_ascii_case(&'v') => self.requests.push(Request::Paste),
                Key::Insert if mods.shift => self.requests.push(Request::Paste),
                _ => {
                    if let Some(s) = self.session_mut().filter(|s| s.term.exited.is_none()) {
                        s.term.key(key, mods);
                    }
                }
            }
            return;
        }
        let Some(i) = self.focus else {
            if key == Key::Enter && self.view == View::Computers {
                self.act(Action::Shell);
            }
            return;
        };
        match key {
            Key::Escape => self.focus = None,
            Key::Tab if i <= FORWARDS => {
                let next = if mods.shift { (i + FORWARDS) % (FORWARDS + 1) } else { (i + 1) % (FORWARDS + 1) };
                self.focus = Some(next);
            }
            Key::Enter if i == KEYNAME => self.press_on("make-key"),
            Key::Enter if i < FORWARDS => self.act(Action::Shell),
            _ => match self.fields[i].key(key, mods) {
                Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                Outcome::Paste => self.requests.push(Request::Paste),
                _ => {}
            },
        }
    }
    fn paste(&mut self, text: Option<String>) {
        let Some(text) = text else { return };
        if matches!(self.view, View::Session(_)) {
            if let Some(s) = self.session().filter(|s| s.term.exited.is_none()) {
                s.term.paste(&text);
            }
        } else if let Some(i) = self.focus {
            self.fields[i].paste(&text);
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let changed = self.poll();
        let busy = self.active.elapsed() < Duration::from_millis(1500);
        let idle = if self.sessions.is_empty() && self.waiting.is_empty() && !self.browse.busy() { 200 } else { 60 };
        (changed, Duration::from_millis(if busy { 15 } else { idle }))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
