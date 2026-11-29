//! The window: control another computer, share this one, and reach each other from anywhere.
use crate::model::{self, Book, Computer, MOONLIGHT_FLATPAK, RATES, SIZES};
use crate::sunshine::{self, Device, Login};
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::field::{Field, wrap};
use glass_ui::tailnet::{self, State, Tailnet};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

pub const NAME: usize = 0;
pub const ADDRESS: usize = 1;
pub const APP: usize = 2;
pub const BITRATE: usize = 3;
pub const USER: usize = 4;
pub const PASSWORD: usize = 5;
pub const PIN: usize = 6;
pub const DEVICE: usize = 7;
const FIELDS: usize = 8;
/// The size the window is laid out for; smaller ones show it scaled down.
const SIZE: (f32, f32) = (980.0, 700.0);
const GREEN: [u8; 4] = [90, 210, 130, 255];
const PACKAGES: [(&str, &str); 2] = [("moonlight", "moonlight-qt"), ("tailscale", "tailscale")];

/// The programs this one runs; tests point `dir` at stand-ins.
#[derive(Clone, Debug, Default)]
pub struct Tools {
    pub dir: Option<PathBuf>,
}
impl Tools {
    pub fn program(&self, name: &str) -> String {
        self.dir.as_ref().map_or_else(|| name.to_string(), |d| d.join(name).display().to_string())
    }
    fn has(&self, name: &str) -> bool {
        match &self.dir {
            Some(d) => d.join(name).is_file(),
            None => std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file())),
        }
    }
    fn run(&self, argv: &[&str]) -> Option<std::process::Output> {
        Command::new(self.program(argv[0])).args(&argv[1..]).stdin(Stdio::null()).output().ok()
    }
    fn ok(&self, argv: &[&str]) -> bool {
        self.run(argv).is_some_and(|o| o.status.success())
    }
    fn flatpak(&self, id: &str) -> bool {
        self.has("flatpak") && self.ok(&["flatpak", "info", id])
    }
    /// How Moonlight is started here.
    pub fn moonlight(&self) -> Option<Vec<String>> {
        if let Some(p) = ["moonlight", "moonlight-qt"].into_iter().find(|p| self.has(p)) {
            return Some(vec![self.program(p)]);
        }
        self.flatpak(MOONLIGHT_FLATPAK).then(|| vec![self.program("flatpak"), "run".into(), MOONLIGHT_FLATPAK.into()])
    }
}

/// Sunshine on this computer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Host {
    pub installed: bool,
    /// Its service's name, when it has one.
    pub unit: Option<String>,
    pub flatpak: bool,
    pub running: bool,
    pub at_login: bool,
}
pub fn look_at_host(tools: &Tools) -> Host {
    let unit = sunshine::UNITS.iter().find(|u| tools.ok(&["systemctl", "--user", "cat", u])).map(|u| u.to_string());
    let native = unit.is_some() || tools.has("sunshine");
    let flatpak = !native && tools.flatpak(sunshine::FLATPAK);
    let (running, at_login) = match &unit {
        Some(u) => (tools.ok(&["systemctl", "--user", "is-active", u]), tools.ok(&["systemctl", "--user", "is-enabled", u])),
        None => {
            let running = if flatpak { tools.run(&["flatpak", "ps", "--columns=application"]).is_some_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim() == sunshine::FLATPAK)) } else { tools.ok(&["pgrep", "-x", "sunshine"]) };
            (running, false)
        }
    };
    Host { installed: native || flatpak, unit, flatpak, running, at_login }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Control,
    Share,
    Anywhere,
}

enum Msg {
    Tailnet(Tailnet),
    Host(Host),
    Moonlight(bool),
    Paired(u32, Result<(), String>),
    Apps(Result<Vec<String>, String>),
    StreamEnded(Result<(), String>),
    Done(Result<String, String>),
    Devices(Result<Vec<Device>, String>),
    SignInPage(String),
}

pub struct App {
    home: PathBuf,
    tools: Tools,
    pub book: Book,
    pub draft: Computer,
    fields: Vec<Field>,
    pub focus: Option<usize>,
    pub view: View,
    pub tailnet: Tailnet,
    pub host: Option<Host>,
    pub moonlight: Option<bool>,
    /// The PIN to type on the other computer while pairing waits.
    pub pin: Option<String>,
    pub apps: Vec<String>,
    pub streaming: Option<String>,
    pub devices: Option<Vec<Device>>,
    /// The web page that finishes signing in to Tailscale.
    pub sign_in_page: Option<String>,
    busy: Vec<&'static str>,
    pub upnp: bool,
    pub message: String,
    pub bad: bool,
    pub armed: Option<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    looked: Instant,
    pub hits: Vec<(String, Rect)>,
    mouse: (f32, f32),
    zoom: f32,
    tokens: Tokens,
    requests: Vec<Request>,
}

impl App {
    pub fn new(config: PathBuf, home: PathBuf, tools: Tools) -> App {
        let (book, notice) = Book::load(&config);
        let (tx, rx) = channel();
        let upnp = sunshine::upnp(&home);
        let mut a = App { home, tools, draft: Computer::default(), fields: (0..FIELDS).map(|_| Field::new("", false)).collect(), focus: None, view: View::Control, tailnet: Tailnet::default(), host: None, moonlight: None, pin: None, apps: vec![], streaming: None, devices: None, sign_in_page: None, busy: vec![], upnp, bad: notice.is_some(), message: notice.unwrap_or_default(), armed: None, tx, rx, looked: Instant::now(), hits: vec![], mouse: (-1.0, -1.0), zoom: 1.0, tokens: Tokens::from_settings(&Settings::default()), requests: vec![], book };
        let first = a.book.computers.first().cloned().unwrap_or_default();
        a.show(first);
        a.fields[USER].set("");
        a.refresh();
        a
    }
    /// Run work on a thread; it reports through the channel.
    fn background(&self, work: impl FnOnce(&Sender<Msg>) -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let last = work(&tx);
            let _ = tx.send(last);
        });
    }
    pub fn refresh(&mut self) {
        self.looked = Instant::now();
        let t = self.tools.clone();
        self.background(move |_| Msg::Tailnet(tailnet::read(&t.program("tailscale"))));
        let t = self.tools.clone();
        self.background(move |_| Msg::Host(look_at_host(&t)));
        let t = self.tools.clone();
        self.background(move |_| Msg::Moonlight(t.moonlight().is_some()));
    }
    fn say(&mut self, r: Result<String, String>) {
        (self.message, self.bad) = match r {
            Ok(m) => (m, false),
            Err(e) => (e, true),
        };
    }
    pub fn show(&mut self, c: Computer) {
        let text = [c.name.clone(), c.address.clone(), c.app.clone(), if c.bitrate == 0 { String::new() } else { c.bitrate.to_string() }];
        for (i, t) in text.iter().enumerate() {
            self.fields[i].set(t);
        }
        self.draft = c;
        self.apps.clear();
        self.focus = None;
        self.armed = None;
    }
    fn typed(&mut self) -> Result<Computer, String> {
        let get = |i: usize| self.fields[i].text().trim().to_string();
        let bitrate = get(BITRATE);
        let bitrate = if bitrate.is_empty() { 0 } else { bitrate.parse::<u16>().ok().filter(|b| (1..=500).contains(b)).ok_or("The bitrate is in megabits per second, 1 to 500 (or empty).")? };
        let c = Computer { name: get(NAME), address: get(ADDRESS), app: get(APP), bitrate, ..self.draft.clone() };
        self.draft = c.clone();
        c.check()?;
        Ok(c)
    }
    pub fn go(&mut self, view: View) {
        self.view = view;
        self.focus = None;
        self.armed = None;
        self.message.clear();
        self.upnp = sunshine::upnp(&self.home);
        self.refresh();
    }
    /// Open a saved computer by name and start showing it.
    pub fn connect_to(&mut self, name: &str) -> bool {
        let Some(c) = self.book.computers.iter().find(|c| c.title().eq_ignore_ascii_case(name) || c.address == name).cloned() else { return false };
        self.show(c);
        self.connect();
        true
    }
    fn save(&mut self) -> bool {
        match self.typed().and_then(|c| self.book.save(c)) {
            Ok(id) => {
                self.draft.id = id;
                self.say(Ok("Saved.".into()));
                true
            }
            Err(e) => {
                self.say(Err(e));
                false
            }
        }
    }
    fn client(&mut self) -> Option<Vec<String>> {
        let m = self.tools.moonlight();
        if m.is_none() {
            self.moonlight = Some(false);
            self.say(Err("Moonlight, the program that shows the other computer, is not installed.".into()));
        }
        m
    }
    pub fn connect(&mut self) {
        let computer = match self.typed() {
            Ok(c) => c,
            Err(e) => return self.say(Err(e)),
        };
        if self.streaming.is_some() {
            return self.say(Err("A session is already open.".into()));
        }
        let (Some(mut argv), Ok(words)) = (self.client(), computer.stream()) else { return };
        argv.extend(words);
        // a computer connected to is worth keeping
        if computer.id == 0 {
            if let Ok(id) = self.book.save(computer.clone()) {
                self.draft.id = id;
            }
        }
        self.streaming = Some(computer.title().to_string());
        self.say(Ok(format!("Connecting to {}… Press Ctrl+Alt+Shift+Q in the session to leave it.", computer.title())));
        self.background(move |_| {
            let out = Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output();
            Msg::StreamEnded(match out {
                Ok(o) if o.status.success() => Ok(()),
                Ok(o) => Err(last_line(&o.stderr, "The session ended with an error.")),
                Err(e) => Err(format!("Moonlight: {e}")),
            })
        });
    }
    fn pair(&mut self) {
        let computer = match self.typed() {
            Ok(c) => c,
            Err(e) => return self.say(Err(e)),
        };
        if self.pin.is_some() {
            return;
        }
        let Some(mut argv) = self.client() else { return };
        let pin = match model::pin() {
            Ok(p) => p,
            Err(e) => return self.say(Err(e)),
        };
        if computer.id == 0 {
            if let Ok(id) = self.book.save(computer.clone()) {
                self.draft.id = id;
            }
        }
        argv.extend(["pair".into(), computer.address.clone(), "--pin".into(), pin.clone()]);
        self.pin = Some(pin);
        self.message.clear();
        let id = self.draft.id;
        self.background(move |_| {
            let out = Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output();
            Msg::Paired(id, match out {
                Ok(o) if o.status.success() => Ok(()),
                Ok(o) => Err(last_line(&o.stderr, "Pairing did not finish.")),
                Err(e) => Err(format!("Moonlight: {e}")),
            })
        });
    }
    /// Ask Moonlight for the other computer's applications, or to end the session there.
    fn ask(&mut self, word: &'static str) {
        let computer = match self.typed() {
            Ok(c) => c,
            Err(e) => return self.say(Err(e)),
        };
        let Some(mut argv) = self.client() else { return };
        argv.extend([word.to_string(), computer.address.clone()]);
        self.say(Ok(if word == "list" { "Asking for its applications…" } else { "Ending the session there…" }.into()));
        self.background(move |_| {
            let out = Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).output();
            let failed = "It did not answer. Is it on, sharing, and paired?";
            match (word, out) {
                ("list", Ok(o)) if o.status.success() => Msg::Apps(Ok(model::apps(&String::from_utf8_lossy(&o.stdout)))),
                ("list", Ok(o)) => Msg::Apps(Err(last_line(&o.stderr, failed))),
                (_, Ok(o)) if o.status.success() => Msg::Done(Ok("The session there was ended.".into())),
                (_, Ok(o)) => Msg::Done(Err(last_line(&o.stderr, failed))),
                (_, Err(e)) => Msg::Done(Err(format!("Moonlight: {e}"))),
            }
        });
    }
    /// Run a command whose success has a sentence.
    fn command(&mut self, argv: Vec<String>, done: &str, failed: &str) {
        let (tools, done, failed) = (self.tools.clone(), done.to_string(), failed.to_string());
        self.say(Ok("Working…".into()));
        self.background(move |_| {
            let words: Vec<&str> = argv.iter().map(String::as_str).collect();
            Msg::Done(match tools.run(&words) {
                Some(o) if o.status.success() => Ok(done),
                Some(o) => Err(format!("{failed} {}", last_line(&o.stderr, ""))),
                None => Err(failed),
            })
        });
    }
    fn host_command(&mut self, what: &str) {
        let Some(h) = self.host.clone() else { return };
        let words = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        match (what, h.unit.as_deref()) {
            ("start", Some(u)) => self.command(words(&["systemctl", "--user", "start", u]), "Sharing is on.", "Sunshine did not start."),
            ("stop", Some(u)) => self.command(words(&["systemctl", "--user", "stop", u]), "Sharing is off.", "Sunshine did not stop."),
            ("login-on", Some(u)) => self.command(words(&["systemctl", "--user", "enable", u]), "Sharing starts when you sign in.", "That could not be set."),
            ("login-off", Some(u)) => self.command(words(&["systemctl", "--user", "disable", u]), "Sharing no longer starts by itself.", "That could not be set."),
            ("start", None) => {
                let argv = if h.flatpak { words(&["flatpak", "run", sunshine::FLATPAK]) } else { words(&["sunshine"]) };
                let mut argv = argv;
                argv[0] = self.tools.program(&argv[0]);
                self.requests.push(Request::Spawn(argv));
                self.say(Ok("Starting Sunshine…".into()));
            }
            ("stop", None) if h.flatpak => self.command(words(&["flatpak", "kill", sunshine::FLATPAK]), "Sharing is off.", "Sunshine did not stop."),
            ("stop", None) => self.command(words(&["pkill", "-x", "sunshine"]), "Sharing is off.", "Sunshine did not stop."),
            _ => {}
        }
    }
    fn login(&mut self) -> Option<Login> {
        let l = Login { user: self.fields[USER].text().trim().to_string(), password: self.fields[PASSWORD].text().to_string() };
        if l.user.is_empty() || l.password.is_empty() {
            self.say(Err("Type Sunshine's user name and password first.".into()));
            return None;
        }
        Some(l)
    }
    fn list_devices(&mut self) {
        let Some(l) = self.login() else { return };
        let curl = self.tools.program("curl");
        self.background(move |_| Msg::Devices(sunshine::devices(&curl, &l)));
    }
    fn tailscale(&mut self, what: &str) {
        let program = self.tools.program("tailscale");
        let user = std::env::var("USER").unwrap_or_default();
        match what {
            "service" => {
                let systemctl = self.tools.program("systemctl");
                self.command(vec!["pkexec".into(), systemctl, "enable".into(), "--now".into(), "tailscaled.service".into()], "Tailscale is running. Now sign in.", "Nothing was changed.");
            }
            "signin" | "up" => {
                if self.busy.contains(&"tailscale") {
                    return;
                }
                if !user.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) || user.is_empty() {
                    return self.say(Err("Your user name could not be read.".into()));
                }
                self.busy.push("tailscale");
                self.say(Ok("Waiting for Tailscale (the administrator password may be asked for)…".into()));
                let pkexec = self.tools.program("pkexec");
                // `--operator` lets this user switch it on and off from then on without a password
                let first = what == "signin";
                self.background(move |tx| {
                    let attempt = |argv: Vec<String>| -> Result<(), String> {
                        let mut child = Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
                        let mut last = String::new();
                        // the page to sign in on is printed while the command waits
                        for line in BufReader::new(child.stderr.take().expect("piped")).take(100_000).lines().map_while(Result::ok) {
                            if let Some(page) = sign_in_page(&line) {
                                let _ = tx.send(Msg::SignInPage(page));
                            }
                            if !line.trim().is_empty() {
                                last = line.trim().to_string();
                            }
                        }
                        if child.wait().map_err(|e| e.to_string())?.success() { Ok(()) } else { Err(if last.is_empty() { "Tailscale did not connect.".into() } else { last }) }
                    };
                    let operator = format!("--operator={user}");
                    let result = if first { attempt(vec![pkexec, program.clone(), "up".into(), operator]) } else { attempt(vec![program.clone(), "up".into()]).or_else(|_| attempt(vec![pkexec, program, "up".into(), operator])) };
                    Msg::Done(result.map(|()| "Connected to your Tailscale network.".into()))
                });
            }
            "down" => {
                let pkexec = self.tools.program("pkexec");
                self.background(move |_| {
                    let ran = |argv: &[&str]| Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()).output().is_ok_and(|o| o.status.success());
                    let ok = ran(&[&program, "down"]) || ran(&[&pkexec, &program, "down"]);
                    Msg::Done(if ok { Ok("Disconnected from your Tailscale network.".into()) } else { Err("Tailscale was not disconnected.".into()) })
                });
            }
            _ => {}
        }
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(m) = self.rx.try_recv() {
            changed = true;
            match m {
                Msg::Tailnet(t) => self.tailnet = t,
                Msg::Host(h) => self.host = Some(h),
                Msg::Moonlight(m) => self.moonlight = Some(m),
                Msg::Paired(id, r) => {
                    self.pin = None;
                    glass_ui::sound::cue(if r.is_ok() { glass_ui::sound::Sfx::Success } else { glass_ui::sound::Sfx::Error });
                    let name = self.book.computers.iter().find(|c| c.id == id).map(|c| c.title().to_string()).unwrap_or_default();
                    self.say(r.map(|()| format!("Paired with {name}. Press Connect.")));
                }
                Msg::Apps(r) => match r {
                    Ok(a) => {
                        self.apps = a;
                        self.say(Ok(if self.apps.is_empty() { "It listed no applications." } else { "Choose an application below." }.into()));
                    }
                    Err(e) => self.say(Err(e)),
                },
                Msg::StreamEnded(r) => {
                    self.streaming = None;
                    self.say(r.map(|()| "The session ended.".into()));
                }
                Msg::Done(r) => {
                    self.busy.clear();
                    self.sign_in_page = None;
                    self.say(r);
                    self.refresh();
                }
                Msg::Devices(r) => match r {
                    Ok(d) => {
                        self.devices = Some(d);
                    }
                    Err(e) => self.say(Err(e)),
                },
                Msg::SignInPage(page) => {
                    self.requests.push(Request::Spawn(vec![self.tools.program("xdg-open"), page.clone()]));
                    self.sign_in_page = Some(page);
                    self.say(Ok("Finish signing in on the web page that opened.".into()));
                }
            }
        }
        // what is shown stays true while the window is open
        if self.looked.elapsed() > Duration::from_secs(8) {
            self.refresh();
        }
        changed
    }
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
        match kind {
            "view" => self.go(match rest {
                "share" => View::Share,
                "anywhere" => View::Anywhere,
                _ => View::Control,
            }),
            "computer" => {
                if let Some(c) = rest.parse::<u32>().ok().and_then(|id| self.book.computers.iter().find(|c| c.id == id)).cloned() {
                    self.message.clear();
                    self.show(c);
                }
            }
            "peer" => {
                if let Some(p) = self.tailnet.peers.iter().find(|p| p.address() == rest).cloned() {
                    let c = self.book.computers.iter().find(|c| c.address == p.address() || c.address == p.ip).cloned().unwrap_or_else(|| Computer { name: p.name.clone(), address: p.address().to_string(), ..Default::default() });
                    self.message.clear();
                    self.show(c);
                }
            }
            "new" => {
                self.message.clear();
                self.show(Computer::default());
                self.focus = Some(ADDRESS);
            }
            "save" => drop(self.save()),
            "delete" => {
                if self.sure(hit) {
                    match self.book.delete(self.draft.id) {
                        Ok(()) => {
                            let next = self.book.computers.first().cloned().unwrap_or_default();
                            self.show(next);
                            self.say(Ok("Removed from the list.".into()));
                        }
                        Err(e) => self.say(Err(e)),
                    }
                }
            }
            "connect" => self.connect(),
            "pair" => self.pair(),
            "apps" => self.ask("list"),
            "quit" => self.ask("quit"),
            "app" => {
                self.fields[APP].set(rest);
                self.draft.app = rest.to_string();
            }
            "size" => self.draft.size = rest.parse().unwrap_or(1),
            "fps" => self.draft.fps = rest.parse().unwrap_or(60),
            "fullscreen" => self.draft.fullscreen = !self.draft.fullscreen,
            "pointer" => self.draft.desktop_mouse = !self.draft.desktop_mouse,
            "sound" => self.draft.sound_there = !self.draft.sound_there,
            "install" => {
                if let Some((_, package)) = PACKAGES.iter().find(|p| p.0 == rest) {
                    let pacman = self.tools.program("pacman");
                    self.command(vec!["pkexec".into(), pacman, "-S".into(), "--noconfirm".into(), "--needed".into(), package.to_string()], &format!("{package} is installed."), &format!("{package} was not installed. In Software, search for it to see why."));
                }
            }
            "software" => self.requests.push(Request::Spawn(vec![glass_ui::beside_program("glass-software"), "--flatpak".into()])),
            "host" => self.host_command(rest),
            "web" => self.requests.push(Request::Spawn(vec![self.tools.program("xdg-open"), sunshine::WEB.into()])),
            "set-login" => {
                let Some(l) = self.login() else { return };
                let curl = self.tools.program("curl");
                self.background(move |_| Msg::Done(sunshine::set_login(&curl, &l).map(|()| "Sunshine's sign-in is set. Keep it somewhere safe.".into())));
            }
            "accept" => {
                let Some(l) = self.login() else { return };
                let (pin, name) = (self.fields[PIN].text().trim().to_string(), self.fields[DEVICE].text().trim().to_string());
                let curl = self.tools.program("curl");
                self.fields[PIN].set("");
                self.background(move |_| Msg::Done(sunshine::pair(&curl, &l, &pin, &name).map(|()| "Paired. That computer can now connect.".into())));
            }
            "devices" => self.list_devices(),
            "unpair" => {
                if self.sure(hit) {
                    let Some(l) = self.login() else { return };
                    let (curl, uuid) = (self.tools.program("curl"), rest.to_string());
                    self.devices = None;
                    self.background(move |_| {
                        let done = sunshine::unpair(&curl, &l, &uuid);
                        match done.and_then(|()| sunshine::devices(&curl, &l)) {
                            Ok(d) => Msg::Devices(Ok(d)),
                            Err(e) => Msg::Done(Err(e)),
                        }
                    });
                }
            }
            "firewall" => self.requests.push(Request::Spawn(vec![glass_ui::beside_program("glass-firewall"), "--allow".into(), rest.to_string()])),
            "tailscale" => self.tailscale(rest),
            "upnp" => {
                if self.upnp || self.sure(hit) {
                    let to = !self.upnp;
                    match sunshine::set_upnp(&self.home, to) {
                        Ok(()) => {
                            self.upnp = to;
                            self.say(Ok("Changed. Stop and start sharing for it to take effect.".into()));
                        }
                        Err(e) => self.say(Err(e)),
                    }
                }
            }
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
        let t = self.tokens.clone();
        let hov = r.contains(self.mouse.0, self.mouse.1);
        let armed = self.armed.as_deref() == Some(hit);
        c.fill_rrect(r, 8.0, if armed { [t.danger[0], t.danger[1], t.danger[2], 120] } else if on { t.accent } else if hov { t.control_hover } else { t.control_fill });
        let label = c.ellipsize(if armed { "Sure?" } else { label }, 12.5, true, r.w - 10.0);
        let w = c.text_width(&label, 12.5, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 12.5, true, if on && !armed { t.accent_text } else { t.text });
        self.hits.push((hit.into(), r));
    }
    fn switch(&mut self, c: &mut Canvas, hit: &str, x: f32, y: f32, on: bool, label: &str) {
        let t = self.tokens.clone();
        let sw = Rect::new(x, y, 36.0, 20.0);
        c.fill_rrect(sw, 10.0, if on { t.accent } else { t.wash(60) });
        c.fill_circle(if on { sw.right() - 10.0 } else { sw.x + 10.0 }, sw.y + 10.0, 8.0, [255, 255, 255, 255]);
        let w = c.text(x + 46.0, y + 15.0, label, 12.5, false, t.text);
        self.hits.push((hit.into(), Rect::new(x, y - 3.0, 46.0 + w, 26.0)));
    }
    fn caption(&self, c: &mut Canvas, x: f32, y: f32, text: &str) {
        c.text(x, y, text, 11.0, true, self.tokens.text_dim);
    }
    fn field(&mut self, c: &mut Canvas, i: usize, r: Rect, hint: &str) {
        let t = self.tokens.clone();
        if i == PASSWORD {
            // dots, never the password
            let focused = self.focus == Some(i);
            c.fill_rrect(r, 8.0, if t.opaque { t.opaque_field } else { t.wash(22) });
            c.stroke_rrect(r.inset(0.5), 8.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else { t.wash(50) });
            let n = self.fields[i].text().chars().count();
            if n == 0 && !focused {
                c.text(r.x + 10.0, r.y + r.h / 2.0 + 5.0, hint, 14.0, false, t.text_dim);
            }
            let shown = n.min(((r.w - 24.0) / 9.0) as usize);
            for k in 0..shown {
                c.fill_circle(r.x + 14.0 + k as f32 * 9.0, r.y + r.h / 2.0, 3.0, t.text);
            }
            if focused {
                c.fill_rrect(Rect::new(r.x + 11.0 + shown as f32 * 9.0, r.y + 8.0, 1.6, r.h - 16.0), 0.8, t.text);
            }
        } else {
            self.fields[i].draw(c, &t, r, hint, self.focus == Some(i));
        }
        self.hits.push((format!("field:{i}"), r));
    }
    fn paragraph(c: &mut Canvas, x: f32, y: &mut f32, w: f32, text: &str, color: [u8; 4]) {
        for (a, b) in wrap(text, w, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 12.5, false)) {
            c.text(x, *y, &text[a..b], 12.5, false, color);
            *y += 18.0;
        }
    }
    fn message_lines(&self, c: &mut Canvas, x: f32, y: &mut f32, w: f32) {
        if !self.message.is_empty() {
            let m = self.message.clone();
            let m: String = m.chars().take(300).collect();
            Self::paragraph(c, x, y, w, &m, if self.bad { self.tokens.danger } else { self.tokens.text });
            *y += 6.0;
        }
    }
    fn draw_control(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let t = self.tokens.clone();
        let mut y = 58.0;
        let saved: Vec<(String, String, String, bool, Option<bool>)> = self.book.computers.iter().map(|x| (format!("computer:{}", x.id), x.title().to_string(), x.address.clone(), x.id == self.draft.id, None)).collect();
        let peers: Vec<_> = self.tailnet.peers.iter().filter(|p| !self.book.computers.iter().any(|c| c.address == p.address() || c.address == p.ip)).map(|p| (format!("peer:{}", p.address()), p.name.clone(), format!("{}{}", p.ip, if p.online { "" } else { " · offline" }), self.draft.id == 0 && self.draft.address == p.address(), Some(p.online))).collect();
        let bottom = h - 56.0;
        for (title, rows) in [("COMPUTERS", saved), ("ON YOUR TAILSCALE NETWORK", peers)] {
            if rows.is_empty() || y + 70.0 > bottom {
                continue;
            }
            c.text(18.0, y + 8.0, title, 10.5, true, t.text_dim);
            y += 18.0;
            for (hit, title, sub, on, dot) in rows {
                if y + 46.0 > bottom {
                    break;
                }
                let r = Rect::new(14.0, y, 224.0, 44.0);
                c.fill_rrect(r, 10.0, if on { [t.accent[0], t.accent[1], t.accent[2], 70] } else { t.wash(if r.contains(self.mouse.0, self.mouse.1) { 28 } else { 12 }) });
                let indent = dot.map_or(0.0, |online| {
                    c.fill_circle(r.x + 13.0, r.y + 14.0, 4.0, if online { GREEN } else { t.wash(90) });
                    14.0
                });
                let title = c.ellipsize(&title, 13.0, true, r.w - 20.0 - indent);
                c.text(r.x + 10.0 + indent, r.y + 18.0, &title, 13.0, true, t.text);
                let sub = c.ellipsize(&sub, 11.0, false, r.w - 20.0);
                c.text(r.x + 10.0, r.y + 35.0, &sub, 11.0, false, t.text_dim);
                self.hits.push((hit, r));
                y += 48.0;
            }
            y += 8.0;
        }
        let new = self.draft.id == 0;
        self.button(c, "new", Rect::new(14.0, h - 46.0, 224.0, 32.0), "New computer", new);
        c.fill_rrect(Rect::new(250.0, 56.0, 1.0, h - 70.0), 0.0, t.wash(30));
        let x = 268.0;
        let cw = w - x - 20.0;
        let mut y = 62.0;
        if self.moonlight == Some(false) {
            c.fill_rrect(Rect::new(x, y, cw, 40.0), 10.0, t.wash(20));
            c.text(x + 14.0, y + 25.0, "Moonlight is needed to show another computer.", 13.0, true, t.text);
            self.button(c, "install:moonlight", Rect::new(x + cw - 170.0, y + 5.0, 160.0, 30.0), "Install Moonlight…", true);
            y += 50.0;
        }
        self.caption(c, x, y + 8.0, "NAME");
        self.caption(c, x + cw * 0.4 + 6.0, y + 8.0, "ADDRESS");
        self.field(c, NAME, Rect::new(x, y + 14.0, cw * 0.4 - 6.0, 32.0), "What you call it");
        self.field(c, ADDRESS, Rect::new(x + cw * 0.4 + 6.0, y + 14.0, cw * 0.6 - 6.0, 32.0), "A name or address");
        y += 56.0;
        if let Some(pin) = self.pin.clone() {
            let r = Rect::new(x, y, cw, 78.0);
            c.fill_rrect(r, 12.0, [t.accent[0], t.accent[1], t.accent[2], 50]);
            c.text(r.x + 18.0, r.y + 52.0, &pin, 40.0, true, t.text);
            let tx = r.x + 20.0 + c.text_width(&pin, 40.0, true) + 22.0;
            let mut ly = r.y + 30.0;
            Self::paragraph(c, tx, &mut ly, r.right() - tx - 14.0, "On the other computer open Remote Desktop → Share this computer, type this PIN and press Accept.", t.text);
            y += 88.0;
        }
        self.button(c, "connect", Rect::new(x, y, 140.0, 36.0), if self.streaming.is_some() { "Connected" } else { "Connect" }, true);
        self.button(c, "pair", Rect::new(x + 148.0, y, 110.0, 36.0), if self.pin.is_some() { "Waiting…" } else { "Pair" }, false);
        self.button(c, "quit", Rect::new(x + 266.0, y, 120.0, 36.0), "End session", false);
        self.button(c, "save", Rect::new(x + cw - 188.0, y, 90.0, 36.0), "Save", false);
        if self.draft.id != 0 {
            self.button(c, "delete", Rect::new(x + cw - 90.0, y, 90.0, 36.0), "Remove", false);
        }
        y += 54.0;
        self.message_lines(c, x, &mut y, cw);
        self.caption(c, x, y + 4.0, "PICTURE SIZE");
        for (k, (name, _)) in SIZES.iter().enumerate() {
            self.button(c, &format!("size:{k}"), Rect::new(x + k as f32 * 76.0, y + 12.0, 70.0, 30.0), name, self.draft.size == k);
        }
        let fx = x + 4.0 * 76.0 + 24.0;
        self.caption(c, fx, y + 4.0, "FRAMES A SECOND");
        let step = ((x + cw - fx) / RATES.len() as f32).min(66.0);
        for (k, rate) in RATES.iter().enumerate() {
            self.button(c, &format!("fps:{rate}"), Rect::new(fx + k as f32 * step, y + 12.0, step - 6.0, 30.0), &rate.to_string(), self.draft.fps == *rate);
        }
        y += 54.0;
        self.caption(c, x, y + 4.0, "BITRATE (MBPS)");
        self.field(c, BITRATE, Rect::new(x, y + 12.0, 150.0, 32.0), "automatic");
        self.caption(c, x + 168.0, y + 4.0, "APPLICATION THERE");
        self.field(c, APP, Rect::new(x + 168.0, y + 12.0, cw - 168.0 - 150.0, 32.0), "Desktop");
        self.button(c, "apps", Rect::new(x + cw - 140.0, y + 13.0, 140.0, 30.0), "List its apps", false);
        y += 52.0;
        if !self.apps.is_empty() {
            let mut ax = x;
            for app in self.apps.clone().iter().take(12) {
                let bw = (c.text_width(app, 12.5, true) + 24.0).min(220.0);
                if ax + bw > x + cw {
                    (ax, y) = (x, y + 34.0);
                }
                let on = self.fields[APP].text() == app;
                self.button(c, &format!("app:{app}"), Rect::new(ax, y, bw, 28.0), app, on);
                ax += bw + 6.0;
            }
            y += 38.0;
        }
        y += 6.0;
        let (full, pointer, sound) = (self.draft.fullscreen, self.draft.desktop_mouse, self.draft.sound_there);
        self.switch(c, "fullscreen", x, y, full, "Full screen");
        self.switch(c, "pointer", x + 150.0, y, pointer, "Desktop pointer (off for games)");
        self.switch(c, "sound", x + 430.0, y, sound, "Sound there too");
        y += 40.0;
        if y < h - 40.0 {
            Self::paragraph(c, x, &mut y, cw, "The first time: press Pair, then accept the PIN on the other computer. In a session, Ctrl+Alt+Shift+Q leaves it.", t.text_dim);
        }
    }
    fn draw_share(&mut self, c: &mut Canvas, w: f32, _h: f32) {
        let t = self.tokens.clone();
        let (x, cw) = (24.0, w - 48.0);
        c.text(x, 80.0, "Share this computer", 17.0, true, t.text);
        let mut y = 96.0;
        let Some(h) = self.host.clone() else {
            c.text(x, y + 14.0, "Looking…", 13.0, false, t.text_dim);
            return;
        };
        if !h.installed {
            Self::paragraph(c, x, &mut { y += 14.0; y }, cw, "Sharing uses Sunshine, which is not on this computer. It is on Flathub (dev.lizardbyte.app.Sunshine): install it from Software, and follow its note about the one-time setup it needs for input devices.", t.text);
            y += 66.0;
            self.button(c, "software", Rect::new(x, y, 200.0, 34.0), "Open Software…", true);
            y += 54.0;
            self.message_lines(c, x, &mut y, cw);
            return;
        }
        c.fill_circle(x + 6.0, y + 12.0, 6.0, if h.running { GREEN } else { t.wash(110) });
        c.text(x + 22.0, y + 17.0, if h.running { "Sharing is on." } else { "Sharing is off." }, 13.5, true, t.text);
        self.button(c, if h.running { "host:stop" } else { "host:start" }, Rect::new(x + 150.0, y - 3.0, 120.0, 32.0), if h.running { "Stop" } else { "Start sharing" }, !h.running);
        if h.unit.is_some() {
            self.switch(c, if h.at_login { "host:login-off" } else { "host:login-on" }, x + 290.0, y + 2.0, h.at_login, "Start when I sign in");
        }
        self.button(c, "firewall:remote-desktop", Rect::new(x + cw - 170.0, y - 3.0, 170.0, 32.0), "Allow in Firewall…", false);
        y += 46.0;
        self.message_lines(c, x, &mut y, cw);
        self.caption(c, x, y + 8.0, "SUNSHINE SIGN-IN (ASKED OF YOU, NEVER SAVED BY NACRE)");
        self.field(c, USER, Rect::new(x, y + 16.0, 220.0, 32.0), "user name");
        self.field(c, PASSWORD, Rect::new(x + 230.0, y + 16.0, 220.0, 32.0), "password");
        self.button(c, "set-login", Rect::new(x + 462.0, y + 17.0, 170.0, 30.0), "Set as the first one", false);
        self.button(c, "web", Rect::new(x + cw - 170.0, y + 17.0, 170.0, 30.0), "All its settings…", false);
        y += 66.0;
        self.caption(c, x, y + 8.0, "A COMPUTER ASKING TO PAIR SHOWS FOUR DIGITS");
        self.field(c, PIN, Rect::new(x, y + 16.0, 120.0, 32.0), "PIN");
        self.field(c, DEVICE, Rect::new(x + 130.0, y + 16.0, 320.0, 32.0), "A name for that computer");
        self.button(c, "accept", Rect::new(x + 462.0, y + 17.0, 120.0, 30.0), "Accept", true);
        y += 70.0;
        c.text(x, y + 8.0, "Paired computers", 14.0, true, t.text);
        self.button(c, "devices", Rect::new(x + 150.0, y - 8.0, 90.0, 28.0), "Show", false);
        y += 30.0;
        match self.devices.clone() {
            None => {}
            Some(d) if d.is_empty() => {
                c.text(x, y + 12.0, "None yet.", 12.5, false, t.text_dim);
            }
            Some(d) => {
                for device in d.iter().take(6) {
                    let r = Rect::new(x, y, cw.min(560.0), 38.0);
                    c.fill_rrect(r, 10.0, t.wash(14));
                    let name = c.ellipsize(&device.name, 13.0, true, r.w - 130.0);
                    c.text(r.x + 14.0, r.y + 24.0, &name, 13.0, true, t.text);
                    self.button(c, &format!("unpair:{}", device.uuid), Rect::new(r.right() - 100.0, r.y + 5.0, 90.0, 28.0), "Remove", false);
                    y += 44.0;
                }
            }
        }
    }
    fn draw_anywhere(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let t = self.tokens.clone();
        let (x, cw) = (24.0, w - 48.0);
        c.text(x, 80.0, "Reach each other from anywhere", 17.0, true, t.text);
        let mut y = 104.0;
        Self::paragraph(c, x, &mut y, cw, "Tailscale joins your computers into one private, encrypted network that works across home, work and mobile connections, without router settings. Sign every computer in to the same account (free for personal use; it is a service run by Tailscale Inc.).", t.text_dim);
        y += 10.0;
        let (words, dot) = match self.tailnet.state {
            State::Missing => ("Tailscale is not installed.", false),
            State::NoService => ("Tailscale's background service is not running.", false),
            State::SignedOut => ("Not signed in.", false),
            State::Off => ("Signed in, switched off.", false),
            State::On => ("Connected.", true),
        };
        c.fill_circle(x + 6.0, y + 12.0, 6.0, if dot { GREEN } else { t.wash(110) });
        c.text(x + 22.0, y + 17.0, words, 13.5, true, t.text);
        let (hit, label) = match self.tailnet.state {
            State::Missing => ("install:tailscale", "Install Tailscale…"),
            State::NoService => ("tailscale:service", "Turn it on…"),
            State::SignedOut => ("tailscale:signin", "Sign in…"),
            State::Off => ("tailscale:up", "Connect"),
            State::On => ("tailscale:down", "Disconnect"),
        };
        self.button(c, hit, Rect::new(x + 360.0, y - 3.0, 180.0, 32.0), label, self.tailnet.state != State::On);
        y += 44.0;
        if let Some(page) = self.sign_in_page.clone() {
            let shown = c.ellipsize(&page, 12.5, false, cw - 100.0);
            c.text(x, y + 16.0, &shown, 12.5, false, t.text);
            self.button(c, &format!("copy-text:{page}"), Rect::new(x + cw - 84.0, y, 84.0, 28.0), "Copy", false);
            y += 38.0;
        }
        if self.tailnet.state == State::On {
            let me = self.tailnet.me.clone();
            let r = Rect::new(x, y, cw.min(640.0), 46.0);
            c.fill_rrect(r, 10.0, t.wash(14));
            let address = c.ellipsize(me.address(), 13.5, true, r.w - 110.0);
            c.text(r.x + 14.0, r.y + 20.0, &address, 13.5, true, t.text);
            c.text(r.x + 14.0, r.y + 37.0, "This computer's name on your network: type it on the other one", 11.0, false, t.text_dim);
            self.button(c, &format!("copy-text:{}", me.address()), Rect::new(r.right() - 84.0, r.y + 8.0, 72.0, 30.0), "Copy", false);
            y += 54.0;
            self.button(c, "firewall:remote-desktop-tailscale", Rect::new(x, y, 320.0, 32.0), "Let your Tailscale computers through the firewall…", false);
            y += 44.0;
        }
        y += 10.0;
        self.message_lines(c, x, &mut y, cw);
        y += 10.0;
        if y > h - 120.0 {
            return;
        }
        c.text(x, y + 10.0, "Without Tailscale: straight over the internet", 14.0, true, t.text);
        y += 32.0;
        Self::paragraph(c, x, &mut y, cw, "Your router must forward these ports to this computer: TCP 47984, 47989, 48010 and UDP 47998–48000. Sunshine can ask the router to do it (UPnP). This lets anyone on the internet reach Sunshine, so use a strong password.", t.text_dim);
        y += 6.0;
        let on = self.upnp;
        let armed = self.armed.as_deref() == Some("upnp");
        self.switch(c, "upnp", x, y, on, if armed { "Press again to open this computer to the internet" } else { "Ask the router to open the ports (UPnP)" });
    }
    fn draw(&mut self, c: &mut Canvas) {
        let (w, h) = c.logical_size();
        self.hits.clear();
        let mut x = 14.0;
        for (hit, label, view) in [("view:control", "Control another computer", View::Control), ("view:share", "Share this computer", View::Share), ("view:anywhere", "Reach from anywhere", View::Anywhere)] {
            let bw = c.text_width(label, 12.5, true) + 30.0;
            let on = self.view == view;
            self.button(c, hit, Rect::new(x, 12.0, bw, 30.0), label, on);
            x += bw + 6.0;
        }
        match self.view {
            View::Control => self.draw_control(c, w, h),
            View::Share => self.draw_share(c, w, h),
            View::Anywhere => self.draw_anywhere(c, w, h),
        }
    }
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| Rect::new(h.1.x * self.zoom, h.1.y * self.zoom, h.1.w * self.zoom, h.1.h * self.zoom))
    }
    pub fn field_text(&self, i: usize) -> &str {
        self.fields[i].text()
    }
}

fn last_line(bytes: &[u8], otherwise: &str) -> String {
    String::from_utf8_lossy(bytes).lines().rev().map(str::trim).find(|l| !l.is_empty()).map_or_else(|| otherwise.to_string(), |l| l.chars().take(240).collect())
}
/// Tailscale's own sign-in address in a line of its output (no other address is ever opened).
pub fn sign_in_page(line: &str) -> Option<String> {
    let word = line.split_whitespace().find(|w| w.starts_with("https://login.tailscale.com/"))?;
    word.chars().all(|c| c.is_ascii_alphanumeric() || ":/._-?=&".contains(c)).then(|| word.to_string())
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-remote"
    }
    fn title(&self) -> String {
        self.streaming.as_ref().map_or_else(|| "Remote Desktop".into(), |n| format!("Remote Desktop: {n}"))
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
        self.mouse = (x / self.zoom, y / self.zoom);
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        let (x, y) = (x / self.zoom, y / self.zoom);
        self.mouse = (x, y);
        if button != Button::Left {
            return;
        }
        match self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone()) {
            Some(name) => {
                self.press_on(&name);
                if let Some(i) = name.strip_prefix("field:").and_then(|i| i.parse::<usize>().ok()).filter(|&i| i != PASSWORD) {
                    self.fields[i].point(x, y, mods.shift);
                }
            }
            None => self.focus = None,
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {}
    fn wheel(&mut self, _lines: f32, _sideways: f32, _mods: Mods) {}
    fn key(&mut self, key: Key, mods: Mods) {
        let Some(i) = self.focus else {
            if key == Key::Enter && self.view == View::Control {
                self.connect();
            }
            return;
        };
        let range = match self.view {
            View::Control => (NAME, BITRATE),
            View::Share => (USER, DEVICE),
            View::Anywhere => (i, i),
        };
        match key {
            Key::Escape => self.focus = None,
            Key::Tab => {
                let n = range.1 - range.0 + 1;
                self.focus = Some(range.0 + (i - range.0 + if mods.shift { n - 1 } else { 1 }) % n);
            }
            Key::Enter if self.view == View::Control => self.connect(),
            Key::Enter if i == PIN || i == DEVICE => self.press_on("accept"),
            // the password is only ever added to or taken from at its end, and never copied
            _ if i == PASSWORD => {
                if let Key::Char(ch) = key {
                    if !mods.ctrl && !mods.alt && !ch.is_control() {
                        let mut s = self.fields[i].text().to_string();
                        s.push(ch);
                        self.fields[i].set(&s);
                    } else if mods.ctrl && ch.eq_ignore_ascii_case(&'v') {
                        self.requests.push(Request::Paste);
                    } else if mods.ctrl && ch.eq_ignore_ascii_case(&'a') {
                        self.fields[i].set("");
                    }
                } else if key == Key::Backspace {
                    let mut s = self.fields[i].text().to_string();
                    s.pop();
                    self.fields[i].set(&s);
                }
            }
            _ => match self.fields[i].key(key, mods) {
                Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                Outcome::Paste => self.requests.push(Request::Paste),
                _ => {}
            },
        }
    }
    fn paste(&mut self, text: Option<String>) {
        let (Some(text), Some(i)) = (text, self.focus) else { return };
        if i == PASSWORD {
            let s = format!("{}{}", self.fields[i].text(), text.chars().filter(|c| !c.is_control()).collect::<String>());
            self.fields[i].set(&s);
        } else {
            self.fields[i].paste(&text);
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        (self.poll(), Duration::from_millis(80))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
