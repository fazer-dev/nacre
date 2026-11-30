//! A Wi-Fi chooser for the installers and the welcome screen: networks in reach, a password box, connect. It goes
//! through NetworkManager's `nmcli`; the password is given on standard input, never on a command line.
use crate::edit::{Key, Mods};
use crate::{Canvas, Rect, Tokens};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub ssid: String,
    pub signal: u8,
    pub secured: bool,
    pub active: bool,
}

/// "yes:ssid:70:WPA2" lines of `nmcli -t`, strongest first, one per name, the connected one on top.
pub fn parse(text: &str) -> Vec<Network> {
    let mut out: Vec<Network> = vec![];
    for line in text.lines() {
        let mut f = vec![String::new()];
        let mut escaped = false;
        for ch in line.chars() {
            match ch {
                _ if escaped => {
                    f.last_mut().expect("one").push(ch);
                    escaped = false;
                }
                '\\' => escaped = true,
                ':' => f.push(String::new()),
                _ => f.last_mut().expect("one").push(ch),
            }
        }
        if f.len() < 4 || f[1].is_empty() || f[1].starts_with('-') || f[1].chars().any(char::is_control) {
            continue;
        }
        let n = Network { active: f[0] == "yes", ssid: f[1].clone(), signal: f[2].parse().unwrap_or(0), secured: !f[3].is_empty() && f[3] != "--" };
        match out.iter_mut().find(|o| o.ssid == n.ssid) {
            Some(o) => {
                o.active |= n.active;
                o.signal = o.signal.max(n.signal);
            }
            None => out.push(n),
        }
    }
    out.sort_by_key(|n| (!n.active, 255 - n.signal));
    out
}

struct State {
    nets: Vec<Network>,
    online: bool,
}
enum Msg {
    State(State),
    Connected(Result<(), String>),
}

pub struct Wifi {
    /// Tests: a folder holding a stand-in `nmcli`.
    dir: Option<PathBuf>,
    pub networks: Vec<Network>,
    /// None until the first look is done. True with any working connection (a cable counts).
    pub online: Option<bool>,
    pub selected: Option<String>,
    pub password: String,
    pub message: String,
    pub busy: bool,
    waiting: Vec<Receiver<Msg>>,
    looked: Option<Instant>,
    scroll: usize,
    hits: Vec<(String, Rect)>,
}

impl Default for Wifi {
    fn default() -> Self {
        // stand-in sessions never ask the computer's own network
        let fake = std::env::var("GLASS_SERVICES").is_ok_and(|v| v == "fake");
        let dir = std::env::var_os("GLASS_NMCLI_DIR").map(PathBuf::from).or_else(|| fake.then(|| PathBuf::from("/nonexistent")));
        Wifi { dir, networks: vec![], online: None, selected: None, password: String::new(), message: String::new(), busy: false, waiting: vec![], looked: None, scroll: 0, hits: vec![] }
    }
}

fn nmcli(dir: &Option<PathBuf>, args: &[&str], input: Option<&str>) -> Result<String, String> {
    let program = dir.as_ref().map_or_else(|| PathBuf::from("nmcli"), |d| d.join("nmcli"));
    let mut child = Command::new(program).args(["--wait", "30"]).args(args).env("LC_ALL", "C").stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("nmcli: {e}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let _ = stdin.write_all(text.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("It did not connect").trim_start_matches("Error: ").chars().take(160).collect())
    }
}

impl Wifi {
    fn background(&mut self, work: impl FnOnce(Option<PathBuf>) -> Msg + Send + 'static) {
        let (tx, rx) = channel();
        let dir = self.dir.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work(dir));
        });
        self.waiting.push(rx);
    }
    pub fn refresh(&mut self) {
        self.looked = Some(Instant::now());
        self.background(|dir| {
            let nets = nmcli(&dir, &["-t", "-f", "ACTIVE,SSID,SIGNAL,SECURITY", "device", "wifi", "list"], None).map(|t| parse(&t)).unwrap_or_default();
            let online = nmcli(&dir, &["-t", "-f", "STATE", "general"], None).is_ok_and(|t| t.trim().starts_with("connected"));
            Msg::State(State { nets, online })
        });
    }
    pub fn poll(&mut self) -> bool {
        if self.looked.is_none_or(|t| t.elapsed().as_secs() >= 8) && self.waiting.is_empty() {
            self.refresh();
        }
        let mut got = vec![];
        self.waiting.retain(|rx| match rx.try_recv() {
            Ok(m) => {
                got.push(m);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        let changed = !got.is_empty();
        for m in got {
            match m {
                Msg::State(s) => (self.networks, self.online) = (s.nets, Some(s.online)),
                Msg::Connected(r) => {
                    self.busy = false;
                    match r {
                        Ok(()) => {
                            self.message = "Connected.".into();
                            self.selected = None;
                        }
                        Err(e) => self.message = e,
                    }
                    self.refresh();
                }
            }
        }
        changed
    }
    pub fn connect(&mut self) {
        let Some(n) = self.selected.as_ref().and_then(|s| self.networks.iter().find(|n| &n.ssid == s)).cloned() else { return };
        if self.busy {
            return;
        }
        (self.busy, self.message) = (true, format!("Connecting to {}…", n.ssid));
        let password = std::mem::take(&mut self.password);
        self.background(move |dir| {
            let r = if password.is_empty() {
                nmcli(&dir, &["device", "wifi", "connect", &n.ssid], None)
            } else {
                nmcli(&dir, &["--ask", "device", "wifi", "connect", &n.ssid], Some(&format!("{password}\n")))
            };
            Msg::Connected(r.map(drop))
        });
    }
    /// A key for the password box. True if it was used.
    pub fn key(&mut self, key: Key, m: Mods) -> bool {
        if self.selected.is_none() {
            return false;
        }
        match key {
            Key::Char(c) if !m.ctrl && !m.alt && !c.is_control() && self.password.len() < 128 => self.password.push(c),
            Key::Backspace => drop(self.password.pop()),
            Key::Enter => self.connect(),
            _ => return false,
        }
        true
    }
    pub fn paste(&mut self, text: &str) {
        if self.selected.is_some() {
            self.password.extend(text.chars().filter(|c| !c.is_control()).take(128));
        }
    }
    pub fn scroll_by(&mut self, lines: f32) {
        self.scroll = (self.scroll as f32 + lines.signum()).max(0.0) as usize;
    }
    /// A press at a point of what was drawn. True if it was on this chooser.
    pub fn press(&mut self, x: f32, y: f32) -> bool {
        let Some(hit) = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone()) else { return false };
        match hit.as_str() {
            "connect" => self.connect(),
            "again" => {
                self.message.clear();
                self.refresh();
            }
            ssid => {
                let ssid = ssid.trim_start_matches("net:").to_string();
                if self.selected.as_ref() != Some(&ssid) {
                    self.password.clear();
                    self.message.clear();
                }
                self.selected = Some(ssid);
            }
        }
        true
    }
    /// Where a control was drawn (`net:NAME`, `connect`, `again`).
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().find(|h| h.0 == name).map(|h| h.1)
    }
    /// Draw into `r` (at least 260 high).
    pub fn draw(&mut self, c: &mut Canvas, t: &Tokens, r: Rect) {
        self.hits.clear();
        let words = match self.online {
            None => "Looking for networks…",
            Some(true) => "This computer is online.",
            Some(false) => "Not online yet. Choose a network, or plug in a cable.",
        };
        c.text(r.x, r.y + 14.0, words, 13.5, true, t.text);
        let again = Rect::new(r.right() - 90.0, r.y - 4.0, 90.0, 28.0);
        c.cursor_area(again, "pointer");
        c.fill_rrect(again, 8.0, t.control_fill);
        c.text(again.x + 24.0, again.y + 19.0, "Rescan", 12.5, true, t.text);
        self.hits.push(("again".into(), again));
        let top = r.y + 34.0;
        let room = (((r.bottom() - top - 86.0) / 40.0) as usize).max(1);
        self.scroll = self.scroll.min(self.networks.len().saturating_sub(room));
        for (row, n) in self.networks.iter().skip(self.scroll).take(room).enumerate() {
            let rr = Rect::new(r.x, top + row as f32 * 40.0, r.w, 36.0);
            let on = self.selected.as_ref() == Some(&n.ssid);
            c.cursor_area(rr, "pointer");
            c.fill_rrect(rr, 9.0, if on { [t.accent[0], t.accent[1], t.accent[2], 80] } else { t.wash(16) });
            for k in 0..4u8 {
                let h = 4.0 + k as f32 * 3.0;
                c.fill_rrect(Rect::new(rr.x + 12.0 + k as f32 * 5.0, rr.y + 26.0 - h, 3.5, h), 1.0, if n.signal > k * 25 { t.text } else { t.wash(60) });
            }
            let name = c.ellipsize(&n.ssid, 13.5, n.active, rr.w - 200.0);
            c.text(rr.x + 44.0, rr.y + 23.0, &name, 13.5, n.active, t.text);
            let tag = if n.active { "Connected" } else if n.secured { "Password" } else { "Open" };
            let w = c.text_width(tag, 11.5, false);
            c.text(rr.right() - w - 12.0, rr.y + 22.0, tag, 11.5, false, if n.active { t.accent } else { t.text_dim });
            self.hits.push((format!("net:{}", n.ssid), rr));
        }
        let y = r.bottom() - 44.0;
        if let Some(sel) = self.selected.clone() {
            let secured = self.networks.iter().any(|n| n.ssid == sel && n.secured);
            if secured {
                let f = Rect::new(r.x, y, r.w - 130.0, 34.0);
                c.fill_rrect(f, 9.0, t.wash(24));
                c.stroke_rrect(f.inset(0.5), 9.0, 1.5, t.accent);
                if self.password.is_empty() {
                    c.text(f.x + 12.0, f.y + 22.0, "Type the password", 13.0, false, t.text_dim);
                } else {
                    for k in 0..self.password.chars().count().min(((f.w - 24.0) / 10.0) as usize) {
                        c.fill_circle(f.x + 16.0 + k as f32 * 10.0, f.y + 17.0, 3.0, t.text);
                    }
                }
            }
            let b = Rect::new(r.right() - 120.0, y, 120.0, 34.0);
            c.cursor_area(b, "pointer");
            c.fill_rrect(b, 9.0, t.accent);
            let label = if self.busy { "Wait…" } else { "Connect" };
            let w = c.text_width(label, 13.0, true);
            c.text(b.x + (b.w - w) / 2.0, b.y + 22.0, label, 13.0, true, t.accent_text);
            self.hits.push(("connect".into(), b));
        }
        if !self.message.is_empty() {
            let m = c.ellipsize(&self.message, 12.0, false, r.w);
            c.text(r.x, y - 8.0, &m, 12.0, false, t.text_dim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn networks_are_read_once_each_with_the_connected_one_first() {
        let n = parse("no:Cafe\\: free:40:\nyes:Home:30:WPA2\nno:Home:90:WPA2\nno::10:\nno:-x:5:\n");
        assert_eq!(n.iter().map(|n| (n.ssid.as_str(), n.signal, n.secured, n.active)).collect::<Vec<_>>(), [("Home", 90, true, true), ("Cafe: free", 40, false, false)]);
    }
}
