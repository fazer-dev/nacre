//! Settings > Wi-Fi & Network beyond the list of networks: connection details and how each is set up (addresses, DNS,
//! metering, private hardware address), saved and hidden networks, VPNs, a hotspot, airplane mode and a connection
//! check. Everything goes through NetworkManager's `nmcli`, which asks for permission itself where it must.
use super::settings_ui::row_h;
use super::*;
use crate::services::split_terse;
use glass_ui::tailnet::{self, Tailnet};
use std::io::Write;
use std::net::IpAddr;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

/// The name of the hotspot this page makes.
pub const HOTSPOT: &str = "Nacre Hotspot";
/// (name, IPv4 servers, IPv6 servers); the first is "what the network says".
pub const DNS: [(&str, &str, &str); 4] = [
    ("Automatic", "", ""),
    ("Cloudflare", "1.1.1.1 1.0.0.1", "2606:4700:4700::1111 2606:4700:4700::1001"),
    ("Quad9", "9.9.9.9 149.112.112.112", "2620:fe::fe 2620:fe::9"),
    ("Google", "8.8.8.8 8.8.4.4", "2001:4860:4860::8888 2001:4860:4860::8844"),
];
const CUSTOM: usize = DNS.len();

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub name: String,
    pub kind: String,
    pub state: String,
    pub connection: String,
    pub mac: String,
    pub ip4: Vec<String>,
    pub gateway: String,
    pub dns: Vec<String>,
    pub ip6: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conn {
    pub name: String,
    pub uuid: String,
    pub kind: String,
    pub active: bool,
}
impl Conn {
    pub fn is_vpn(&self) -> bool {
        matches!(self.kind.as_str(), "vpn" | "wireguard")
    }
    /// A network worth listing among the saved ones.
    fn is_network(&self) -> bool {
        matches!(self.kind.as_str(), "802-11-wireless" | "802-3-ethernet" | "gsm")
    }
    fn kind_words(&self) -> &str {
        match self.kind.as_str() {
            "802-11-wireless" => "Wi-Fi",
            "802-3-ethernet" => "Wired",
            "gsm" => "Mobile",
            "wireguard" => "WireGuard",
            "vpn" => "VPN",
            other => other,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub devices: Vec<Device>,
    pub connections: Vec<Conn>,
    /// Every radio is off.
    pub airplane: bool,
    pub tailnet: Tailnet,
}

/// How a connection is set up, being changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub uuid: String,
    pub name: String,
    pub wifi: bool,
    pub active: bool,
    pub manual: bool,
    pub address: String,
    pub router: String,
    /// Index into `DNS`, or one past it for your own.
    pub dns: usize,
    pub own_dns: String,
    pub auto: bool,
    pub metered: bool,
    pub private_address: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NetField {
    Address,
    Router,
    Dns,
    HiddenName,
    HiddenPassword,
    Hotspot,
    Import,
}

enum Msg {
    Info(Info),
    Edit(Result<Edit, String>),
    Done(Result<String, String>),
    Checked(Vec<(String, bool)>),
}

#[derive(Default)]
pub struct Net {
    /// Only real sessions (and tests with stand-ins) may touch the network.
    pub enabled: bool,
    /// Tests: a folder of stand-in programs.
    pub dir: Option<std::path::PathBuf>,
    pub info: Option<Info>,
    pub edit: Option<Edit>,
    pub message: Option<(String, bool)>,
    pub checks: Option<Vec<(String, bool)>>,
    pub busy: bool,
    pub hidden_name: String,
    pub hidden_password: String,
    pub hotspot_name: String,
    pub import_path: String,
    pub focus: Option<NetField>,
    armed: Option<String>,
    looking: bool,
    looked: Option<Instant>,
    waiting: Vec<Receiver<Msg>>,
}

#[derive(Clone)]
struct Run(Option<std::path::PathBuf>);
impl Run {
    fn output(&self, program: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let path = self.0.as_ref().map_or_else(|| program.into(), |d| d.join(program));
        let mut child = Command::new(path).args(args).env("LC_ALL", "C").stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{program}: {e}"))?;
        if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
            let _ = stdin.write_all(text.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            let said = String::from_utf8_lossy(&out.stderr);
            Err(said.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("It did not work.").trim_start_matches("Error: ").chars().take(200).collect())
        }
    }
    fn nmcli(&self, args: &[&str]) -> Result<String, String> {
        // nmcli's own waiting is bounded, so a page never hangs on it
        let mut all = vec!["--wait", "30"];
        all.extend(args);
        self.output("nmcli", &all, None)
    }
}

/// "KEY[1]:value" lines of `nmcli -t … show`.
fn pairs(text: &str) -> impl Iterator<Item = (String, String)> + '_ {
    text.lines().filter_map(|l| {
        let mut parts = split_terse(l);
        if parts.len() < 2 {
            return None;
        }
        let key = parts.remove(0);
        Some((key.split('[').next().unwrap_or("").to_string(), parts.join(":")))
    })
}
pub fn parse_devices(text: &str) -> Vec<Device> {
    text.lines().filter_map(|l| {
        let p = split_terse(l);
        (p.len() >= 4 && !matches!(p[1].as_str(), "loopback" | "wifi-p2p" | "bridge" | "tun")).then(|| Device { name: p[0].clone(), kind: p[1].clone(), state: p[2].clone(), connection: p[3].clone(), ..Default::default() })
    }).collect()
}
fn detail(d: &mut Device, text: &str) {
    for (k, v) in pairs(text) {
        if v.is_empty() || v == "--" {
            continue;
        }
        match k.as_str() {
            "GENERAL.HWADDR" => d.mac = v,
            "IP4.ADDRESS" => d.ip4.push(v),
            "IP4.GATEWAY" => d.gateway = v,
            "IP4.DNS" => d.dns.push(v),
            "IP6.DNS" => d.dns.push(v),
            "IP6.ADDRESS" if !v.starts_with("fe80") => d.ip6.push(v),
            _ => {}
        }
    }
}
pub fn parse_connections(text: &str) -> Vec<Conn> {
    let mut v: Vec<Conn> = text.lines().filter_map(|l| {
        let p = split_terse(l);
        (p.len() >= 4 && p[2] != "loopback").then(|| Conn { name: p[0].clone(), uuid: p[1].clone(), kind: p[2].clone(), active: p[3] == "yes" })
    }).collect();
    v.sort_by_key(|c| (!c.active, c.name.to_lowercase()));
    v
}
pub fn parse_edit(base: Edit, text: &str) -> Edit {
    let mut e = Edit { auto: true, ..base };
    let (mut servers, mut ignore) = (String::new(), false);
    for (k, v) in pairs(text) {
        let v = if v == "--" { String::new() } else { v };
        match k.as_str() {
            "ipv4.method" => e.manual = v == "manual",
            "ipv4.addresses" => e.address = v.split(',').next().unwrap_or("").trim().to_string(),
            "ipv4.gateway" => e.router = v,
            "ipv4.dns" => servers = v.replace(',', " "),
            "ipv4.ignore-auto-dns" => ignore = v == "yes",
            "connection.autoconnect" => e.auto = v != "no",
            "connection.metered" => e.metered = v == "yes",
            "802-11-wireless.cloned-mac-address" => e.private_address = matches!(v.as_str(), "random" | "stable"),
            _ => {}
        }
    }
    let servers = servers.split_whitespace().collect::<Vec<_>>().join(" ");
    e.dns = if servers.is_empty() && !ignore { 0 } else { DNS.iter().position(|d| d.1 == servers && !servers.is_empty()).unwrap_or(CUSTOM) };
    if e.dns == CUSTOM {
        e.own_dns = servers;
    }
    e
}
/// The `nmcli connection modify` words for what was chosen.
pub fn modify_args(e: &Edit) -> Result<Vec<String>, String> {
    let yes = |b: bool| if b { "yes" } else { "no" }.to_string();
    let mut a: Vec<String> = vec!["connection".into(), "modify".into(), "uuid".into(), e.uuid.clone()];
    let mut set = |k: &str, v: String| a.extend([k.to_string(), v]);
    if e.manual {
        let address = e.address.trim();
        let ok = address.split_once('/').is_some_and(|(ip, bits)| ip.parse::<std::net::Ipv4Addr>().is_ok() && bits.parse::<u8>().is_ok_and(|b| (1..=32).contains(&b)));
        if !ok {
            return Err("Write the address with its size, such as 192.168.1.50/24.".into());
        }
        let router = e.router.trim();
        if !router.is_empty() && router.parse::<std::net::Ipv4Addr>().is_err() {
            return Err("The router is an address such as 192.168.1.1.".into());
        }
        set("ipv4.method", "manual".into());
        set("ipv4.addresses", address.into());
        set("ipv4.gateway", router.into());
    } else {
        set("ipv4.method", "auto".into());
        set("ipv4.addresses", String::new());
        set("ipv4.gateway", String::new());
    }
    let (v4, v6) = if e.dns == CUSTOM {
        let (mut v4, mut v6) = (vec![], vec![]);
        for word in e.own_dns.split([' ', ',']).filter(|w| !w.is_empty()) {
            match word.parse::<IpAddr>() {
                Ok(IpAddr::V4(ip)) => v4.push(ip.to_string()),
                Ok(IpAddr::V6(ip)) => v6.push(ip.to_string()),
                Err(_) => return Err(format!("{word} is not a server address.")),
            }
        }
        if v4.is_empty() && v6.is_empty() {
            return Err("Type at least one DNS server address.".into());
        }
        (v4.join(" "), v6.join(" "))
    } else {
        let d = DNS[e.dns.min(DNS.len() - 1)];
        (d.1.to_string(), d.2.to_string())
    };
    // the router's servers are ignored on both protocols, or lookups would still go to them
    let own = e.dns != 0;
    set("ipv4.dns", v4);
    set("ipv4.ignore-auto-dns", yes(own));
    set("ipv6.dns", v6);
    set("ipv6.ignore-auto-dns", yes(own));
    set("connection.autoconnect", yes(e.auto));
    set("connection.metered", if e.metered { "yes" } else { "unknown" }.into());
    if e.wifi {
        set("802-11-wireless.cloned-mac-address", if e.private_address { "random" } else { "" }.into());
    }
    Ok(a)
}

fn read_info(run: &Run) -> Info {
    let mut devices = run.nmcli(&["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device", "status"]).map(|t| parse_devices(&t)).unwrap_or_default();
    for d in devices.iter_mut().filter(|d| d.state.starts_with("connected")).take(8) {
        if let Ok(t) = run.nmcli(&["-t", "-f", "GENERAL.HWADDR,IP4.ADDRESS,IP4.GATEWAY,IP4.DNS,IP6.ADDRESS,IP6.DNS", "device", "show", &d.name]) {
            detail(d, &t);
        }
    }
    let connections = run.nmcli(&["-t", "-f", "NAME,UUID,TYPE,ACTIVE", "connection", "show"]).map(|t| parse_connections(&t)).unwrap_or_default();
    let airplane = run.nmcli(&["-t", "-f", "WIFI,WWAN", "radio"]).is_ok_and(|t| t.trim().split(':').all(|w| w == "disabled"));
    let tailscale = run.0.as_ref().map_or_else(|| "tailscale".to_string(), |d| d.join("tailscale").display().to_string());
    Info { devices, connections, airplane, tailnet: tailnet::read(&tailscale) }
}

impl Desktop {
    fn net_run(&self) -> Run {
        Run(self.net.dir.clone())
    }
    fn net_background(&mut self, work: impl FnOnce(&Run) -> Msg + Send + 'static) {
        if !self.net.enabled {
            return;
        }
        let run = self.net_run();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(work(&run));
        });
        self.net.waiting.push(rx);
    }
    /// Read the network's state again, unless that is already under way.
    pub fn net_refresh(&mut self) {
        if self.net.looking || !self.net.enabled {
            return;
        }
        self.net.looking = true;
        self.net.looked = Some(Instant::now());
        self.net_background(|run| Msg::Info(read_info(run)));
    }
    /// Run `nmcli` with these words; `done` is said when it works.
    fn net_do(&mut self, args: Vec<String>, input: Option<String>, then: Vec<Vec<String>>, done: &str) {
        if self.net.busy || !self.net.enabled {
            return;
        }
        self.net.busy = true;
        self.net.message = Some(("Working…".into(), false));
        let done = done.to_string();
        self.net_background(move |run| {
            let words: Vec<&str> = args.iter().map(String::as_str).collect();
            let mut all = vec!["--wait", "30"];
            all.extend(&words);
            let mut result = run.output("nmcli", &all, input.as_deref());
            for next in then {
                if result.is_err() {
                    break;
                }
                result = run.nmcli(&next.iter().map(String::as_str).collect::<Vec<_>>());
            }
            Msg::Done(result.map(|_| done))
        });
    }
    pub(super) fn poll_net(&mut self) {
        if self.net.waiting.is_empty() {
            return;
        }
        let mut got = vec![];
        self.net.waiting.retain(|rx| match rx.try_recv() {
            Ok(m) => {
                got.push(m);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for m in got {
            match m {
                Msg::Info(i) => {
                    self.net.looking = false;
                    self.net.info = Some(i);
                }
                Msg::Edit(Ok(e)) => {
                    self.net.busy = false;
                    self.net.message = None;
                    self.net.edit = Some(e);
                }
                Msg::Edit(Err(e)) => {
                    self.net.busy = false;
                    self.net.message = Some((e, true));
                }
                Msg::Done(r) => {
                    self.net.busy = false;
                    self.net.message = Some(match r {
                        Ok(m) => (m, false),
                        Err(e) => (e, true),
                    });
                    self.net.looking = false;
                    self.net_refresh();
                }
                Msg::Checked(c) => {
                    self.net.busy = false;
                    self.net.message = None;
                    self.net.checks = Some(c);
                }
            }
        }
        self.settings_busy = true;
    }
    pub fn net_open(&mut self, uuid: &str) {
        let Some(c) = self.net.info.as_ref().and_then(|i| i.connections.iter().find(|c| c.uuid == uuid)).cloned() else { return };
        self.net.busy = true;
        let base = Edit { uuid: c.uuid.clone(), name: c.name.clone(), wifi: c.kind == "802-11-wireless", active: c.active, ..Default::default() };
        self.net_background(move |run| {
            let mut fields = "ipv4.method,ipv4.addresses,ipv4.gateway,ipv4.dns,ipv4.ignore-auto-dns,connection.autoconnect,connection.metered".to_string();
            if base.wifi {
                fields.push_str(",802-11-wireless.cloned-mac-address");
            }
            Msg::Edit(run.nmcli(&["-t", "-f", &fields, "connection", "show", "uuid", &base.uuid]).map(|t| parse_edit(base, &t)))
        });
    }
    pub fn net_apply(&mut self) {
        let Some(e) = self.net.edit.clone() else { return };
        match modify_args(&e) {
            Ok(args) => {
                // a connection in use takes the change by being brought up again
                let then = if e.active { vec![vec!["connection".into(), "up".into(), "uuid".into(), e.uuid.clone()]] } else { vec![] };
                self.net_do(args, None, then, &format!("{} is changed.", e.name));
            }
            Err(m) => self.net.message = Some((m, true)),
        }
    }
    pub fn net_check(&mut self) {
        if self.net.busy {
            return;
        }
        self.net.busy = true;
        self.net.checks = None;
        let router = self.net.info.as_ref().and_then(|i| i.devices.iter().find_map(|d| Some(d.gateway.clone()).filter(|g| g.parse::<IpAddr>().is_ok())));
        self.net_background(move |run| {
            let mut c = vec![];
            match &router {
                Some(g) => {
                    let ok = run.output("ping", &["-n", "-c", "1", "-W", "2", g], None).is_ok();
                    c.push((if ok { format!("The router ({g}) answers") } else { format!("The router ({g}) does not answer") }, ok));
                }
                None => c.push(("No router: this computer is not connected to a network".into(), false)),
            }
            let ok = run.output("getent", &["ahosts", "archlinux.org"], None).is_ok();
            c.push((if ok { "Names are looked up (DNS)" } else { "Names cannot be looked up: try another DNS server" }.into(), ok));
            let net = run.nmcli(&["networking", "connectivity", "check"]).map(|t| t.trim().to_string()).unwrap_or_default();
            let (words, ok) = match net.as_str() {
                "full" => ("The internet is reachable", true),
                "portal" => ("A sign-in page stands in the way: open a web page", false),
                "limited" => ("A network, but no way to the internet", false),
                "none" => ("Not connected", false),
                _ => ("The internet could not be checked", false),
            };
            c.push((words.into(), ok));
            Msg::Checked(c)
        });
    }
    fn net_hotspot(&mut self, start: bool) {
        if !start {
            return self.net_do(vec!["connection".into(), "down".into(), HOTSPOT.into()], None, vec![], "The hotspot is off.");
        }
        let Some(wifi) = self.net.info.as_ref().and_then(|i| i.devices.iter().find(|d| d.kind == "wifi")).map(|d| d.name.clone()) else {
            return self.net.message = Some(("A hotspot needs a Wi-Fi adapter.".into(), true));
        };
        let name = if self.net.hotspot_name.trim().is_empty() { "Nacre".to_string() } else { self.net.hotspot_name.trim().to_string() };
        if name.len() > 32 || name.starts_with('-') {
            return self.net.message = Some(("A network name is up to 32 characters.".into(), true));
        }
        if self.net.busy {
            return;
        }
        self.net.busy = true;
        self.net.message = Some(("Starting the hotspot…".into(), false));
        self.net_background(move |run| {
            // NetworkManager makes the password, so none is typed or put on a command line
            let started = run.nmcli(&["device", "wifi", "hotspot", "ifname", &wifi, "con-name", HOTSPOT, "ssid", &name]);
            Msg::Done(started.map(|_| {
                let password = run.nmcli(&["-s", "-g", "802-11-wireless-security.psk", "connection", "show", HOTSPOT]).map(|p| p.trim().to_string()).unwrap_or_default();
                if password.is_empty() { format!("Hotspot \"{name}\" is on.") } else { format!("Hotspot \"{name}\" is on. Password: {password}") }
            }))
        });
    }

    // ------------------------------------------------------------------ drawing
    /// A row with a text box. Typing goes to it after it is pressed.
    fn net_text(&mut self, c: &mut Canvas, label: &str, which: NetField, value: &mut String, hint: &str) {
        let t = self.tokens.clone();
        let w = (self.sp.w * 0.55).min(300.0);
        let r = self.row_beside(c, label, "", row_h(), w);
        let f = Rect::new(r.right() - 16.0 - w, r.y + (r.h - 32.0) / 2.0, w, 32.0);
        let id = self.nid();
        self.ui.ids.push(id);
        self.reg(&format!("net field:{label}"), f);
        if self.ui.clicked {
            if self.ui.hover(f) {
                self.net.focus = Some(which);
                self.net_input = false;
            } else if self.net.focus == Some(which) {
                self.net.focus = None;
            }
        }
        if self.ui.focus == Some(id) {
            self.net.focus = Some(which);
        }
        let on = self.net.focus == Some(which);
        if on {
            value.extend(self.ui.typed.chars().filter(|ch| !ch.is_control()));
            if self.ui.backspace {
                value.pop();
            }
            while value.len() > 200 {
                value.pop();
            }
            self.settings_busy = true;
        }
        c.fill_rrect(f, 10.0, t.wash(30));
        c.stroke_rrect(f.inset(0.5), 10.0, 1.0, if on { t.accent } else { t.wash(50) });
        let secret = which == NetField::HiddenPassword;
        let shown = if secret { "•".repeat(value.chars().count().min(28)) } else { value.clone() };
        if shown.is_empty() && !on {
            let hint = c.ellipsize(hint, 13.0, false, f.w - 24.0);
            c.text(f.x + 12.0, f.y + 21.0, &hint, 13.0, false, t.text_dim);
        } else {
            // the end of a long entry stays in sight
            let mut from = 0;
            while c.text_width(&shown[from..], 13.5, false) > f.w - 28.0 {
                from += shown[from..].chars().next().map_or(1, char::len_utf8);
            }
            let tw = c.text(f.x + 12.0, f.y + 21.0, &shown[from..], 13.5, false, t.text);
            if on {
                c.fill_rrect(Rect::new(f.x + 14.0 + tw, f.y + 7.0, 2.0, 18.0), 1.0, t.accent);
            }
        }
    }
    /// A row with up to two buttons; returns which was pressed.
    fn net_row(&mut self, c: &mut Canvas, key: &str, label: &str, sub: &str, buttons: &[(&str, bool)]) -> Option<usize> {
        let t = self.tokens.clone();
        let widths: Vec<f32> = buttons.iter().map(|b| (c.text_width(b.0, 14.0, true) + 24.0).max(92.0)).collect();
        let total: f32 = widths.iter().sum::<f32>() + 8.0 * (buttons.len().saturating_sub(1)) as f32;
        let r = self.row_beside(c, label, sub, row_h(), total);
        let mut x = r.right() - 16.0 - total;
        let mut out = None;
        for (k, ((words, primary), w)) in buttons.iter().zip(widths).enumerate() {
            let id = self.nid();
            let b = Rect::new(x, r.y + (r.h - 30.0) / 2.0, w, 30.0);
            x += w + 8.0;
            let name = format!("{key}:{k}");
            self.reg(&name, b);
            let words = if self.net.armed.as_deref() == Some(name.as_str()) { "Sure?" } else { words };
            if self.ui.button(c, &t, id, b, words, *primary) {
                out = Some(k);
            }
        }
        out
    }
    fn net_message(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        if let Some((m, bad)) = self.net.message.clone() {
            let lines = glass_ui::field::wrap(&m, self.sp.w - 8.0, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 12.5, false));
            for (a, b) in lines {
                c.text(self.sp.x + 4.0, self.sp.y + 12.0, &m[a..b], 12.5, false, if bad { t.danger } else { t.text });
                self.sp.y += 18.0;
            }
            self.sp.y += 10.0;
        }
    }
    /// Keeps what a network page shows fresh. False: this session may not touch the network.
    fn net_page_start(&mut self, c: &mut Canvas) -> bool {
        if !self.net.enabled {
            self.card(c, row_h());
            self.row_info(c, "Network", "Not available in this session");
            return false;
        }
        if self.net.looked.is_none_or(|t| t.elapsed().as_secs() >= 10) {
            self.net_refresh();
        }
        if self.net.info.is_none() {
            self.card(c, row_h());
            self.row_info(c, "Network", "Reading…");
            self.settings_busy = true;
            return false;
        }
        true
    }
    /// Under the list of Wi-Fi networks: airplane mode, the hotspot and the connection check.
    pub(super) fn network_extras(&mut self, c: &mut Canvas) {
        if !self.net.enabled || !self.net_page_start(c) {
            return;
        }
        let info = self.net.info.clone().unwrap_or_default();
        self.caption(c, "More");
        let hot = info.connections.iter().any(|x| x.name == HOTSPOT && x.active);
        let wifi = info.devices.iter().any(|d| d.kind == "wifi");
        self.card(c, row_h() * if wifi { 4.0 } else { 2.0 });
        let on = self.row_toggle(c, "Airplane mode", "Switches every radio off", info.airplane);
        if on != info.airplane {
            self.net_do(vec!["radio".into(), "all".into(), if on { "off" } else { "on" }.into()], None, vec![], if on { "Airplane mode is on." } else { "Airplane mode is off." });
        }
        if wifi {
            let mut name = std::mem::take(&mut self.net.hotspot_name);
            self.net_text(c, "Hotspot name", NetField::Hotspot, &mut name, "Nacre");
            self.net.hotspot_name = name;
            let sub = if hot { "On: other devices can join and use this connection" } else { "Turns Wi-Fi into a network others can join" };
            if self.net_row(c, "hotspot", "Hotspot", sub, &[(if hot { "Stop" } else { "Start" }, !hot)]).is_some() {
                self.net_hotspot(!hot);
            }
        }
        if self.net_row(c, "check", "Connection check", "Tries the router, name lookup and the internet", &[("Check", false)]).is_some() {
            self.net_check();
        }
        if let Some(checks) = self.net.checks.clone() {
            self.card(c, (row_h() - 6.0) * checks.len() as f32);
            for (words, ok) in checks {
                self.row_info(c, &words, if ok { "✓" } else { "✗" });
            }
        }
        self.net_message(c);
    }
    pub(super) fn page_net_details(&mut self, c: &mut Canvas) {
        if !self.net_page_start(c) {
            return;
        }
        let info = self.net.info.clone().unwrap_or_default();
        self.net_message(c);
        if let Some(mut e) = self.net.edit.clone() {
            self.caption(c, &format!("Change {}", e.name));
            let rows = 4 + if e.manual { 2 } else { 0 } + usize::from(e.dns == CUSTOM) + usize::from(e.wifi);
            self.card(c, row_h() * rows as f32);
            if let Some(k) = self.row_segmented(c, "Address", "", &["Automatic", "Manual"], usize::from(e.manual)) {
                e.manual = k == 1;
            }
            if e.manual {
                self.net_text(c, "This computer", NetField::Address, &mut e.address, "192.168.1.50/24");
                self.net_text(c, "Router", NetField::Router, &mut e.router, "192.168.1.1");
            }
            let mut names: Vec<String> = DNS.iter().map(|d| d.0.to_string()).collect();
            names.push("My own".into());
            if let Some(k) = self.row_dropdown(c, "DNS servers", "Who looks up web addresses", names, e.dns) {
                e.dns = k;
            }
            if e.dns == CUSTOM {
                self.net_text(c, "My DNS servers", NetField::Dns, &mut e.own_dns, "9.9.9.9 2620:fe::fe");
            }
            e.auto = self.row_toggle(c, "Connect automatically", "When it is in reach", e.auto);
            e.metered = self.row_toggle(c, "Metered", "Programs that care download less", e.metered);
            if e.wifi {
                e.private_address = self.row_toggle(c, "Private hardware address", "A different one each time you connect", e.private_address);
            }
            self.net.edit = Some(e);
            self.card(c, row_h());
            match self.net_row(c, "edit", "Apply", "The administrator password may be asked for", &[("Cancel", false), ("Apply", true)]) {
                Some(0) => self.net.edit = None,
                Some(_) => self.net_apply(),
                None => {}
            }
            return;
        }
        let connected: Vec<&Device> = info.devices.iter().filter(|d| d.state.starts_with("connected")).collect();
        if connected.is_empty() {
            self.card(c, row_h());
            self.row_info(c, "Connections", "Not connected");
        }
        for d in connected {
            self.caption(c, &format!("{} ({})", d.connection, match d.kind.as_str() {
                "wifi" => "Wi-Fi",
                "ethernet" => "Wired",
                "wireguard" => "WireGuard",
                other => other,
            }));
            let rows: Vec<(&str, String)> = [("IPv4 address", d.ip4.join(", ")), ("Router", d.gateway.clone()), ("DNS", d.dns.join(", ")), ("IPv6 address", d.ip6.first().cloned().unwrap_or_default()), ("Hardware address", d.mac.clone()), ("Interface", d.name.clone())].into_iter().filter(|r| !r.1.is_empty()).collect();
            self.card(c, (row_h() - 6.0) * rows.len() as f32 + row_h());
            for (label, value) in &rows {
                self.row_info(c, label, value);
            }
            let uuid = info.connections.iter().find(|x| x.active && x.name == d.connection).map(|x| x.uuid.clone());
            if let Some(uuid) = uuid {
                if self.net_row(c, &format!("change:{}", d.name), "Settings", "Address, DNS, metering", &[("Change…", false)]).is_some() {
                    self.net_open(&uuid);
                }
            }
        }
    }
    pub(super) fn page_net_saved(&mut self, c: &mut Canvas) {
        if !self.net_page_start(c) {
            return;
        }
        let info = self.net.info.clone().unwrap_or_default();
        self.net_message(c);
        self.caption(c, "Hidden network");
        self.card(c, row_h() * 3.0);
        let mut name = std::mem::take(&mut self.net.hidden_name);
        self.net_text(c, "Network name", NetField::HiddenName, &mut name, "Exactly as it is");
        self.net.hidden_name = name;
        let mut password = std::mem::take(&mut self.net.hidden_password);
        self.net_text(c, "Network password", NetField::HiddenPassword, &mut password, "Empty if it has none");
        self.net.hidden_password = password;
        if self.net_row(c, "hidden", "Join", "For networks that do not announce themselves", &[("Connect", true)]).is_some() {
            let ssid = self.net.hidden_name.trim().to_string();
            if ssid.is_empty() || ssid.len() > 32 || ssid.starts_with('-') {
                self.net.message = Some(("Type the network's name (up to 32 characters).".into(), true));
            } else {
                let words = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
                let password = std::mem::take(&mut self.net.hidden_password);
                let done = format!("Connected to {ssid}.");
                if password.is_empty() {
                    self.net_do(words(&["device", "wifi", "connect", &ssid, "hidden", "yes"]), None, vec![], &done);
                } else {
                    // the password goes through standard input, never onto the command line
                    self.net_do(words(&["--ask", "device", "wifi", "connect", &ssid, "hidden", "yes"]), Some(format!("{password}\n")), vec![], &done);
                }
            }
        }
        self.caption(c, "Saved networks");
        let saved: Vec<&Conn> = info.connections.iter().filter(|x| x.is_network()).collect();
        self.card(c, row_h() * saved.len().max(1) as f32);
        if saved.is_empty() {
            self.row_info(c, "None saved", "");
        }
        for x in saved {
            let sub = format!("{}{}", x.kind_words(), if x.active { " · connected" } else { "" });
            let buttons = [(if x.active { "Disconnect" } else { "Connect" }, false), ("Change…", false), ("Forget", false)];
            let key = format!("saved:{}", x.uuid);
            if let Some(k) = self.net_row(c, &key, &x.name, &sub, &buttons) {
                self.net_connection(x, &key, k);
            }
        }
    }
    /// The three things a saved connection's row offers: connect or disconnect, change, forget.
    fn net_connection(&mut self, x: &Conn, key: &str, which: usize) {
        let words = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        match which {
            0 => {
                self.net.armed = None;
                let verb = if x.active { "down" } else { "up" };
                let done = format!("{} is {}.", x.name, if x.active { "disconnected" } else { "connected" });
                self.net_do(words(&["connection", verb, "uuid", &x.uuid]), None, vec![], &done);
            }
            1 if !x.is_vpn() => {
                self.net.armed = None;
                self.net_open(&x.uuid);
                self.open_settings_page(P_NET_DETAILS);
            }
            _ => {
                let name = format!("{key}:{which}");
                if self.net.armed.as_deref() == Some(name.as_str()) {
                    self.net.armed = None;
                    self.net_do(words(&["connection", "delete", "uuid", &x.uuid]), None, vec![], &format!("{} was forgotten.", x.name));
                } else {
                    self.net.armed = Some(name);
                }
            }
        }
    }
    pub(super) fn page_net_vpn(&mut self, c: &mut Canvas) {
        if !self.net_page_start(c) {
            return;
        }
        let info = self.net.info.clone().unwrap_or_default();
        self.net_message(c);
        self.caption(c, "Your VPNs");
        let vpns: Vec<&Conn> = info.connections.iter().filter(|x| x.is_vpn()).collect();
        self.card(c, row_h() * vpns.len().max(1) as f32);
        if vpns.is_empty() {
            self.row_info(c, "None yet", "Import one below");
        }
        for x in vpns {
            let sub = format!("{}{}", x.kind_words(), if x.active { " · connected" } else { "" });
            let key = format!("vpn:{}", x.uuid);
            if let Some(k) = self.net_row(c, &key, &x.name, &sub, &[(if x.active { "Disconnect" } else { "Connect" }, !x.active), ("Remove", false)]) {
                // there is no "change" button here: the second one removes
                self.net_connection(x, &key, if k == 1 { 2 } else { 0 });
            }
        }
        self.caption(c, "Add a WireGuard VPN");
        self.card(c, row_h() * 2.0);
        let mut path = std::mem::take(&mut self.net.import_path);
        self.net_text(c, "Configuration file", NetField::Import, &mut path, "~/Downloads/work.conf");
        self.net.import_path = path;
        if self.net_row(c, "import", "Import", "The .conf file your VPN gave you", &[("Import", true)]).is_some() {
            let typed = self.net.import_path.trim().to_string();
            let file = typed.strip_prefix("~/").map_or_else(|| std::path::PathBuf::from(&typed), |rest| std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(rest));
            if !file.is_absolute() || !file.is_file() {
                self.net.message = Some(("There is no file at that path.".into(), true));
            } else {
                let words = ["connection", "import", "type", "wireguard", "file"].iter().map(|s| s.to_string()).chain([file.display().to_string()]).collect();
                self.net_do(words, None, vec![], "The VPN was added.");
            }
        }
        self.caption(c, "Tailscale");
        self.card(c, row_h());
        let state = match info.tailnet.state {
            tailnet::State::Missing => "Not installed".to_string(),
            tailnet::State::NoService => "Its service is not running".into(),
            tailnet::State::SignedOut => "Not signed in".into(),
            tailnet::State::Off => "Switched off".into(),
            tailnet::State::On => format!("Connected as {} · {} other computers", info.tailnet.me.address(), info.tailnet.peers.len()),
        };
        if self.net_row(c, "tailscale", "Tailscale", &state, &[("Open", false)]).is_some() {
            self.events.push(ShellEvent::Launch { argv: vec![glass_ui::beside_program("glass-remote")] });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::canvas::Canvas;
    use std::os::unix::fs::PermissionsExt;

    fn run(d: &mut Desktop, c: &mut Canvas) {
        for _ in 0..4 {
            d.frame(40.0, c);
        }
    }
    fn settle(d: &mut Desktop, c: &mut Canvas) {
        let end = Instant::now() + std::time::Duration::from_secs(10);
        run(d, c);
        while !d.net.waiting.is_empty() {
            assert!(Instant::now() < end, "nmcli did not finish");
            std::thread::sleep(std::time::Duration::from_millis(10));
            run(d, c);
        }
        run(d, c);
    }
    /// Press a control, scrolling the page to it first.
    fn click(d: &mut Desktop, c: &mut Canvas, name: &str) {
        let win = d.windows.last().expect("settings").rect;
        for _ in 0..60 {
            let r = d.srect(name).unwrap_or_else(|| panic!("no control {name}"));
            let area = d.settings_view(win);
            if r.y >= area.y && r.bottom() <= area.bottom() {
                break;
            }
            d.pointer_move(area.x + area.w / 2.0, area.y + area.h / 2.0);
            run(d, c);
            d.wheel(if r.y < area.y { -1.0 } else { 1.0 });
            run(d, c);
        }
        let r = d.srect(name).unwrap_or_else(|| panic!("no control {name}"));
        d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        run(d, c);
        d.pointer_button(true);
        d.frame(16.0, c);
        d.pointer_button(false);
        settle(d, c);
    }
    fn typed(d: &mut Desktop, c: &mut Canvas, s: &str) {
        for ch in s.chars() {
            d.key_text(&ch.to_string());
            d.frame(16.0, c);
        }
        run(d, c);
    }
    fn shot(c: &Canvas, name: &str) {
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            c.save_png(&std::path::Path::new(&shots).join(name)).unwrap();
        }
    }

    #[test]
    fn what_nmcli_says_is_read_and_changes_are_checked() {
        let e = parse_edit(Edit { uuid: "u".into(), wifi: true, ..Default::default() }, "ipv4.method:manual\nipv4.addresses:192.168.1.5/24\nipv4.gateway:192.168.1.1\nipv4.dns:9.9.9.9,149.112.112.112\nipv4.ignore-auto-dns:yes\nconnection.autoconnect:no\nconnection.metered:yes\n802-11-wireless.cloned-mac-address:random\n");
        assert!(e.manual && e.dns == 2 && !e.auto && e.metered && e.private_address && e.address == "192.168.1.5/24");
        assert_eq!(parse_edit(Edit::default(), "ipv4.dns:\nipv4.ignore-auto-dns:no\n").dns, 0);
        assert_eq!(parse_edit(Edit::default(), "ipv4.dns:10.0.0.1\n").dns, CUSTOM);
        let a = modify_args(&Edit { dns: CUSTOM, own_dns: "10.0.0.1, fd00::1".into(), manual: false, ..e.clone() }).unwrap().join(" ");
        assert!(a.contains("ipv4.method auto") && a.contains("ipv4.dns 10.0.0.1 ipv4.ignore-auto-dns yes ipv6.dns fd00::1 ipv6.ignore-auto-dns yes"), "{a}");
        for bad in [Edit { address: "192.168.1.5".into(), ..e.clone() }, Edit { address: "x/24".into(), ..e.clone() }, Edit { router: "--x".into(), ..e.clone() }, Edit { dns: CUSTOM, own_dns: "one.one".into(), ..e.clone() }, Edit { dns: CUSTOM, own_dns: " ".into(), ..e.clone() }] {
            assert!(modify_args(&bad).is_err(), "{bad:?}");
        }
        let mut d = parse_devices("wlan0:wifi:connected:Home\\: upstairs\nlo:loopback:connected (externally):lo\n");
        assert_eq!((d.len(), d[0].connection.as_str()), (1, "Home: upstairs"));
        detail(&mut d[0], "GENERAL.HWADDR:AA\\:BB\\:CC\nIP4.ADDRESS[1]:192.168.1.5/24\nIP6.ADDRESS[1]:fe80\\:\\:1/64\nIP6.ADDRESS[2]:2001\\:db8\\:\\:5/64\nIP4.DNS[1]:1.1.1.1\n");
        assert_eq!((d[0].mac.as_str(), d[0].ip6.len(), d[0].dns.len()), ("AA:BB:CC", 1, 1));
    }

    #[test]
    fn the_network_pages_work_with_a_stand_in_nmcli() {
        let dir = std::env::temp_dir().join(format!("nacre-net-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = |name: &str, body: &str| {
            let p = dir.join(name);
            std::fs::write(&p, format!("#!/bin/sh\nB='{}'\n{body}\n", dir.display())).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        script("nmcli", r#"[ "$1" = --wait ] && shift 2
echo "$*" >> "$B/ran"
case "$*" in
 *"device status"*) printf 'wlan0:wifi:connected:Home\nenp1s0:ethernet:unavailable:\n';;
 *"device show"*) printf 'GENERAL.HWADDR:AA\\:BB\\:CC\\:DD\\:EE\\:FF\nIP4.ADDRESS[1]:192.168.1.20/24\nIP4.GATEWAY:192.168.1.1\nIP4.DNS[1]:192.168.1.1\n';;
 *"-f NAME,UUID,TYPE,ACTIVE connection show"*) printf 'Home:u-home:802-11-wireless:yes\nCafe:u-cafe:802-11-wireless:no\nWork VPN:u-vpn:wireguard:no\n';;
 *"connection show uuid u-home"*) printf 'ipv4.method:auto\nipv4.addresses:\nipv4.gateway:\nipv4.dns:\nipv4.ignore-auto-dns:no\nconnection.autoconnect:yes\nconnection.metered:unknown\n802-11-wireless.cloned-mac-address:\n';;
 *"-f WIFI,WWAN radio"*) echo 'enabled:enabled';;
 *"connectivity check"*) echo full;;
 *"-s -g"*) echo made-up-pass;;
 *--ask*) read p; echo "$p" > "$B/asked";;
 *"import type wireguard"*) echo 'Error: failed to import: bad file' >&2; exit 1;;
esac"#);
        script("ping", "exit 0");
        script("getent", "exit 2");
        script("tailscale", "echo '{\"BackendState\":\"NeedsLogin\"}'");
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", dir.join("config")) };
        let ran = || std::fs::read_to_string(dir.join("ran")).unwrap_or_default();
        let (w, h) = (1280u32, 800u32);
        let mut d = Desktop::new(w, h, Settings { reduced_motion: true, ..Default::default() });
        let mut c = Canvas::new(w, h);
        // a session that may not touch the network runs nothing
        d.default_settings_page = P_NET_DETAILS;
        d.open_app(AppKind::Settings);
        settle(&mut d, &mut c);
        assert!(ran().is_empty());
        d.net.enabled = true;
        d.net.dir = Some(dir.clone());
        settle(&mut d, &mut c);
        let info = d.net.info.clone().expect("read");
        assert_eq!((info.devices[0].gateway.as_str(), info.connections.len(), info.airplane), ("192.168.1.1", 3, false));
        shot(&c, "net-1-details.png");
        // change DNS and a few things; the connection is brought up again
        click(&mut d, &mut c, "change:wlan0:0");
        assert_eq!(d.net.edit.as_ref().map(|e| (e.dns, e.auto, e.wifi)), Some((0, true, true)));
        d.net.edit.as_mut().unwrap().dns = 1;
        click(&mut d, &mut c, "Metered");
        shot(&c, "net-2-change.png");
        click(&mut d, &mut c, "edit:1");
        assert!(ran().contains("connection modify uuid u-home ipv4.method auto ipv4.addresses  ipv4.gateway  ipv4.dns 1.1.1.1 1.0.0.1 ipv4.ignore-auto-dns yes") && ran().contains("connection.metered yes") && ran().contains("connection up uuid u-home"), "{}", ran());
        // a wrong manual address is explained and nothing runs
        click(&mut d, &mut c, "Address:Manual");
        click(&mut d, &mut c, "net field:This computer");
        typed(&mut d, &mut c, "nonsense");
        let before = ran().matches("connection modify").count();
        click(&mut d, &mut c, "edit:1");
        assert!(d.net.message.as_ref().is_some_and(|m| m.1 && m.0.contains("192.168.1.50/24")), "{:?}", d.net.message);
        assert_eq!(ran().matches("connection modify").count(), before);
        click(&mut d, &mut c, "edit:0");
        assert!(d.net.edit.is_none());
        // saved and hidden networks
        d.open_settings_page(P_NET_SAVED);
        settle(&mut d, &mut c);
        click(&mut d, &mut c, "saved:u-cafe:2");
        assert!(!ran().contains("delete"), "forgetting asks first");
        click(&mut d, &mut c, "saved:u-cafe:2");
        assert!(ran().contains("connection delete uuid u-cafe"));
        click(&mut d, &mut c, "net field:Network name");
        typed(&mut d, &mut c, "Back room");
        click(&mut d, &mut c, "net field:Network password");
        typed(&mut d, &mut c, "s3cretpass");
        shot(&c, "net-3-saved.png");
        click(&mut d, &mut c, "hidden:0");
        assert!(ran().contains("--ask device wifi connect Back room hidden yes") && !ran().contains("s3cretpass"), "{}", ran());
        assert_eq!(std::fs::read_to_string(dir.join("asked")).unwrap().trim(), "s3cretpass");
        assert!(d.net.hidden_password.is_empty());
        // VPNs
        d.open_settings_page(P_NET_VPN);
        settle(&mut d, &mut c);
        click(&mut d, &mut c, "vpn:u-vpn:0");
        assert!(ran().contains("connection up uuid u-vpn"));
        std::fs::write(dir.join("bad.conf"), "x").unwrap();
        d.net.import_path = dir.join("bad.conf").display().to_string();
        click(&mut d, &mut c, "import:0");
        assert!(d.net.message.as_ref().is_some_and(|m| m.1 && m.0.contains("bad file")), "{:?}", d.net.message);
        shot(&c, "net-4-vpn.png");
        click(&mut d, &mut c, "tailscale:0");
        // airplane mode, hotspot and the check on the first page
        d.open_settings_page(P_NETWORK);
        settle(&mut d, &mut c);
        click(&mut d, &mut c, "Airplane mode");
        assert!(ran().contains("radio all off"));
        click(&mut d, &mut c, "hotspot:0");
        assert!(ran().contains("device wifi hotspot ifname wlan0 con-name Nacre Hotspot ssid Nacre") && d.net.message.as_ref().is_some_and(|m| m.0.contains("made-up-pass")), "{:?}", d.net.message);
        click(&mut d, &mut c, "check:0");
        assert_eq!(d.net.checks.as_ref().map(|c| c.iter().map(|x| x.1).collect::<Vec<_>>()), Some(vec![true, false, true]));
        for _ in 0..30 {
            let win = d.windows.last().unwrap().rect;
            let area = d.settings_view(win);
            d.pointer_move(area.x + area.w / 2.0, area.y + area.h / 2.0);
            d.wheel(1.0);
            run(&mut d, &mut c);
        }
        shot(&c, "net-5-more.png");
        for page in [P_NETWORK, P_NET_DETAILS, P_NET_SAVED, P_NET_VPN] {
            d.open_settings_page(page);
            settle(&mut d, &mut c);
            let mut sc = Canvas::new(w, h);
            sc.start_audit();
            d.frame(16.0, &mut sc);
            assert!(sc.text_faults().is_empty(), "page {page}: {:?}", sc.text_faults());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
