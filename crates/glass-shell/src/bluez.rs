//! Bluetooth through BlueZ's D-Bus interface: adapters, devices (battery, signal), discovery, pairing with a pairing
//! agent (PINs, passkeys, confirmations), connecting, trusting, removing, and receiving files (OBEX). The desktop reads
//! a snapshot and sends requests; slow calls (pairing, connecting) run on their own threads.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const BLUEZ: &str = "org.bluez";
const OBEX: &str = "org.bluez.obex";
const AGENT_PATH: &str = "/org/glass/bluetooth/agent";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
/// Object Push, "can receive files".
const OPP: &str = "00001105";
/// Searching for new devices stops by itself (it drains batteries and disturbs audio).
const DISCOVERY_LIMIT: Duration = Duration::from_secs(120);
/// How long a question waits for the user.
const ANSWER_LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adapter {
    pub path: String,
    pub name: String,
    pub address: String,
    pub powered: bool,
    pub discoverable: bool,
    pub discovering: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub path: String,
    pub address: String,
    pub name: String,
    /// BlueZ's icon name: what kind of device it is.
    pub icon: String,
    pub paired: bool,
    pub connected: bool,
    pub trusted: bool,
    pub blocked: bool,
    pub battery: Option<u8>,
    pub rssi: Option<i16>,
    /// It accepts files.
    pub receives_files: bool,
    /// It told its name (nameless ones are mostly beacons).
    pub named: bool,
}

/// A question for the user.
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    /// "Is this the number shown on the device?"
    Confirm { passkey: u32 },
    /// Type the device's PIN.
    Pin,
    /// Type the number the device shows.
    Passkey,
    /// Show this code to be typed on the device (nothing to answer; `typed` digits so far).
    Show { code: String, typed: u16 },
    /// Let the device pair or use a service.
    Allow { service: Option<String> },
    /// A file is being offered.
    Receive { file: String, size: u64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub id: u64,
    pub device: String,
    pub question: Question,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Yes,
    No,
    Text(String),
}

#[derive(Debug)]
pub enum Cmd {
    Power(bool),
    Discoverable(bool),
    Discover(bool),
    /// Pair, then trust and connect.
    Pair(String),
    CancelPair(String),
    Connect(String, bool),
    Trust(String, bool),
    Remove(String),
    Answer(u64, Answer),
    /// Something changed on the bus.
    Changed,
    /// A long call ended.
    Done { path: String, error: Option<String> },
}

#[derive(Default)]
pub struct State {
    /// BlueZ is running.
    pub available: bool,
    pub adapters: Vec<Adapter>,
    pub devices: Vec<Device>,
    /// What is happening to a device ("Pairing…").
    pub busy: HashMap<String, &'static str>,
    pub error: Option<String>,
    pub prompts: Vec<Prompt>,
    /// Files received since the start (for notifications).
    pub received: Vec<PathBuf>,
    pub version: u64,
}

/// The handle the desktop keeps.
pub struct Bluetooth {
    pub state: Arc<Mutex<State>>,
    tx: Sender<Cmd>,
    seen: u64,
}
impl Bluetooth {
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
    pub fn changed(&mut self) -> bool {
        let v = lock(&self.state).version;
        std::mem::replace(&mut self.seen, v) != v
    }
    /// A handle with nothing behind it (tests): returns the requests made.
    pub fn detached() -> (Bluetooth, Receiver<Cmd>) {
        let (tx, rx) = channel();
        (Bluetooth { state: Default::default(), tx, seen: 0 }, rx)
    }
}
fn lock(s: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}
fn publish(s: &Mutex<State>, f: impl FnOnce(&mut State)) {
    let mut st = lock(s);
    f(&mut st);
    st.version += 1;
}

/// Names come from other people's devices: one printable line of bounded length.
pub fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(64).collect::<String>().trim().to_string()
}
/// What BlueZ said, in words for people.
pub fn friendly(error: &str) -> String {
    let table = [
        ("AuthenticationFailed", "The device refused the pairing"),
        ("AuthenticationCanceled", "Pairing was cancelled"),
        ("AuthenticationRejected", "The device rejected the pairing"),
        ("AuthenticationTimeout", "The device did not answer in time"),
        ("ConnectionAttemptFailed", "The device could not be reached. Is it on and nearby?"),
        ("br-connection-page-timeout", "The device could not be reached. Is it on and nearby?"),
        ("br-connection-profile-unavailable", "The device offers nothing this computer can use yet (headphones need PipeWire's Bluetooth support)"),
        ("le-connection-abort-by-local", "The connection was interrupted; try again"),
        ("AlreadyExists", "Already paired"),
        ("InProgress", "Already in progress"),
        ("NotReady", "Bluetooth is off"),
        ("NotAuthorized", "You are not allowed to do that"),
        ("org.freedesktop.DBus.Error.NoReply", "The device did not answer"),
    ];
    table.iter().find(|(k, _)| error.contains(k)).map(|(_, v)| v.to_string()).unwrap_or_else(|| clean(error.rsplit(':').next().unwrap_or(error)))
}

type Props = HashMap<String, OwnedValue>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;

fn s(p: &Props, k: &str) -> String {
    match p.get(k).map(|v| &**v) {
        Some(Value::Str(v)) => v.to_string(),
        Some(Value::ObjectPath(v)) => v.to_string(),
        _ => String::new(),
    }
}
fn b(p: &Props, k: &str) -> bool {
    matches!(p.get(k).map(|v| &**v), Some(Value::Bool(true)))
}

/// The adapters and devices among BlueZ's objects.
pub fn parse(objects: &Objects) -> (Vec<Adapter>, Vec<Device>) {
    let (mut adapters, mut devices) = (vec![], vec![]);
    for (path, ifaces) in objects {
        let path = path.to_string();
        if let Some(p) = ifaces.get(ADAPTER) {
            adapters.push(Adapter { path: path.clone(), name: clean(&s(p, "Alias")), address: s(p, "Address"), powered: b(p, "Powered"), discoverable: b(p, "Discoverable"), discovering: b(p, "Discovering") });
        }
        if let Some(p) = ifaces.get(DEVICE) {
            let address = s(p, "Address");
            let name = clean(&s(p, "Name"));
            let alias = clean(&s(p, "Alias"));
            let uuids: Vec<String> = match p.get("UUIDs").map(|v| &**v) {
                Some(Value::Array(a)) => a.iter().filter_map(|v| if let Value::Str(s) = v { Some(s.to_lowercase()) } else { None }).collect(),
                _ => vec![],
            };
            let battery = ifaces.get(BATTERY).and_then(|p| match p.get("Percentage").map(|v| &**v) {
                Some(Value::U8(n)) => Some((*n).min(100)),
                _ => None,
            });
            let rssi = match p.get("RSSI").map(|v| &**v) {
                Some(Value::I16(n)) => Some(*n),
                _ => None,
            };
            let named = !name.is_empty();
            devices.push(Device { path, name: if alias.is_empty() { address.clone() } else { alias }, address, icon: s(p, "Icon"), paired: b(p, "Paired"), connected: b(p, "Connected"), trusted: b(p, "Trusted"), blocked: b(p, "Blocked"), battery, rssi, receives_files: uuids.iter().any(|u| u.starts_with(OPP)), named });
        }
    }
    adapters.sort_by(|a, b| a.path.cmp(&b.path));
    // connected first, then paired, then the nearest; steady for equal ones
    devices.sort_by(|a, b| (!a.connected, !a.paired, -(a.rssi.unwrap_or(-127) as i32) / 10, a.name.to_lowercase(), &a.path).cmp(&(!b.connected, !b.paired, -(b.rssi.unwrap_or(-127) as i32) / 10, b.name.to_lowercase(), &b.path)));
    (adapters, devices)
}

// ------------------------------------------------------------------ the pairing agent

#[derive(Clone)]
struct Asker {
    state: Arc<Mutex<State>>,
    waiting: Arc<Mutex<HashMap<u64, futures_channel::oneshot::Sender<Answer>>>>,
    next: Arc<std::sync::atomic::AtomicU64>,
}
impl Asker {
    fn device_name(&self, path: &str) -> String {
        lock(&self.state).devices.iter().find(|d| d.path == path).map(|d| d.name.clone()).unwrap_or_else(|| clean(&path.rsplit("dev_").next().unwrap_or("A device").replace('_', ":")))
    }
    fn id(&self) -> u64 {
        self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
    }
    /// Ask and wait. The question is withdrawn when answered, cancelled or too old.
    async fn ask(&self, device: String, question: Question) -> Answer {
        let id = self.id();
        let (tx, rx) = futures_channel::oneshot::channel();
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
        publish(&self.state, |s| {
            s.prompts.retain(|p| !matches!(p.question, Question::Show { .. }));
            s.prompts.push(Prompt { id, device, question });
        });
        let limit = async {
            async_io::Timer::after(ANSWER_LIMIT).await;
            None
        };
        let answer = futures_lite::future::or(async { rx.await.ok() }, limit).await;
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        publish(&self.state, |s| s.prompts.retain(|p| p.id != id));
        answer.unwrap_or(Answer::No)
    }
    fn show(&self, device: String, code: String, typed: u16) {
        let id = self.id();
        publish(&self.state, |s| {
            s.prompts.retain(|p| !(matches!(p.question, Question::Show { .. }) && p.device == device));
            s.prompts.push(Prompt { id, device, question: Question::Show { code, typed } });
        });
    }
    fn answer(&self, id: u64, a: Answer) {
        match self.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
            Some(tx) => {
                let _ = tx.send(a);
            }
            // a notice being dismissed
            None => publish(&self.state, |s| s.prompts.retain(|p| p.id != id)),
        }
    }
    fn cancel_all(&self) {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).clear();
        publish(&self.state, |s| s.prompts.clear());
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum Refuse {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
}
fn rejected() -> Refuse {
    Refuse::Rejected("Rejected".into())
}

struct Agent {
    ask: Asker,
}
impl Agent {
    async fn yes(&self, device: &ObjectPath<'_>, q: Question) -> Result<(), Refuse> {
        match self.ask.ask(self.ask.device_name(device.as_str()), q).await {
            Answer::Yes => Ok(()),
            _ => Err(rejected()),
        }
    }
}
#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {
        self.ask.cancel_all();
    }
    async fn request_pin_code(&self, device: ObjectPath<'_>) -> Result<String, Refuse> {
        match self.ask.ask(self.ask.device_name(device.as_str()), Question::Pin).await {
            Answer::Text(t) if (1..=16).contains(&t.len()) => Ok(t),
            _ => Err(rejected()),
        }
    }
    fn display_pin_code(&self, device: ObjectPath<'_>, pincode: String) {
        self.ask.show(self.ask.device_name(device.as_str()), clean(&pincode), 0);
    }
    async fn request_passkey(&self, device: ObjectPath<'_>) -> Result<u32, Refuse> {
        match self.ask.ask(self.ask.device_name(device.as_str()), Question::Passkey).await {
            Answer::Text(t) => t.trim().parse().ok().filter(|n| *n <= 999_999).ok_or_else(rejected),
            _ => Err(rejected()),
        }
    }
    fn display_passkey(&self, device: ObjectPath<'_>, passkey: u32, entered: u16) {
        self.ask.show(self.ask.device_name(device.as_str()), format!("{passkey:06}"), entered);
    }
    async fn request_confirmation(&self, device: ObjectPath<'_>, passkey: u32) -> Result<(), Refuse> {
        self.yes(&device, Question::Confirm { passkey }).await
    }
    async fn request_authorization(&self, device: ObjectPath<'_>) -> Result<(), Refuse> {
        self.yes(&device, Question::Allow { service: None }).await
    }
    async fn authorize_service(&self, device: ObjectPath<'_>, uuid: String) -> Result<(), Refuse> {
        self.yes(&device, Question::Allow { service: Some(service_name(&uuid)) }).await
    }
    fn cancel(&self) {
        self.ask.cancel_all();
    }
}
/// A service's number, in words.
pub fn service_name(uuid: &str) -> String {
    let known = [("00001105", "receiving files"), ("00001108", "headset audio"), ("0000110a", "audio playback"), ("0000110b", "audio playback"), ("0000110c", "media controls"), ("0000110e", "media controls"), ("0000111e", "hands-free calls"), ("00001124", "keyboard or mouse input"), ("00001812", "keyboard or mouse input"), ("00001115", "network sharing"), ("00001116", "network sharing")];
    let u = uuid.to_lowercase();
    known.iter().find(|(k, _)| u.starts_with(k)).map(|(_, v)| v.to_string()).unwrap_or_else(|| "a service".into())
}

// ------------------------------------------------------------------ receiving files

struct Inbox {
    ask: Asker,
    folder: PathBuf,
    accepted: Sender<(OwnedObjectPath, String)>,
}
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.obex.Error")]
enum ObexRefuse {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
}
/// A file name another device suggested, made safe: no folders, no hidden files.
pub fn safe_name(suggested: &str) -> String {
    let base = suggested.rsplit(['/', '\\']).next().unwrap_or("");
    let base = clean(base);
    let base = base.trim_start_matches('.');
    if base.is_empty() { "received file".to_string() } else { base.to_string() }
}
#[zbus::interface(name = "org.bluez.obex.Agent1")]
impl Inbox {
    async fn authorize_push(&self, transfer: OwnedObjectPath, #[zbus(connection)] c: &zbus::Connection) -> Result<String, ObexRefuse> {
        let get = |name: &'static str| {
            let (c, t) = (c.clone(), transfer.clone());
            async move { c.call_method(Some(OBEX), t.as_str(), Some("org.freedesktop.DBus.Properties"), "Get", &("org.bluez.obex.Transfer1", name)).await.ok().and_then(|m| m.body().deserialize::<OwnedValue>().ok()) }
        };
        let name = match get("Name").await.as_deref() {
            Some(Value::Str(s)) => safe_name(s),
            _ => "received file".into(),
        };
        let size = match get("Size").await.as_deref() {
            Some(Value::U64(n)) => *n,
            _ => 0,
        };
        // who is sending: the session the transfer belongs to
        let session = transfer.as_str().rsplit_once('/').map(|(a, _)| a.to_string()).unwrap_or_default();
        let from = c.call_method(Some(OBEX), session.as_str(), Some("org.freedesktop.DBus.Properties"), "Get", &("org.bluez.obex.Session1", "Destination")).await.ok().and_then(|m| m.body().deserialize::<OwnedValue>().ok()).and_then(|v| if let Value::Str(s) = &*v { Some(s.to_string()) } else { None }).unwrap_or_default();
        let from = lock(&self.ask.state).devices.iter().find(|d| d.address == from).map(|d| d.name.clone()).unwrap_or_else(|| if from.is_empty() { "A device".into() } else { clean(&from) });
        match self.ask.ask(from, Question::Receive { file: name.clone(), size }).await {
            Answer::Yes => {
                let _ = self.accepted.send((transfer, name.clone()));
                let _ = &self.folder;
                Ok(name)
            }
            _ => Err(ObexRefuse::Rejected("Rejected".into())),
        }
    }
    fn cancel(&self) {
        self.ask.cancel_all();
    }
}

/// Wait for an accepted transfer to finish and put the file into the folder (never over another file).
fn finish_receive(c: &Connection, transfer: &OwnedObjectPath, name: &str, folder: &Path) -> Result<PathBuf, String> {
    let get = |key: &str| c.call_method(Some(OBEX), transfer.as_str(), Some("org.freedesktop.DBus.Properties"), "Get", &("org.bluez.obex.Transfer1", key)).ok().and_then(|m| m.body().deserialize::<OwnedValue>().ok()).and_then(|v| if let Value::Str(s) = &*v { Some(s.to_string()) } else { None });
    let mut file = None;
    let started = Instant::now();
    loop {
        file = get("Filename").or(file);
        match get("Status").as_deref() {
            Some("complete") => break,
            Some("error") => return Err("the transfer failed".into()),
            // the object disappears once the transfer is over
            None if started.elapsed() > Duration::from_secs(2) => break,
            _ => {}
        }
        if started.elapsed() > Duration::from_secs(3600) {
            return Err("the transfer took too long".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    // obexd writes into its own folder (usually ~/.cache/obexd)
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"));
    let from = file.map(PathBuf::from).filter(|p| p.is_file()).unwrap_or_else(|| cache.join("obexd").join(name));
    if !from.is_file() {
        return Err("the file did not arrive".into());
    }
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let (stem, ext) = match name.rfind('.').filter(|&i| i > 0) {
        Some(i) => (&name[..i], &name[i..]),
        None => (name, ""),
    };
    let to = std::iter::once(folder.join(name)).chain((2..1000).map(|n| folder.join(format!("{stem} ({n}){ext}")))).find(|p| p.symlink_metadata().is_err()).ok_or("too many files with that name")?;
    if std::fs::rename(&from, &to).is_err() {
        std::fs::copy(&from, &to).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&from);
    }
    Ok(to)
}

// ------------------------------------------------------------------ the worker

pub struct Options {
    /// The bus BlueZ is on (None: the system bus).
    pub system: Option<String>,
    /// Be the pairing agent (the desktop session does; a nested window leaves that to the host).
    pub agent: bool,
    /// Receive files into this folder, using obexd on the bus given (None: the session bus).
    pub receive: Option<(Option<String>, PathBuf)>,
}

fn connect(address: &Option<String>, system: bool) -> Result<Connection, String> {
    match address {
        Some(a) => zbus::blocking::connection::Builder::address(a.as_str()),
        None if system => zbus::blocking::connection::Builder::system(),
        None => zbus::blocking::connection::Builder::session(),
    }
    .and_then(|b| b.build())
    .map_err(|e| format!("bus: {e}"))
}

struct Worker {
    conn: Connection,
    state: Arc<Mutex<State>>,
    tx: Sender<Cmd>,
    asker: Asker,
    agent: bool,
    registered: bool,
    discovering_since: Option<Instant>,
}
impl Worker {
    fn read(&mut self) {
        let reply = self.conn.call_method(Some(BLUEZ), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &());
        let objects: Option<Objects> = reply.ok().and_then(|m| m.body().deserialize().ok());
        let available = objects.is_some();
        let (adapters, devices) = objects.map(|o| parse(&o)).unwrap_or_default();
        {
            let st = lock(&self.state);
            if st.available == available && st.adapters == adapters && st.devices == devices {
                drop(st);
            } else {
                drop(st);
                publish(&self.state, |s| {
                    s.available = available;
                    // a notice that a code is being shown ends once the device is paired
                    s.prompts.retain(|p| !(matches!(p.question, Question::Show { .. }) && devices.iter().any(|d| d.name == p.device && d.paired)));
                    s.adapters = adapters;
                    s.devices = devices;
                });
            }
        }
        // (re)register the agent whenever BlueZ appears
        if !available {
            self.registered = false;
        } else if self.agent && !self.registered {
            let path = ObjectPath::try_from(AGENT_PATH).expect("path");
            match self.conn.call_method(Some(BLUEZ), "/org/bluez", Some("org.bluez.AgentManager1"), "RegisterAgent", &(&path, "KeyboardDisplay")) {
                Ok(_) => {
                    self.registered = true;
                    let _ = self.conn.call_method(Some(BLUEZ), "/org/bluez", Some("org.bluez.AgentManager1"), "RequestDefaultAgent", &(&path,));
                }
                Err(e) => publish(&self.state, |s| s.error = Some(format!("Pairing is not available: {}", friendly(&e.to_string())))),
            }
        }
    }
    fn adapter(&self) -> Option<Adapter> {
        let st = lock(&self.state);
        st.adapters.iter().find(|a| a.powered).or_else(|| st.adapters.first()).cloned()
    }
    fn set(&self, path: &str, iface: &str, name: &str, v: bool) {
        let r = self.conn.call_method(Some(BLUEZ), path, Some("org.freedesktop.DBus.Properties"), "Set", &(iface, name, Value::from(v)));
        publish(&self.state, |s| s.error = r.err().map(|e| friendly(&e.to_string())));
    }
    /// A slow call on its own thread, shown as `doing` meanwhile.
    fn slow(&self, path: String, doing: &'static str, work: impl FnOnce(&Connection, &str) -> zbus::Result<()> + Send + 'static) {
        if lock(&self.state).busy.contains_key(&path) {
            return;
        }
        publish(&self.state, |s| {
            s.busy.insert(path.clone(), doing);
            s.error = None;
        });
        let (conn, tx) = (self.conn.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let error = work(&conn, &path).err().map(|e| friendly(&e.to_string()));
            let _ = tx.send(Cmd::Done { path, error });
        });
    }
    fn handle(&mut self, c: Cmd) {
        match c {
            Cmd::Power(on) => {
                if let Some(a) = self.adapter() {
                    self.set(&a.path, ADAPTER, "Powered", on);
                }
            }
            Cmd::Discoverable(on) => {
                if let Some(a) = self.adapter() {
                    self.set(&a.path, ADAPTER, "Discoverable", on);
                }
            }
            Cmd::Discover(on) => {
                let Some(a) = self.adapter() else { return };
                if on == self.discovering_since.is_some() {
                    return;
                }
                let r = self.conn.call_method(Some(BLUEZ), a.path.as_str(), Some(ADAPTER), if on { "StartDiscovery" } else { "StopDiscovery" }, &());
                self.discovering_since = (on && r.is_ok()).then(Instant::now);
                if let (true, Err(e)) = (on, r) {
                    publish(&self.state, |s| s.error = Some(friendly(&e.to_string())));
                }
            }
            Cmd::Pair(path) => self.slow(path, "Pairing…", |c, p| {
                c.call_method(Some(BLUEZ), p, Some(DEVICE), "Pair", &())?;
                // paired devices are meant to be used: reconnect by itself, and connect now
                c.call_method(Some(BLUEZ), p, Some("org.freedesktop.DBus.Properties"), "Set", &(DEVICE, "Trusted", Value::from(true)))?;
                let _ = c.call_method(Some(BLUEZ), p, Some(DEVICE), "Connect", &());
                Ok(())
            }),
            Cmd::CancelPair(path) => {
                let _ = self.conn.call_method(Some(BLUEZ), path.as_str(), Some(DEVICE), "CancelPairing", &());
                self.asker.cancel_all();
            }
            Cmd::Connect(path, on) => self.slow(path, if on { "Connecting…" } else { "Disconnecting…" }, move |c, p| c.call_method(Some(BLUEZ), p, Some(DEVICE), if on { "Connect" } else { "Disconnect" }, &()).map(|_| ())),
            Cmd::Trust(path, on) => self.set(&path, DEVICE, "Trusted", on),
            Cmd::Remove(path) => {
                let adapter = path.rsplit_once('/').map(|(a, _)| a.to_string()).unwrap_or_default();
                if let Ok(p) = ObjectPath::try_from(path.as_str()) {
                    let r = self.conn.call_method(Some(BLUEZ), adapter.as_str(), Some(ADAPTER), "RemoveDevice", &(&p,));
                    publish(&self.state, |s| s.error = r.err().map(|e| friendly(&e.to_string())));
                }
            }
            Cmd::Answer(id, a) => self.asker.answer(id, a),
            Cmd::Done { path, error } => publish(&self.state, |s| {
                s.busy.remove(&path);
                s.prompts.retain(|p| !matches!(p.question, Question::Show { .. }));
                s.error = error;
            }),
            Cmd::Changed => {}
        }
    }
}

fn listen(conn: &Connection, rule: zbus::MatchRule<'static>, tx: Sender<Cmd>) -> Result<(), String> {
    let messages = zbus::blocking::MessageIterator::for_match_rule(rule, conn, Some(512)).map_err(|e| format!("listen: {e}"))?;
    std::thread::Builder::new()
        .name("bluetooth-signals".into())
        .spawn(move || {
            for m in messages {
                if m.is_err() || tx.send(Cmd::Changed).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Start following BlueZ. Succeeds also when BlueZ is not running (it is picked up when it starts).
pub fn start(o: Options) -> Result<Bluetooth, String> {
    let (tx, rx) = channel::<Cmd>();
    let state: Arc<Mutex<State>> = Default::default();
    let conn = connect(&o.system, true)?;
    let asker = Asker { state: state.clone(), waiting: Default::default(), next: Default::default() };
    if o.agent {
        conn.object_server().at(AGENT_PATH, Agent { ask: asker.clone() }).map_err(|e| format!("agent: {e}"))?;
    }
    // everything BlueZ says, and its coming and going
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(BLUEZ).map_err(|e| e.to_string())?.build();
    listen(&conn, rule, tx.clone())?;
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.freedesktop.DBus").map_err(|e| e.to_string())?.member("NameOwnerChanged").map_err(|e| e.to_string())?.add_arg(BLUEZ).map_err(|e| e.to_string())?.build();
    listen(&conn, rule, tx.clone())?;
    // files sent to this computer
    if let Some((address, folder)) = o.receive {
        let (accept_tx, accept_rx) = channel::<(OwnedObjectPath, String)>();
        match connect(&address, false) {
            Ok(obex) => {
                let inbox = Inbox { ask: asker.clone(), folder: folder.clone(), accepted: accept_tx };
                if obex.object_server().at(AGENT_PATH, inbox).is_ok() {
                    let st = state.clone();
                    std::thread::spawn(move || {
                        let path = ObjectPath::try_from(AGENT_PATH).expect("path");
                        // obexd is started on demand by the bus; without it, nothing can be received
                        if let Err(e) = obex.call_method(Some(OBEX), "/org/bluez/obex", Some("org.bluez.obex.AgentManager1"), "RegisterAgent", &(&path,)) {
                            eprintln!("bluetooth: receiving files is not available: {e}");
                        }
                        for (transfer, name) in accept_rx {
                            let (c, st, folder) = (obex.clone(), st.clone(), folder.clone());
                            std::thread::spawn(move || match finish_receive(&c, &transfer, &name, &folder) {
                                Ok(p) => publish(&st, |s| s.received.push(p)),
                                Err(e) => publish(&st, |s| s.error = Some(format!("Could not receive {name}: {e}"))),
                            });
                        }
                    });
                }
            }
            Err(e) => eprintln!("bluetooth: receiving files is not available: {e}"),
        }
    }
    let mut w = Worker { conn, state: state.clone(), tx: tx.clone(), asker, agent: o.agent, registered: false, discovering_since: None };
    std::thread::Builder::new()
        .name("bluetooth".into())
        .spawn(move || {
            w.read();
            let mut last_read = Instant::now();
            let mut stale = false;
            loop {
                match rx.recv_timeout(Duration::from_millis(if stale { 100 } else { 1000 })) {
                    Ok(c) => {
                        stale = true;
                        let now = matches!(c, Cmd::Changed);
                        w.handle(c);
                        for c in rx.try_iter().take(1000) {
                            w.handle(c);
                        }
                        // while searching, signal strengths change all the time: read at a calm pace
                        if now && w.discovering_since.is_some() && last_read.elapsed() < Duration::from_millis(900) {
                            continue;
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
                if w.discovering_since.is_some_and(|t| t.elapsed() > DISCOVERY_LIMIT) {
                    w.handle(Cmd::Discover(false));
                    stale = true;
                }
                // a missed signal is made up for now and then
                if stale || last_read.elapsed() > Duration::from_secs(20) {
                    w.read();
                    last_read = Instant::now();
                    stale = false;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    // the thread above keeps a sender for slow calls, so the handle going away does not end it; the desktop keeps it
    Ok(Bluetooth { state, tx, seen: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_from_other_devices_are_made_harmless() {
        assert_eq!(clean("Head\nphones\u{202e}gpj"), "Headphonesgpj");
        assert_eq!(clean(&"x".repeat(500)).len(), 64);
        assert_eq!(safe_name("../../.bashrc"), "bashrc");
        assert_eq!(safe_name("/etc/passwd"), "passwd");
        assert_eq!(safe_name("..."), "received file");
        assert_eq!(safe_name("photo 1.jpg"), "photo 1.jpg");
    }
    #[test]
    fn errors_become_sentences() {
        assert_eq!(friendly("org.bluez.Error.AuthenticationFailed: Authentication Failed"), "The device refused the pairing");
        assert_eq!(friendly("org.bluez.Error.Failed: br-connection-page-timeout"), "The device could not be reached. Is it on and nearby?");
        assert_eq!(friendly("org.bluez.Error.Failed: Something odd"), "Something odd");
        assert_eq!(service_name("0000110B-0000-1000-8000-00805F9B34FB"), "audio playback");
    }
}
