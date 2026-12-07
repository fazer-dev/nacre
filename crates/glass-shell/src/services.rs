//! Core system services behind one interface: Wi-Fi (NetworkManager), sound (PulseAudio/PipeWire via pactl),
//! Bluetooth (BlueZ via bluetoothctl), battery/brightness (sysfs, brightnessctl) and session power actions (logind).
//!
//! Everything slow runs on a worker thread; the UI only reads a cloned `SysState` snapshot and sends `Cmd`s.
//! Tests and screenshots use `FakeBackend` so they never read or change the real machine.
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct WifiNet {
    pub ssid: String,
    pub signal: u8,
    pub secured: bool,
    pub active: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Sink {
    pub name: String,
    pub desc: String,
    pub default: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct BtDev {
    pub addr: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    /// Connects by itself when in range.
    pub trusted: bool,
    /// BlueZ's icon name ("audio-headset", "input-gaming", ...), which says what kind of device it is.
    pub icon: String,
    pub battery: Option<u8>,
}
impl BtDev {
    /// A human word for the kind of device.
    pub fn kind(&self) -> &'static str {
        let i = self.icon.as_str();
        if i.contains("headset") || i.contains("headphones") || i.contains("audio") {
            "Headphones or speaker"
        } else if i.contains("gaming") {
            "Game controller"
        } else if i.contains("keyboard") {
            "Keyboard"
        } else if i.contains("mouse") || i.contains("tablet") {
            "Mouse or pen"
        } else if i.contains("phone") {
            "Phone"
        } else if i.contains("computer") {
            "Computer"
        } else {
            "Device"
        }
    }
}

/// The inputs in `pactl --format=json list sources`, without the "monitor" copies of the outputs.
pub fn parse_sources(json: &str, default: &str) -> Vec<Sink> {
    let Ok(serde_json::Value::Array(a)) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    a.iter()
        .filter_map(|o| {
            let name = o["name"].as_str()?.to_string();
            if name.ends_with(".monitor") || o["properties"]["device.class"] == "monitor" {
                return None;
            }
            Some(Sink { desc: o["description"].as_str().unwrap_or(&name).to_string(), default: name == default, name })
        })
        .collect()
}

/// What `bluetoothctl info <addr>` says about a device: (paired, connected, trusted, icon, battery %).
pub fn parse_bt_info(info: &str) -> (bool, bool, bool, String, Option<u8>) {
    let yes = |key: &str| info.lines().any(|l| l.trim() == format!("{key}: yes"));
    let icon = info.lines().find_map(|l| l.trim().strip_prefix("Icon: ")).unwrap_or("").to_string();
    // "Battery Percentage: 0x5a (90)"
    let battery = info.lines().find_map(|l| l.trim().strip_prefix("Battery Percentage:")).and_then(|v| v.rsplit('(').next()).and_then(|v| v.trim_end_matches(')').trim().parse().ok());
    (yes("Paired"), yes("Connected"), yes("Trusted"), icon, battery)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SysState {
    pub wifi_present: bool,
    pub wifi_on: bool,
    pub wifi_list: Vec<WifiNet>,
    pub wifi_active: Option<String>,
    /// Human-readable result of the last failed action (shown in the UI), cleared by the next success.
    pub error: Option<String>,
    /// Set while a slow command (connect, scan, pair) is running.
    pub busy: Option<String>,
    /// (percent 0..=100, muted)
    pub volume: Option<(u8, bool)>,
    pub sinks: Vec<Sink>,
    /// Microphones and other inputs.
    pub sources: Vec<Sink>,
    pub bt_present: bool,
    pub bt_on: bool,
    pub bt_devs: Vec<BtDev>,
    /// (percent, charging)
    pub battery: Option<(u8, bool)>,
    /// (current, max)
    pub brightness: Option<(u32, u32)>,
    /// The power profile in use ("power-saver", "balanced", "performance") and the ones the computer offers (power-profiles-daemon).
    pub power_profile: Option<String>,
    pub power_profiles: Vec<String>,
    /// The computer can hibernate; it starts through UEFI (so it can restart into the firmware's settings).
    pub can_hibernate: bool,
    pub uefi: bool,
    /// Bumped on every refresh; lets tests wait for the worker.
    pub generation: u64,
}
impl SysState {
    pub fn wifi_status(&self) -> String {
        if !self.wifi_present {
            "No Wi-Fi adapter".into()
        } else if !self.wifi_on {
            "Off".into()
        } else if let Some(s) = &self.wifi_active {
            format!("Connected to {s}")
        } else {
            "Not connected".into()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PowerAction {
    Lock,
    Suspend,
    Hibernate,
    Reboot,
    /// Restart into the firmware's own settings.
    Firmware,
    PowerOff,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Refresh,
    Scan,
    WifiPower(bool),
    WifiConnect { ssid: String, password: Option<String> },
    WifiDisconnect,
    SetVolume(u8),
    SetMute(bool),
    SetSink(String),
    /// Which microphone applications record from.
    SetSource(String),
    BtPower(bool),
    BtConnect { addr: String, connect: bool },
    /// Let the device connect by itself (trust) or not.
    BtTrust { addr: String, trust: bool },
    /// Unpair and forget the device.
    BtForget { addr: String },
    SetBrightness(u32),
    /// A power profile by its name.
    SetPowerProfile(String),
    Power(PowerAction),
}

pub trait Backend: Send {
    fn read(&mut self) -> SysState;
    fn exec(&mut self, cmd: &Cmd) -> Result<(), String>;
    /// A second pair of hands for what follows a slider, so that it never waits behind a slow read.
    fn quick(&mut self) -> Option<Box<dyn Backend>> {
        None
    }
}

impl Cmd {
    /// Commands sent over and over while a slider moves: only the latest of each kind matters.
    fn follows_a_slider(&self) -> bool {
        matches!(self, Cmd::SetVolume(_) | Cmd::SetBrightness(_))
    }
}
/// Drop every slider command that a later one of the same kind replaces; everything else keeps its place.
pub fn latest(queued: Vec<Cmd>) -> Vec<Cmd> {
    let kind = std::mem::discriminant::<Cmd>;
    let mut keep: Vec<Cmd> = Vec::with_capacity(queued.len());
    for cmd in queued {
        if cmd.follows_a_slider() {
            keep.retain(|k| kind(k) != kind(&cmd));
        }
        keep.push(cmd);
    }
    keep
}
/// How long a level just chosen is shown even if a reading taken meanwhile still says otherwise.
const HELD: Duration = Duration::from_millis(1500);
#[derive(Default)]
struct Chosen {
    volume: Option<(u8, Instant)>,
    brightness: Option<(u32, Instant)>,
}
impl Chosen {
    fn apply(&self, s: &mut SysState) {
        if let (Some((v, at)), Some(now)) = (self.volume, s.volume.as_mut()) {
            if at.elapsed() < HELD {
                now.0 = v;
            }
        }
        if let (Some((v, at)), Some(now)) = (self.brightness, s.brightness.as_mut()) {
            if at.elapsed() < HELD {
                now.0 = v.min(now.1);
            }
        }
    }
}

pub struct Services {
    tx: Sender<Cmd>,
    state: Arc<Mutex<SysState>>,
    paused: Arc<std::sync::atomic::AtomicBool>,
    chosen: Arc<Mutex<Chosen>>,
    quick: Option<Sender<Cmd>>,
}
impl Services {
    pub fn start(backend: Box<dyn Backend>) -> Services {
        Self::start_with_interval(backend, Duration::from_secs(5))
    }
    /// Background polling happens every `interval`; while paused (a fullscreen game) it does not, so no helper
    /// processes (nmcli, pactl, ...) wake the CPU in the middle of a frame.
    pub fn start_with_interval(mut backend: Box<dyn Backend>, interval: Duration) -> Services {
        let paused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let pz = paused.clone();
        let (tx, rx) = channel::<Cmd>();
        let state = Arc::new(Mutex::new(SysState::default()));
        let chosen = Arc::new(Mutex::new(Chosen::default()));
        let quick = backend.quick().map(|mut hand| {
            let (qtx, qrx) = channel::<Cmd>();
            let st = state.clone();
            std::thread::spawn(move || {
                while let Ok(first) = qrx.recv() {
                    for cmd in latest(std::iter::once(first).chain(qrx.try_iter()).collect()) {
                        if let Err(e) = hand.exec(&cmd) {
                            st.lock().unwrap().error = Some(e);
                        }
                    }
                }
            });
            qtx
        });
        let st = state.clone();
        let want = chosen.clone();
        std::thread::spawn(move || {
            let mut epoch = 0u64;
            let publish = |backend: &mut Box<dyn Backend>, epoch: &mut u64, err: Option<String>, busy: Option<String>| {
                let mut s = backend.read();
                *epoch += 1;
                s.generation = *epoch;
                s.busy = busy;
                let mut g = st.lock().unwrap();
                s.error = err;
                want.lock().unwrap().apply(&mut s);
                *g = s;
            };
            publish(&mut backend, &mut epoch, None, None);
            loop {
                match rx.recv_timeout(interval) {
                    Ok(first) => {
                        for cmd in latest(std::iter::once(first).chain(rx.try_iter()).collect()) {
                            let label = match &cmd {
                                Cmd::WifiConnect { ssid, .. } => Some(format!("Connecting to {ssid}…")),
                                Cmd::Scan => Some("Scanning…".to_string()),
                                Cmd::BtConnect { .. } | Cmd::BtTrust { .. } | Cmd::BtForget { .. } => Some("Talking to the device…".to_string()),
                                _ => None,
                            };
                            if label.is_some() {
                                st.lock().unwrap().busy = label;
                            }
                            let err = if cmd == Cmd::Refresh { None } else { backend.exec(&cmd).err() };
                            publish(&mut backend, &mut epoch, err, None);
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if pz.load(std::sync::atomic::Ordering::Relaxed) {
                            continue;
                        }
                        let keep = st.lock().unwrap().error.clone();
                        publish(&mut backend, &mut epoch, keep, None);
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Services { tx, state, paused, chosen, quick }
    }
    /// Pause or resume background polling (resuming refreshes right away).
    pub fn set_paused(&self, paused: bool) {
        if self.paused.swap(paused, std::sync::atomic::Ordering::Relaxed) && !paused {
            let _ = self.tx.send(Cmd::Refresh);
        }
    }
    pub fn state(&self) -> SysState {
        self.state.lock().unwrap().clone()
    }
    pub fn send(&self, c: Cmd) {
        // a level shows as chosen at once, whatever the machine takes to follow
        {
            let mut state = self.state.lock().unwrap();
            let mut chosen = self.chosen.lock().unwrap();
            let mark = |list: &mut Vec<Sink>, name: &str| {
                if list.iter().any(|k| k.name == name) {
                    list.iter_mut().for_each(|k| k.default = k.name == name);
                }
            };
            match &c {
                Cmd::SetVolume(v) => chosen.volume = Some(((*v).min(100), Instant::now())),
                Cmd::SetBrightness(v) => chosen.brightness = Some((*v, Instant::now())),
                Cmd::SetSink(n) => mark(&mut state.sinks, n),
                Cmd::SetSource(n) => mark(&mut state.sources, n),
                _ => {}
            }
            if c.follows_a_slider() {
                chosen.apply(&mut state);
            }
        }
        let _ = match &self.quick {
            Some(quick) if c.follows_a_slider() => quick.send(c),
            _ => self.tx.send(c),
        };
    }
}

// ------------------------------------------------------------------------------------------------ real backend
fn run(prog: &str, args: &[&str], stdin: Option<&str>, timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(prog)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{prog}: {e}"))?;
    if let (Some(input), Some(mut sin)) = (stdin, child.stdin.take()) {
        let _ = sin.write_all(input.as_bytes());
    }
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{prog} timed out"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if out.status.success() {
        Ok(text)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { text.trim().to_string() } else { err })
    }
}
/// The profile names in `powerprofilesctl list` ("* balanced:" and "  performance:" at the start of lines).
pub fn profiles_in(list: &str) -> Vec<String> {
    list.lines().filter_map(|l| l.strip_prefix("* ").or_else(|| l.strip_prefix("  ")).filter(|_| !l.starts_with("   ")).and_then(|n| n.trim().strip_suffix(':')).map(str::to_string)).filter(|n| matches!(n.as_str(), "power-saver" | "balanced" | "performance")).collect()
}

fn have(prog: &str) -> bool {
    std::env::var("PATH").unwrap_or_default().split(':').any(|d| std::path::Path::new(d).join(prog).exists())
}

/// Split an `nmcli -t` line on unescaped ':' (nmcli escapes literal ':' and '\' with a backslash).
pub fn split_terse(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut esc = false;
    for ch in line.chars() {
        if esc {
            out.last_mut().unwrap().push(ch);
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == ':' {
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(ch);
        }
    }
    out
}

/// Parse `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list`: one entry per SSID (strongest wins), connected first.
pub fn parse_wifi_list(text: &str) -> Vec<WifiNet> {
    let mut v: Vec<WifiNet> = vec![];
    for line in text.lines() {
        let f = split_terse(line);
        if f.len() < 4 || f[1].is_empty() {
            continue;
        }
        let net = WifiNet { ssid: f[1].clone(), signal: f[2].parse().unwrap_or(0), secured: !f[3].is_empty() && f[3] != "--", active: f[0] == "*" };
        match v.iter_mut().find(|n| n.ssid == net.ssid) {
            Some(old) => {
                if net.active || (!old.active && net.signal > old.signal) {
                    *old = net;
                }
            }
            None => v.push(net),
        }
    }
    v.sort_by(|a, b| b.active.cmp(&a.active).then(b.signal.cmp(&a.signal)).then(a.ssid.cmp(&b.ssid)));
    v
}

pub fn parse_percent(text: &str) -> Option<u8> {
    let i = text.find('%')?;
    let digits: String = text[..i].chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
    digits.parse::<u32>().ok().map(|p| p.min(150) as u8)
}

pub struct SystemBackend {
    wifi_iface: Option<String>,
}
impl SystemBackend {
    pub fn new() -> Self {
        SystemBackend { wifi_iface: None }
    }
    const T: Duration = Duration::from_secs(4);
}
impl Default for SystemBackend {
    fn default() -> Self {
        Self::new()
    }
}
impl Backend for SystemBackend {
    fn quick(&mut self) -> Option<Box<dyn Backend>> {
        Some(Box::new(SystemBackend::new()))
    }
    fn read(&mut self) -> SysState {
        let mut s = SysState::default();
        // asked once: it does not change while the computer runs
        static POWER: std::sync::OnceLock<(bool, bool)> = std::sync::OnceLock::new();
        (s.can_hibernate, s.uefi) = *POWER.get_or_init(|| {
            let can = run("busctl", &["call", "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager", "CanHibernate"], None, Self::T).is_ok_and(|o| o.contains("\"yes\""));
            (can, std::path::Path::new("/sys/firmware/efi").exists())
        });
        // --- Wi-Fi
        if have("nmcli") {
            if let Ok(devs) = run("nmcli", &["-t", "-f", "DEVICE,TYPE", "dev"], None, Self::T) {
                self.wifi_iface = devs.lines().map(split_terse).find(|f| f.get(1).map(|t| t == "wifi").unwrap_or(false)).map(|f| f[0].clone());
            }
            s.wifi_present = self.wifi_iface.is_some();
            if s.wifi_present {
                s.wifi_on = run("nmcli", &["radio", "wifi"], None, Self::T).map(|t| t.trim() == "enabled").unwrap_or(false);
                if s.wifi_on {
                    if let Ok(l) = run("nmcli", &["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list", "--rescan", "no"], None, Self::T) {
                        s.wifi_list = parse_wifi_list(&l);
                        s.wifi_active = s.wifi_list.iter().find(|n| n.active).map(|n| n.ssid.clone());
                    }
                }
            }
        }
        // --- sound
        if have("pactl") {
            if let Ok(v) = run("pactl", &["get-sink-volume", "@DEFAULT_SINK@"], None, Self::T) {
                let muted = run("pactl", &["get-sink-mute", "@DEFAULT_SINK@"], None, Self::T).map(|m| m.contains("yes")).unwrap_or(false);
                s.volume = parse_percent(&v).map(|p| (p, muted));
            }
            let default = run("pactl", &["get-default-sink"], None, Self::T).unwrap_or_default().trim().to_string();
            if let Ok(j) = run("pactl", &["--format=json", "list", "sinks"], None, Self::T) {
                if let Ok(serde_json::Value::Array(a)) = serde_json::from_str::<serde_json::Value>(&j) {
                    s.sinks = a
                        .iter()
                        .filter_map(|o| {
                            let name = o["name"].as_str()?.to_string();
                            Some(Sink { desc: o["description"].as_str().unwrap_or(&name).to_string(), default: name == default, name })
                        })
                        .collect();
                }
            }
            let default = run("pactl", &["get-default-source"], None, Self::T).unwrap_or_default().trim().to_string();
            if let Ok(j) = run("pactl", &["--format=json", "list", "sources"], None, Self::T) {
                s.sources = parse_sources(&j, &default);
            }
        }
        // --- Bluetooth
        if have("bluetoothctl") {
            if let Ok(show) = run("bluetoothctl", &["show"], None, Self::T) {
                s.bt_present = show.contains("Controller");
                s.bt_on = show.contains("Powered: yes");
                if s.bt_present && s.bt_on {
                    if let Ok(list) = run("bluetoothctl", &["devices"], None, Self::T) {
                        for line in list.lines().take(12) {
                            let mut it = line.splitn(3, ' ');
                            if it.next() != Some("Device") {
                                continue;
                            }
                            let (Some(addr), Some(name)) = (it.next(), it.next()) else { continue };
                            let info = run("bluetoothctl", &["info", addr], None, Self::T).unwrap_or_default();
                            let (paired, connected, trusted, icon, battery) = parse_bt_info(&info);
                            s.bt_devs.push(BtDev { addr: addr.into(), name: name.into(), paired, connected, trusted, icon, battery });
                        }
                    }
                }
            }
        }
        // --- power profile (power-profiles-daemon)
        if have("powerprofilesctl") {
            if let Ok(active) = run("powerprofilesctl", &["get"], None, Self::T) {
                let active = active.trim().to_string();
                if !active.is_empty() {
                    s.power_profiles = run("powerprofilesctl", &["list"], None, Self::T).map(|l| profiles_in(&l)).unwrap_or_default();
                    if !s.power_profiles.contains(&active) {
                        s.power_profiles.push(active.clone());
                    }
                    s.power_profile = Some(active);
                }
            }
        }
        // --- battery + brightness (sysfs)
        if let Ok(rd) = std::fs::read_dir("/sys/class/power_supply") {
            for e in rd.flatten() {
                let p = e.path();
                if std::fs::read_to_string(p.join("type")).map(|t| t.trim() == "Battery").unwrap_or(false) {
                    let cap = std::fs::read_to_string(p.join("capacity")).ok().and_then(|c| c.trim().parse::<u8>().ok());
                    let charging = std::fs::read_to_string(p.join("status")).map(|t| matches!(t.trim(), "Charging" | "Full" | "Not charging")).unwrap_or(false);
                    if let Some(c) = cap {
                        s.battery = Some((c, charging));
                        break;
                    }
                }
            }
        }
        if let Ok(rd) = std::fs::read_dir("/sys/class/backlight") {
            if let Some(e) = rd.flatten().next() {
                let p = e.path();
                let cur = std::fs::read_to_string(p.join("brightness")).ok().and_then(|c| c.trim().parse::<u32>().ok());
                let max = std::fs::read_to_string(p.join("max_brightness")).ok().and_then(|c| c.trim().parse::<u32>().ok());
                if let (Some(c), Some(m)) = (cur, max) {
                    s.brightness = Some((c, m.max(1)));
                }
            }
        }
        s
    }

    fn exec(&mut self, cmd: &Cmd) -> Result<(), String> {
        let t = Duration::from_secs(25);
        match cmd {
            Cmd::Refresh => Ok(()),
            Cmd::Scan => run("nmcli", &["dev", "wifi", "rescan"], None, Duration::from_secs(12)).map(|_| ()),
            Cmd::WifiPower(on) => run("nmcli", &["radio", "wifi", if *on { "on" } else { "off" }], None, Self::T).map(|_| ()),
            Cmd::WifiConnect { ssid, password } => match password {
                // the password goes through stdin (--ask), never onto the command line
                Some(p) => run("nmcli", &["--ask", "dev", "wifi", "connect", ssid], Some(&format!("{p}\n")), t).map(|_| ()),
                None => run("nmcli", &["dev", "wifi", "connect", ssid], None, t).map(|_| ()),
            },
            Cmd::WifiDisconnect => match &self.wifi_iface {
                Some(i) => run("nmcli", &["dev", "disconnect", i], None, Self::T).map(|_| ()),
                None => Err("no Wi-Fi adapter".into()),
            },
            Cmd::SetVolume(p) => run("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &format!("{}%", (*p).min(100))], None, Self::T).map(|_| ()),
            Cmd::SetMute(m) => run("pactl", &["set-sink-mute", "@DEFAULT_SINK@", if *m { "1" } else { "0" }], None, Self::T).map(|_| ()),
            Cmd::SetSink(n) => run("pactl", &["set-default-sink", n], None, Self::T).map(|_| ()),
            Cmd::SetSource(n) => run("pactl", &["set-default-source", n], None, Self::T).map(|_| ()),
            Cmd::BtPower(on) => run("bluetoothctl", &["power", if *on { "on" } else { "off" }], None, Self::T).map(|_| ()),
            Cmd::BtConnect { addr, connect } => run("bluetoothctl", &[if *connect { "connect" } else { "disconnect" }, addr], None, t).map(|_| ()),
            Cmd::BtTrust { addr, trust } => run("bluetoothctl", &[if *trust { "trust" } else { "untrust" }, addr], None, t).map(|_| ()),
            Cmd::BtForget { addr } => run("bluetoothctl", &["remove", addr], None, t).map(|_| ()),
            Cmd::SetPowerProfile(p) => {
                if !matches!(p.as_str(), "power-saver" | "balanced" | "performance") {
                    return Err(format!("{p} is not a power profile"));
                }
                run("powerprofilesctl", &["set", p], None, Self::T).map(|_| ())
            }
            Cmd::SetBrightness(v) => {
                if have("brightnessctl") {
                    run("brightnessctl", &["set", &v.to_string()], None, Self::T).map(|_| ())
                } else {
                    Err("changing brightness needs brightnessctl (not installed) or permission to write /sys/class/backlight".into())
                }
            }
            Cmd::Power(a) => match a {
                PowerAction::Lock => run("loginctl", &["lock-session"], None, Self::T).map(|_| ()),
                PowerAction::Suspend => run("systemctl", &["suspend"], None, Self::T).map(|_| ()),
                PowerAction::Hibernate => run("systemctl", &["hibernate"], None, Self::T).map(|_| ()),
                PowerAction::Reboot => run("systemctl", &["reboot"], None, Self::T).map(|_| ()),
                PowerAction::Firmware => run("systemctl", &["reboot", "--firmware-setup"], None, Self::T).map(|_| ()),
                PowerAction::PowerOff => run("systemctl", &["poweroff"], None, Self::T).map(|_| ()),
            },
        }
    }
}

// ------------------------------------------------------------------------------------------------ fake backend
/// Deterministic in-memory machine for tests and screenshots. Records every command; power actions are never executed.
pub struct FakeBackend {
    pub s: SysState,
    pub log: Arc<Mutex<Vec<Cmd>>>,
    pub fail_password: Option<String>,
}
impl FakeBackend {
    pub fn new(log: Arc<Mutex<Vec<Cmd>>>) -> Self {
        let net = |ssid: &str, signal, secured, active| WifiNet { ssid: ssid.into(), signal, secured, active };
        FakeBackend {
            s: SysState {
                wifi_present: true,
                wifi_on: true,
                wifi_list: vec![net("Home Network", 82, true, true), net("Cafe Guest", 64, false, false), net("Neighbour 5G", 47, true, false), net("Library", 30, true, false)],
                wifi_active: Some("Home Network".into()),
                volume: Some((40, false)),
                sinks: vec![
                    Sink { name: "fake.speakers".into(), desc: "Built-in Speakers".into(), default: true },
                    Sink { name: "fake.headset".into(), desc: "USB Headset".into(), default: false },
                ],
                sources: vec![
                    Sink { name: "fake.mic".into(), desc: "Built-in Microphone".into(), default: true },
                    Sink { name: "fake.headset-mic".into(), desc: "USB Headset Microphone".into(), default: false },
                ],
                bt_present: true,
                bt_on: true,
                bt_devs: vec![
                    BtDev { addr: "00:11:22:33:44:55".into(), name: "Sample Headphones".into(), paired: true, connected: true, trusted: true, icon: "audio-headset".into(), battery: Some(82) },
                    BtDev { addr: "66:77:88:99:AA:BB".into(), name: "Sample Keyboard".into(), paired: true, connected: false, trusted: false, icon: "input-keyboard".into(), battery: None },
                    BtDev { addr: "CC:DD:EE:FF:00:11".into(), name: "Sample Controller".into(), paired: true, connected: true, trusted: true, icon: "input-gaming".into(), battery: Some(41) },
                ],
                battery: Some((76, false)),
                brightness: Some((600, 1000)),
                power_profile: Some("balanced".into()),
                power_profiles: vec!["power-saver".into(), "balanced".into(), "performance".into()],
                ..Default::default()
            },
            log,
            fail_password: Some("wrong".into()),
        }
    }
}
impl Backend for FakeBackend {
    fn read(&mut self) -> SysState {
        self.s.clone()
    }
    fn exec(&mut self, cmd: &Cmd) -> Result<(), String> {
        self.log.lock().unwrap().push(cmd.clone());
        match cmd {
            Cmd::WifiPower(on) => {
                self.s.wifi_on = *on;
                if !on {
                    self.s.wifi_active = None;
                    for n in &mut self.s.wifi_list {
                        n.active = false;
                    }
                }
            }
            Cmd::WifiConnect { ssid, password } => {
                let secured = self.s.wifi_list.iter().find(|n| &n.ssid == ssid).map(|n| n.secured).ok_or("network not found")?;
                if secured && password.is_none() && self.s.wifi_active.as_deref() != Some(ssid) {
                    return Err("a password is required".into());
                }
                if password == &self.fail_password {
                    return Err("Secrets were required, but not provided (wrong password?)".into());
                }
                for n in &mut self.s.wifi_list {
                    n.active = &n.ssid == ssid;
                }
                self.s.wifi_active = Some(ssid.clone());
            }
            Cmd::WifiDisconnect => {
                self.s.wifi_active = None;
                for n in &mut self.s.wifi_list {
                    n.active = false;
                }
            }
            Cmd::SetVolume(p) => {
                let m = self.s.volume.map(|v| v.1).unwrap_or(false);
                self.s.volume = Some(((*p).min(100), m));
            }
            Cmd::SetMute(m) => {
                let p = self.s.volume.map(|v| v.0).unwrap_or(0);
                self.s.volume = Some((p, *m));
            }
            Cmd::SetSource(n) => {
                for k in &mut self.s.sources {
                    k.default = &k.name == n;
                }
            }
            Cmd::SetSink(n) => {
                for k in &mut self.s.sinks {
                    k.default = &k.name == n;
                }
            }
            Cmd::BtPower(on) => {
                self.s.bt_on = *on;
                if !on {
                    for d in &mut self.s.bt_devs {
                        d.connected = false;
                    }
                }
            }
            Cmd::BtConnect { addr, connect } => {
                for d in &mut self.s.bt_devs {
                    if &d.addr == addr {
                        d.connected = *connect;
                    }
                }
            }
            Cmd::BtTrust { addr, trust } => {
                for d in &mut self.s.bt_devs {
                    if &d.addr == addr {
                        d.trusted = *trust;
                    }
                }
            }
            Cmd::BtForget { addr } => self.s.bt_devs.retain(|d| &d.addr != addr),
            Cmd::SetBrightness(v) => {
                if let Some((_, m)) = self.s.brightness {
                    self.s.brightness = Some(((*v).min(m), m));
                }
            }
            Cmd::SetPowerProfile(p) => {
                if self.s.power_profiles.contains(p) {
                    self.s.power_profile = Some(p.clone());
                }
            }
            Cmd::Refresh | Cmd::Scan | Cmd::Power(_) => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn background_polling_pauses_for_games_and_resumes_with_a_refresh() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Counting(Arc<AtomicUsize>);
        impl Backend for Counting {
            fn read(&mut self) -> SysState {
                self.0.fetch_add(1, Ordering::SeqCst);
                SysState::default()
            }
            fn exec(&mut self, _: &Cmd) -> Result<(), String> {
                Ok(())
            }
        }
        let n = Arc::new(AtomicUsize::new(0));
        let sv = Services::start_with_interval(Box::new(Counting(n.clone())), Duration::from_millis(30));
        std::thread::sleep(Duration::from_millis(250));
        let running = n.load(Ordering::SeqCst);
        assert!(running >= 4, "polls regularly: {running}");
        sv.set_paused(true);
        std::thread::sleep(Duration::from_millis(80)); // let an in-flight poll finish
        let frozen = n.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(n.load(Ordering::SeqCst), frozen, "no polling at all while paused");
        sv.set_paused(false);
        std::thread::sleep(Duration::from_millis(150));
        assert!(n.load(Ordering::SeqCst) > frozen, "resumes (with an immediate refresh)");
    }

    use super::*;

    #[test]
    fn terse_splitting_handles_escapes() {
        assert_eq!(split_terse(r"*:My\:Net:78:WPA2"), ["*", "My:Net", "78", "WPA2"]);
        assert_eq!(split_terse(r" :a\\b:10:"), [" ", r"a\b", "10", ""]);
    }

    #[test]
    fn wifi_list_dedupes_sorts_and_skips_hidden() {
        let txt = ":Cafe:55:WPA2\n*:Home:80:WPA2\n::50:WPA2\n:Cafe:70:WPA2\n:Open:20:\n:Plain:90:--\n";
        let l = parse_wifi_list(txt);
        assert_eq!(l.iter().map(|n| n.ssid.as_str()).collect::<Vec<_>>(), ["Home", "Plain", "Cafe", "Open"]);
        assert_eq!(l.iter().find(|n| n.ssid == "Cafe").unwrap().signal, 70, "strongest duplicate wins");
        assert!(l[0].active && l[0].secured);
        assert!(!l.iter().find(|n| n.ssid == "Open").unwrap().secured && !l.iter().find(|n| n.ssid == "Plain").unwrap().secured);
    }

    #[test]
    fn percent_parsing() {
        assert_eq!(parse_percent("Volume: front-left: 26214 /  40% / -23.94 dB,   front-right: 26214 /  40% / -23.94 dB"), Some(40));
        assert_eq!(parse_percent("Volume: 0 / 100% / 0 dB"), Some(100));
        assert_eq!(parse_percent("nothing"), None);
    }

    fn wait_gen(s: &Services, past: u64) -> SysState {
        for _ in 0..400 {
            let st = s.state();
            if st.generation > past {
                return st;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("worker never published");
    }

    #[test]
    fn worker_applies_commands_and_reports_errors_without_blocking() {
        let log = Arc::new(Mutex::new(vec![]));
        let svc = Services::start(Box::new(FakeBackend::new(log.clone())));
        let st = wait_gen(&svc, 0);
        assert_eq!(st.wifi_status(), "Connected to Home Network");
        let g = st.generation;
        svc.send(Cmd::SetVolume(65));
        let st = wait_gen(&svc, g);
        assert_eq!(st.volume, Some((65, false)));
        let g = st.generation;
        svc.send(Cmd::WifiConnect { ssid: "Neighbour 5G".into(), password: None });
        let st = wait_gen(&svc, g);
        assert_eq!(st.error.as_deref(), Some("a password is required"));
        assert_eq!(st.wifi_active.as_deref(), Some("Home Network"), "failed connect must not change the connection");
        let g = st.generation;
        svc.send(Cmd::WifiConnect { ssid: "Neighbour 5G".into(), password: Some("hunter2".into()) });
        let st = wait_gen(&svc, g);
        assert_eq!((st.error.clone(), st.wifi_active.as_deref()), (None, Some("Neighbour 5G")));
        let g = st.generation;
        svc.send(Cmd::WifiPower(false));
        let st = wait_gen(&svc, g);
        assert_eq!((st.wifi_on, st.wifi_active.clone()), (false, None));
        assert!(log.lock().unwrap().contains(&Cmd::SetVolume(65)));
    }

    #[test]
    fn real_backend_read_is_safe_on_this_machine() {
        // read-only: must never panic or hang whatever tools are installed
        let t = Instant::now();
        let mut b = SystemBackend::new();
        let s = b.read();
        assert!(t.elapsed() < Duration::from_secs(40));
        println!("real backend read: wifi_present={} networks={} volume={:?} bt_present={} battery={:?}", s.wifi_present, s.wifi_list.len(), s.volume, s.bt_present, s.battery);
    }
    #[test]
    fn only_the_latest_level_is_sent_and_it_shows_at_once() {
        use super::*;
        let q = vec![Cmd::SetVolume(10), Cmd::SetMute(false), Cmd::SetVolume(20), Cmd::SetBrightness(3), Cmd::SetVolume(30)];
        assert_eq!(latest(q), [Cmd::SetMute(false), Cmd::SetBrightness(3), Cmd::SetVolume(30)]);
        // a machine that takes a while over each command
        struct Slow(Arc<Mutex<Vec<Cmd>>>);
        impl Backend for Slow {
            fn read(&mut self) -> SysState {
                std::thread::sleep(Duration::from_millis(40));
                SysState { volume: Some((5, false)), ..Default::default() }
            }
            fn exec(&mut self, c: &Cmd) -> Result<(), String> {
                std::thread::sleep(Duration::from_millis(40));
                self.0.lock().unwrap().push(c.clone());
                Ok(())
            }
        }
        let log = Arc::new(Mutex::new(vec![]));
        let sv = Services::start_with_interval(Box::new(Slow(log.clone())), Duration::from_secs(60));
        let until = |what: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            while !what() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(what());
        };
        until(&|| sv.state().volume.is_some());
        for v in 1..=60 {
            sv.send(Cmd::SetVolume(v));
            assert_eq!(sv.state().volume, Some((v, false)), "shown as chosen at once");
        }
        until(&|| log.lock().unwrap().last() == Some(&Cmd::SetVolume(60)));
        std::thread::sleep(Duration::from_millis(150));
        let sent = log.lock().unwrap().len();
        assert!(sent <= 4, "old positions are not replayed: {sent}");
        assert_eq!(sv.state().volume, Some((60, false)), "a stale reading does not pull it back");
    }
    #[test]
    fn monitors_are_not_microphones() {
        let j = r#"[{"name":"alsa_output.x.monitor","description":"Monitor"},{"name":"alsa_input.y","description":"Mic"}]"#;
        let v = super::parse_sources(j, "alsa_input.y");
        assert!(v.len() == 1 && v[0].desc == "Mic" && v[0].default);
    }
}

#[cfg(test)]
mod power_profile_tests {
    use super::*;
    #[test]
    fn profiles_are_read_from_powerprofilesctl() {
        let out = "  performance:\n    CpuDriver:  amd_pstate\n    PlatformDriver:  platform_profile\n\n* balanced:\n    CpuDriver:  amd_pstate\n\n  power-saver:\n    CpuDriver:  amd_pstate\n";
        assert_eq!(profiles_in(out), ["performance", "balanced", "power-saver"]);
        assert!(profiles_in("nothing here").is_empty());
    }
}
