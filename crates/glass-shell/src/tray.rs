//! The system tray service: the `StatusNotifierWatcher` and host that chat apps (Vesktop, Discord), music players, VPNs
//! and other programs put their tray icons on, with their menus (`com.canonical.dbusmenu`). Both the KDE form and the
//! Ayatana / libappindicator form are understood. Old X11 tray icons are handled by the compositor (`xtray`).
//!
//! Everything talks to the bus on this module's own threads; the desktop only reads a snapshot and sends requests, so a
//! program that stops answering cannot stall the screen.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tiny_skia::Pixmap;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

pub const WATCHER: &str = "org.kde.StatusNotifierWatcher";
pub const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_IFACES: [&str; 2] = ["org.kde.StatusNotifierItem", "org.freedesktop.StatusNotifierItem"];
const MENU_IFACE: &str = "com.canonical.dbusmenu";
/// A program cannot fill the bar or memory with icons or menu entries.
const MAX_ITEMS: usize = 40;
const MAX_PER_PROGRAM: usize = 8;
const MAX_ENTRIES: usize = 300;
const MAX_DEPTH: usize = 6;
const MAX_ICON_SIDE: i32 = 512;
const ICON_TARGET: i32 = 44;
/// How long a program has to answer.
const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Status {
    /// Nothing to report: shown in the overflow.
    Passive,
    #[default]
    Active,
    NeedsAttention,
}

#[derive(Clone, Debug)]
pub struct Icon {
    pub pm: Arc<Pixmap>,
    /// A one-colour theme icon that takes the bar's text colour.
    pub symbolic: bool,
}
impl PartialEq for Icon {
    fn eq(&self, o: &Icon) -> bool {
        self.symbolic == o.symbolic && (Arc::ptr_eq(&self.pm, &o.pm) || self.pm.data() == o.pm.data())
    }
}

/// One tray icon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// Unique while the icon exists.
    pub key: String,
    pub id: String,
    pub title: String,
    pub status: Status,
    pub icon: Option<Icon>,
    pub tooltip: String,
    /// A click opens the menu instead of activating.
    pub item_is_menu: bool,
    pub has_menu: bool,
}
impl Item {
    /// What to show when the pointer rests on it.
    pub fn label(&self) -> &str {
        [&self.tooltip, &self.title, &self.id].into_iter().find(|s| !s.is_empty()).map(String::as_str).unwrap_or("Tray icon")
    }
}

/// A menu entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
    /// Some(on) for a check box or radio button.
    pub checked: Option<bool>,
    pub radio: bool,
    /// Has a submenu (its entries may arrive only once it is opened).
    pub submenu: bool,
    pub children: Vec<Entry>,
}

#[derive(Clone, Debug, Default)]
pub struct Menu {
    pub key: String,
    pub entries: Vec<Entry>,
    /// Which request this answers (a newer one replaces it).
    pub serial: u64,
}

/// What the desktop sees.
#[derive(Default)]
pub struct State {
    pub items: Vec<Item>,
    /// The menu that was asked for, once it arrived.
    pub menu: Option<Menu>,
    pub version: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Click {
    Primary,
    Middle,
    Context,
}

#[derive(Debug)]
pub enum Msg {
    // from the desktop
    Click { key: String, click: Click, x: i32, y: i32 },
    Scroll { key: String, delta: i32, horizontal: bool },
    OpenMenu { key: String, serial: u64 },
    /// A submenu is being shown (programs may fill it only now).
    OpenSubmenu { key: String, id: i32 },
    Choose { key: String, id: i32 },
    CloseMenu,
    // from the bus
    Register { sender: String, arg: String },
    ItemChanged { owner: String, path: String },
    MenuChanged { owner: String, path: String },
    Gone { name: String },
}

/// The handle the desktop keeps.
pub struct Tray {
    pub state: Arc<Mutex<State>>,
    tx: Sender<Msg>,
    seen: u64,
    /// Where requests about another source's icons go (the compositor's X11 tray).
    external: Arc<Mutex<Option<Sender<Msg>>>>,
}
/// Keys of icons that come from the X11 tray start with this.
pub const X11_PREFIX: &str = "x11:";
/// A second source of icons, beside the bus.
pub struct External {
    state: Arc<Mutex<State>>,
    rx: Receiver<Msg>,
    closed: std::cell::Cell<bool>,
}
impl External {
    /// Add an icon, or update it.
    pub fn put(&self, item: Item) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match s.items.iter_mut().find(|i| i.key == item.key) {
            // a picture arrives after the icon itself: keep the last one meanwhile
            Some(i) => {
                let icon = item.icon.clone().or_else(|| i.icon.take());
                *i = Item { icon, ..item };
            }
            None => s.items.push(item),
        }
        s.version += 1;
    }
    pub fn remove(&self, key: &str) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.items.retain(|i| i.key != key);
        s.version += 1;
    }
    /// Clicks and wheel turns on these icons since the last call.
    pub fn requests(&self) -> Vec<Msg> {
        let mut v = vec![];
        loop {
            match self.rx.try_recv() {
                Ok(m) => v.push(m),
                Err(e) => {
                    self.closed.set(e == std::sync::mpsc::TryRecvError::Disconnected);
                    return v;
                }
            }
        }
    }
    /// The desktop's tray is gone (known after `requests`).
    pub fn closed(&self) -> bool {
        self.closed.get()
    }
}
impl Tray {
    pub fn send(&self, m: Msg) {
        if matches!(&m, Msg::Click { key, .. } | Msg::Scroll { key, .. } if key.starts_with(X11_PREFIX)) {
            if let Some(x) = self.external.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                let _ = x.send(m);
            }
            return;
        }
        let _ = self.tx.send(m);
    }
    /// Take on a second source of icons (replacing an earlier one).
    pub fn external(&self) -> External {
        let (tx, rx) = channel();
        *self.external.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        External { state: self.state.clone(), rx, closed: Default::default() }
    }
    /// Has anything changed since the last call?
    pub fn changed(&mut self) -> bool {
        let v = self.state.lock().unwrap_or_else(|e| e.into_inner()).version;
        std::mem::replace(&mut self.seen, v) != v
    }
    pub fn items(&self) -> Vec<Item> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).items.clone()
    }
    pub fn menu(&self) -> Option<Menu> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).menu.clone()
    }
    /// A tray with no bus behind it (tests and other sources): returns the requests the desktop makes.
    pub fn detached() -> (Tray, Receiver<Msg>) {
        let (tx, rx) = channel();
        (Tray { state: Default::default(), tx, seen: 0, external: Default::default() }, rx)
    }
}

// ------------------------------------------------------------------ the watcher

struct Watcher {
    tx: Sender<Msg>,
    registered: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: String, #[zbus(header)] header: zbus::message::Header<'_>) {
        if let Some(sender) = header.sender() {
            let _ = self.tx.send(Msg::Register { sender: sender.to_string(), arg: service });
        }
    }
    fn register_status_notifier_host(&self, _service: String) {}
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.registered.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

// ------------------------------------------------------------------ reading values

fn text(v: Option<&OwnedValue>) -> String {
    match v.map(|v| &**v) {
        Some(Value::Str(s)) => clean(s.as_str(), 400),
        Some(Value::ObjectPath(p)) => p.as_str().to_string(),
        _ => String::new(),
    }
}
/// One line of printable text, not endlessly long.
fn clean(s: &str, max: usize) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(max).collect::<String>().trim().to_string()
}
fn flag(v: Option<&OwnedValue>) -> bool {
    matches!(v.map(|v| &**v), Some(Value::Bool(true)))
}
fn bytes(v: &Value<'_>) -> Option<Vec<u8>> {
    let Value::Array(a) = v else { return None };
    a.iter().map(|b| if let Value::U8(b) = b { Some(*b) } else { None }).collect()
}

/// `a(iiay)`: ARGB32 pictures in network byte order. The one nearest the wanted size is used.
pub fn pixmap_icon(v: &Value<'_>) -> Option<Pixmap> {
    let Value::Array(a) = v else { return None };
    let mut best: Option<(i32, i32, Vec<u8>)> = None;
    for e in a.iter() {
        let Value::Structure(s) = e else { continue };
        let [Value::I32(w), Value::I32(h), data] = s.fields() else { continue };
        let (w, h) = (*w, *h);
        if w <= 0 || h <= 0 || w > MAX_ICON_SIDE || h > MAX_ICON_SIDE {
            continue;
        }
        // the smallest that is big enough, otherwise the biggest
        let better = match &best {
            None => true,
            Some((bw, ..)) => {
                if *bw >= ICON_TARGET { w >= ICON_TARGET && w < *bw } else { w > *bw }
            }
        };
        if !better {
            continue;
        }
        let Some(d) = bytes(data).filter(|d| d.len() == w as usize * h as usize * 4) else { continue };
        best = Some((w, h, d));
    }
    let (w, h, data) = best?;
    argb_to_pixmap(w as u32, h as u32, &data)
}
/// Straight-alpha A,R,G,B bytes as a premultiplied picture; None when there is nothing to see in it.
pub fn argb_to_pixmap(w: u32, h: u32, argb: &[u8]) -> Option<Pixmap> {
    let mut pm = Pixmap::new(w, h)?;
    let mut visible = false;
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(argb.chunks_exact(4)) {
        let a = s[0] as u32;
        visible |= a != 0;
        d[0] = (s[1] as u32 * a / 255) as u8;
        d[1] = (s[2] as u32 * a / 255) as u8;
        d[2] = (s[3] as u32 * a / 255) as u8;
        d[3] = s[0];
    }
    visible.then_some(pm)
}

/// Where a named tray icon is: the program's own icon folder first, then the installed themes.
pub fn find_icon(name: &str, own: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    if name.is_empty() || name.contains('\0') {
        return None;
    }
    if name.starts_with('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    // a name, not a path
    if name.contains('/') {
        return None;
    }
    let search = |roots: &[PathBuf]| -> Option<PathBuf> {
        const SIZES: [&str; 10] = ["48x48", "64x64", "32x32", "scalable", "24x24", "22x22", "symbolic", "128x128", "256x256", "16x16"];
        const KINDS: [&str; 6] = ["status", "apps", "panel", "devices", "actions", "indicators"];
        for root in roots {
            for size in SIZES {
                for kind in KINDS {
                    for ext in ["png", "svg"] {
                        // <theme>/<size>/<kind>/ and the KDE form <theme>/<kind>/<size>/
                        let a = root.join(size).join(kind).join(format!("{name}.{ext}"));
                        if a.is_file() {
                            return Some(a);
                        }
                        let b = root.join(kind).join(size.split('x').next().unwrap_or(size)).join(format!("{name}.{ext}"));
                        if b.is_file() {
                            return Some(b);
                        }
                    }
                }
            }
        }
        None
    };
    if !own.is_empty() && own.starts_with('/') {
        let own = Path::new(own);
        for ext in ["png", "svg"] {
            let p = own.join(format!("{name}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
        let mut themes = vec![own.to_path_buf(), own.join("hicolor")];
        themes.extend(std::fs::read_dir(own).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).take(20));
        if let Some(p) = search(&themes) {
            return Some(p);
        }
    }
    search(roots).or_else(|| crate::iconload::find(name, roots))
}

/// The parts of an item's properties the desktop shows.
pub fn parse_item(key: &str, props: &HashMap<String, OwnedValue>, roots: &[PathBuf]) -> Item {
    let status = match text(props.get("Status")).as_str() {
        "Passive" => Status::Passive,
        "NeedsAttention" => Status::NeedsAttention,
        _ => Status::Active,
    };
    let theme_path = text(props.get("IconThemePath"));
    let load = |name_key: &str, pix_key: &str| -> Option<Icon> {
        let name = text(props.get(name_key));
        let named = find_icon(&name, &theme_path, roots).and_then(|p| {
            let symbolic = p.file_stem().is_some_and(|s| s.to_string_lossy().ends_with("-symbolic"));
            crate::iconload::load(&p, ICON_TARGET as u32).map(|pm| Icon { pm: Arc::new(pm), symbolic })
        });
        named.or_else(|| props.get(pix_key).and_then(|v| pixmap_icon(v)).map(|pm| Icon { pm: Arc::new(pm), symbolic: false }))
    };
    let attention = (status == Status::NeedsAttention).then(|| load("AttentionIconName", "AttentionIconPixmap")).flatten();
    let icon = attention.or_else(|| load("IconName", "IconPixmap"));
    // ToolTip: (icon name, icon pictures, title, text)
    let tooltip = match props.get("ToolTip").map(|v| &**v) {
        Some(Value::Structure(s)) => match s.fields() {
            [_, _, Value::Str(t), Value::Str(b)] => clean(&crate::notifyd::strip_markup(if t.is_empty() { b.as_str() } else { t.as_str() }), 200),
            _ => String::new(),
        },
        _ => String::new(),
    };
    let menu = text(props.get("Menu"));
    Item { key: key.to_string(), id: text(props.get("Id")), title: text(props.get("Title")), status, icon, tooltip, item_is_menu: flag(props.get("ItemIsMenu")), has_menu: !menu.is_empty() && menu != "/NO_DBUSMENU" && menu != "/" }
}

/// "/usr/lib/vesktop/vesktop --flag" is "Vesktop".
pub fn pretty_name(program: &str) -> Option<String> {
    let name = program.split_whitespace().next()?.rsplit('/').next()?.trim_end_matches(".bin");
    // a program run by an interpreter or runtime says nothing about itself
    if name.is_empty() || ["electron", "python", "python3", "java", "node", "sh", "bash", "wine", "wine64"].contains(&name) {
        return None;
    }
    let mut c = name.chars();
    Some(clean(&format!("{}{}", c.next()?.to_uppercase(), c.as_str()), 60))
}

/// A menu label without its keyboard marks ("_File" is "File", "a__b" is "a_b").
pub fn plain_label(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                out.push('_');
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    clean(&out, 160)
}

/// One node of a `dbusmenu` layout, `(ia{sv}av)`.
pub fn parse_entry(v: &Value<'_>, depth: usize, budget: &mut usize) -> Option<Entry> {
    let v = match v {
        Value::Value(inner) => inner,
        v => v,
    };
    let Value::Structure(s) = v else { return None };
    let [Value::I32(id), Value::Dict(props), Value::Array(children)] = s.fields() else { return None };
    let map = props.iter().filter_map(|(k, v)| if let Value::Str(k) = k { Some((k.to_string(), v)) } else { None }).collect();
    parse_node(*id, &map, children.iter(), depth, budget)
}
fn parse_node<'a, 'v: 'a>(id: i32, props: &HashMap<String, &'a Value<'v>>, children: impl Iterator<Item = &'a Value<'v>>, depth: usize, budget: &mut usize) -> Option<Entry> {
    if *budget == 0 || depth > MAX_DEPTH {
        return None;
    }
    *budget -= 1;
    let map: HashMap<&str, &Value<'_>> = props
        .iter()
        .map(|(k, v)| {
            (k.as_str(), match *v {
                Value::Value(inner) => &**inner,
                v => v,
            })
        })
        .collect();
    let s = |k: &str| match map.get(k) {
        Some(Value::Str(s)) => s.to_string(),
        _ => String::new(),
    };
    let b = |k: &str, default: bool| match map.get(k) {
        Some(Value::Bool(b)) => *b,
        _ => default,
    };
    if !b("visible", true) {
        return None;
    }
    let toggle = s("toggle-type");
    let state = match map.get("toggle-state") {
        Some(Value::I32(n)) => *n,
        _ => 0,
    };
    let children: Vec<Entry> = children.filter_map(|c| parse_entry(c, depth + 1, budget)).collect();
    Some(Entry { id, label: plain_label(&s("label")), enabled: b("enabled", true), separator: s("type") == "separator", checked: (!toggle.is_empty()).then_some(state == 1), radio: toggle == "radio", submenu: !children.is_empty() || s("children-display") == "submenu", children })
}

// ------------------------------------------------------------------ the host

struct Record {
    key: String,
    owner: String,
    path: String,
    iface: &'static str,
    /// The name it registered with (what the watcher lists).
    listed: String,
    menu: Option<String>,
}

struct Host {
    conn: Connection,
    state: Arc<Mutex<State>>,
    registered: Arc<Mutex<Vec<String>>>,
    records: Vec<Record>,
    roots: Vec<PathBuf>,
    open: Option<(String, u64)>,
}

impl Host {
    fn call<B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType>(&self, owner: &str, path: &str, iface: &str, method: &str, body: &B) -> zbus::Result<zbus::Message> {
        self.conn.call_method(Some(owner), path, Some(iface), method, body)
    }
    fn props(&self, owner: &str, path: &str, iface: &str) -> Option<HashMap<String, OwnedValue>> {
        self.call(owner, path, "org.freedesktop.DBus.Properties", "GetAll", &(iface,)).ok()?.body().deserialize().ok()
    }
    fn publish<F: FnOnce(&mut State)>(&self, f: F) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut s);
        s.version += 1;
    }
    fn emit(&self, signal: &str, name: &str) {
        let _ = self.conn.emit_signal(None::<&str>, WATCHER_PATH, WATCHER, signal, &(name,));
    }
    /// The name of the program behind a bus connection ("Vesktop").
    fn program_name(&self, owner: &str) -> Option<String> {
        let pid: u32 = self.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetConnectionUnixProcessID", &(owner,)).ok()?.body().deserialize().ok()?;
        let line = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let first = String::from_utf8_lossy(line.split(|&b| b == 0).next()?).into_owned();
        pretty_name(&first)
    }
    /// Read (again) what an item looks like.
    fn refresh(&mut self, k: usize) {
        let (owner, path, key, iface) = {
            let r = &self.records[k];
            (r.owner.clone(), r.path.clone(), r.key.clone(), r.iface)
        };
        let Some(props) = self.props(&owner, &path, iface) else { return };
        let mut item = parse_item(&key, &props, &self.roots);
        // Electron programs often give no name at all: use the program's own
        if item.tooltip.is_empty() && item.title.is_empty() && (item.id.is_empty() || item.id.starts_with("chrome_status_icon")) {
            item.title = self.program_name(&owner).unwrap_or_default();
        }
        self.records[k].menu = item.has_menu.then(|| text(props.get("Menu")));
        self.publish(|s| match s.items.iter_mut().find(|i| i.key == key) {
            Some(i) => *i = item,
            None => s.items.push(item),
        });
    }
    fn register(&mut self, sender: String, arg: String) {
        // either a bus name (item at the standard path) or a path (libappindicator, on the caller's connection)
        let (owner, path) = if arg.starts_with('/') {
            (sender.clone(), arg.clone())
        } else {
            let owner = if arg.starts_with(':') || arg.is_empty() {
                sender.clone()
            } else {
                // only the owner of a name may register it
                match self.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetNameOwner", &(arg.as_str(),)).ok().and_then(|m| m.body().deserialize::<String>().ok()) {
                    Some(o) => o,
                    None => return,
                }
            };
            (owner, "/StatusNotifierItem".to_string())
        };
        if zbus::zvariant::ObjectPath::try_from(path.as_str()).is_err() {
            return;
        }
        let key = format!("{owner}{path}");
        if let Some(k) = self.records.iter().position(|r| r.key == key) {
            return self.refresh(k);
        }
        if self.records.len() >= MAX_ITEMS || self.records.iter().filter(|r| r.owner == owner).count() >= MAX_PER_PROGRAM {
            return;
        }
        let Some(iface) = ITEM_IFACES.into_iter().find(|i| self.props(&owner, &path, i).is_some_and(|p| !p.is_empty())) else { return };
        let listed = if arg.starts_with('/') { format!("{sender}{arg}") } else { format!("{}{}", if arg.is_empty() { &sender } else { &arg }, path) };
        self.records.push(Record { key, owner, path, iface, listed: listed.clone(), menu: None });
        self.list();
        self.emit("StatusNotifierItemRegistered", &listed);
        self.refresh(self.records.len() - 1);
    }
    fn list(&self) {
        *self.registered.lock().unwrap_or_else(|e| e.into_inner()) = self.records.iter().map(|r| r.listed.clone()).collect();
    }
    fn gone(&mut self, name: &str) {
        while let Some(k) = self.records.iter().position(|r| r.owner == name) {
            let r = self.records.remove(k);
            self.list();
            self.emit("StatusNotifierItemUnregistered", &r.listed);
            if self.open.as_ref().is_some_and(|o| o.0 == r.key) {
                self.open = None;
            }
            self.publish(|s| {
                s.items.retain(|i| i.key != r.key);
                if s.menu.as_ref().is_some_and(|m| m.key == r.key) {
                    s.menu = None;
                }
            });
        }
    }
    fn record(&self, key: &str) -> Option<(String, String, &'static str, Option<String>)> {
        self.records.iter().find(|r| r.key == key).map(|r| (r.owner.clone(), r.path.clone(), r.iface, r.menu.clone()))
    }
    fn send_menu(&mut self, key: &str, serial: u64) {
        let Some((owner, _, _, Some(menu))) = self.record(key) else {
            self.publish(|s| s.menu = Some(Menu { key: key.into(), entries: vec![], serial }));
            return;
        };
        let reply = self.call(&owner, &menu, MENU_IFACE, "GetLayout", &(0i32, -1i32, Vec::<String>::new()));
        type Layout = (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>));
        let entries = reply.ok().and_then(|m| {
            let (_, (id, props, children)): Layout = m.body().deserialize().ok()?;
            let mut budget = MAX_ENTRIES;
            let props = props.iter().map(|(k, v)| (k.clone(), &**v)).collect();
            parse_node(id, &props, children.iter().map(|c| &**c), 0, &mut budget).map(|root| root.children)
        });
        let entries = entries.unwrap_or_default();
        self.publish(|s| s.menu = Some(Menu { key: key.into(), entries, serial }));
    }
    fn event(&self, owner: &str, menu: &str, id: i32, what: &str) {
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0);
        let _ = self.call(owner, menu, MENU_IFACE, "Event", &(id, what, Value::from(0i32), time));
    }
    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Register { sender, arg } => self.register(sender, arg),
            Msg::Gone { name } => self.gone(&name),
            Msg::ItemChanged { owner, path } => {
                if let Some(k) = self.records.iter().position(|r| r.owner == owner && r.path == path) {
                    self.refresh(k);
                }
            }
            Msg::MenuChanged { owner, path } => {
                if let Some((key, serial)) = self.open.clone() {
                    if self.record(&key).is_some_and(|r| r.0 == owner && r.3.as_deref() == Some(path.as_str())) {
                        self.send_menu(&key, serial);
                    }
                }
            }
            Msg::Click { key, click, x, y } => {
                let Some((owner, path, iface, _)) = self.record(&key) else { return };
                let method = match click {
                    Click::Primary => "Activate",
                    Click::Middle => "SecondaryActivate",
                    Click::Context => "ContextMenu",
                };
                // a program without it (libappindicator has no Activate) shows its menu instead
                if self.call(&owner, &path, iface, method, &(x, y)).is_err() && click == Click::Primary {
                    let serial = u64::MAX;
                    self.open = Some((key.clone(), serial));
                    self.send_menu(&key, serial);
                }
            }
            Msg::Scroll { key, delta, horizontal } => {
                if let Some((owner, path, iface, _)) = self.record(&key) {
                    let _ = self.call(&owner, &path, iface, "Scroll", &(delta, if horizontal { "horizontal" } else { "vertical" }));
                }
            }
            Msg::OpenMenu { key, serial } => {
                if let Some((owner, _, _, Some(menu))) = self.record(&key) {
                    let _ = self.call(&owner, &menu, MENU_IFACE, "AboutToShow", &(0i32,));
                    self.event(&owner, &menu, 0, "opened");
                }
                self.open = Some((key.clone(), serial));
                self.send_menu(&key, serial);
            }
            Msg::OpenSubmenu { key, id } => {
                if let Some((owner, _, _, Some(menu))) = self.record(&key) {
                    let _ = self.call(&owner, &menu, MENU_IFACE, "AboutToShow", &(id,));
                    self.event(&owner, &menu, id, "opened");
                    if let Some((k, serial)) = self.open.clone() {
                        if k == key {
                            self.send_menu(&key, serial);
                        }
                    }
                }
            }
            Msg::Choose { key, id } => {
                if let Some((owner, _, _, Some(menu))) = self.record(&key) {
                    self.event(&owner, &menu, id, "clicked");
                }
            }
            Msg::CloseMenu => {
                if let Some((key, _)) = self.open.take() {
                    if let Some((owner, _, _, Some(menu))) = self.record(&key) {
                        self.event(&owner, &menu, 0, "closed");
                    }
                }
                self.publish(|s| s.menu = None);
            }
        }
    }
}

/// Forward every signal matching `rule` as a message.
fn listen(conn: &Connection, rule: zbus::MatchRule<'static>, tx: Sender<Msg>, to_msg: fn(&zbus::Message) -> Option<Msg>) -> Result<(), String> {
    let messages = zbus::blocking::MessageIterator::for_match_rule(rule, conn, Some(256)).map_err(|e| format!("listen: {e}"))?;
    std::thread::Builder::new()
        .name("tray-signals".into())
        .spawn(move || {
            for m in messages {
                let Ok(m) = m else { break };
                if let Some(msg) = to_msg(&m) {
                    if tx.send(msg).is_err() {
                        break;
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}
fn source(m: &zbus::Message) -> Option<(String, String)> {
    let h = m.header();
    Some((h.sender()?.to_string(), h.path()?.to_string()))
}

/// Become the session's tray (on the bus at `address`, else the session bus). Fails, harmlessly, when another tray is
/// already there (for example when Nacre runs inside another desktop).
pub fn start(address: Option<&str>) -> Result<Tray, String> {
    let (tx, rx) = channel::<Msg>();
    let state: Arc<Mutex<State>> = Default::default();
    let registered: Arc<Mutex<Vec<String>>> = Default::default();
    let watcher = Watcher { tx: tx.clone(), registered: registered.clone() };
    let builder = match address {
        Some(a) => zbus::blocking::connection::Builder::address(a),
        None => zbus::blocking::connection::Builder::session(),
    }
    .map_err(|e| format!("bus: {e}"))?;
    let conn = builder.method_timeout(PATIENCE).serve_at(WATCHER_PATH, watcher).map_err(|e| format!("serve: {e}"))?.build().map_err(|e| format!("bus: {e}"))?;
    conn.request_name_with_flags(WATCHER, zbus::fdo::RequestNameFlags::DoNotQueue.into()).map_err(|e| format!("could not own {WATCHER}: {e}"))?;
    for iface in ITEM_IFACES {
        let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(iface).map_err(|e| e.to_string())?.build();
        listen(&conn, rule, tx.clone(), |m| source(m).map(|(owner, path)| Msg::ItemChanged { owner, path }))?;
    }
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(MENU_IFACE).map_err(|e| e.to_string())?.build();
    listen(&conn, rule, tx.clone(), |m| source(m).map(|(owner, path)| Msg::MenuChanged { owner, path }))?;
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.freedesktop.DBus").map_err(|e| e.to_string())?.member("NameOwnerChanged").map_err(|e| e.to_string())?.build();
    listen(&conn, rule, tx.clone(), |m| {
        let (name, old, new): (String, String, String) = m.body().deserialize().ok()?;
        (new.is_empty() && !old.is_empty() && name.starts_with(':')).then_some(Msg::Gone { name })
    })?;
    let mut host = Host { conn: conn.clone(), state: state.clone(), registered, records: vec![], roots: crate::iconload::theme_roots(&crate::iconload::icon_dirs()), open: None };
    std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || {
            host.emit("StatusNotifierHostRegistered", "");
            while let Ok(first) = rx.recv() {
                // a burst of "something changed" signals is read once
                let mut batch = vec![first];
                std::thread::sleep(Duration::from_millis(5));
                batch.extend(rx.try_iter().take(500));
                let mut done: Vec<(bool, String, String)> = vec![];
                for m in batch {
                    match &m {
                        Msg::ItemChanged { owner, path } | Msg::MenuChanged { owner, path } => {
                            let k = (matches!(m, Msg::ItemChanged { .. }), owner.clone(), path.clone());
                            if done.contains(&k) {
                                continue;
                            }
                            done.push(k);
                        }
                        _ => {}
                    }
                    host.handle(m);
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Tray { state, tx, seen: 0, external: Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn programs_without_a_name_are_called_after_their_binary() {
        assert_eq!(pretty_name("/usr/lib/vesktop/vesktop --flag"), Some("Vesktop".into()));
        assert_eq!(pretty_name("/usr/bin/electron"), None);
        assert_eq!(pretty_name(""), None);
    }
    #[test]
    fn labels_lose_their_keyboard_marks() {
        assert_eq!(plain_label("_Quit"), "Quit");
        assert_eq!(plain_label("Save __as__"), "Save _as_");
        assert_eq!(plain_label("a\nb\t"), "a b");
    }
    #[test]
    fn argb_pictures_become_premultiplied_and_empty_ones_are_ignored() {
        let pm = argb_to_pixmap(2, 1, &[255, 10, 20, 30, 128, 200, 100, 0]).unwrap();
        assert_eq!(pm.data(), [10, 20, 30, 255, 100, 50, 0, 128]);
        assert!(argb_to_pixmap(1, 1, &[0, 255, 255, 255]).is_none());
    }
}
