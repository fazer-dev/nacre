//! Talking to the running keyring (`org.glass.Keyring`): for the Passwords and Keys window and Settings.
use std::collections::HashMap;
use zbus::blocking::Connection;

#[zbus::proxy(interface = "org.glass.Keyring", default_service = "org.freedesktop.secrets", default_path = "/org/glass/Keyring", gen_blocking = true)]
trait Keyring {
    fn status(&self) -> zbus::Result<(bool, bool, u32)>;
    #[allow(clippy::type_complexity)]
    fn list(&self) -> zbus::Result<Vec<(u64, String, HashMap<String, String>, u64, u64)>>;
    fn reveal(&self, id: u64) -> zbus::Result<Vec<u8>>;
    fn forget(&self, id: u64) -> zbus::Result<()>;
    fn add(&self, label: &str, attributes: HashMap<String, String>, secret: Vec<u8>) -> zbus::Result<u64>;
    fn unlock(&self, password: &str) -> zbus::Result<bool>;
    fn lock(&self) -> zbus::Result<bool>;
    fn set_password(&self, old: &str, new: &str) -> zbus::Result<()>;
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Status {
    pub locked: bool,
    pub has_password: bool,
    pub count: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub label: String,
    pub attributes: Vec<(String, String)>,
    pub created: u64,
    pub modified: u64,
}

pub struct Client {
    proxy: KeyringProxyBlocking<'static>,
}

impl Client {
    /// Connect to the keyring on the session bus (started by the bus if it is not running yet).
    pub fn connect() -> Result<Client, String> {
        let conn = Connection::session().map_err(|e| format!("no session bus: {e}"))?;
        let proxy = KeyringProxyBlocking::new(&conn).map_err(|e| e.to_string())?;
        let client = Client { proxy };
        if client.status().is_err() {
            // not running: start it (the bus would too, from its service file)
            {
                let _ = std::process::Command::new(crate::program()).arg("--daemon").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
            }
            for _ in 0..30 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if client.status().is_ok() {
                    break;
                }
            }
        }
        client.status().map(|_| client).map_err(|e| format!("the keyring is not running ({e})"))
    }
    pub fn status(&self) -> Result<Status, String> {
        self.proxy.status().map(|(locked, has_password, count)| Status { locked, has_password, count }).map_err(|e| e.to_string())
    }
    pub fn list(&self) -> Result<Vec<Entry>, String> {
        let mut v: Vec<Entry> = self
            .proxy
            .list()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|(id, label, attrs, created, modified)| {
                let mut attributes: Vec<_> = attrs.into_iter().collect();
                attributes.sort();
                Entry { id, label, attributes, created, modified }
            })
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.modified));
        Ok(v)
    }
    pub fn reveal(&self, id: u64) -> Result<String, String> {
        self.proxy.reveal(id).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| e.to_string())
    }
    pub fn forget(&self, id: u64) -> Result<(), String> {
        self.proxy.forget(id).map_err(|e| e.to_string())
    }
    pub fn add(&self, label: &str, name: &str, secret: &str) -> Result<u64, String> {
        let attrs = HashMap::from([("application".to_string(), "Passwords and Keys".to_string()), ("name".to_string(), name.to_string())]);
        self.proxy.add(label, attrs, secret.as_bytes().to_vec()).map_err(|e| e.to_string())
    }
    /// True when the password was right.
    pub fn unlock(&self, password: &str) -> Result<bool, String> {
        self.proxy.unlock(password).map_err(|e| e.to_string())
    }
    pub fn lock(&self) -> Result<bool, String> {
        self.proxy.lock().map_err(|e| e.to_string())
    }
    pub fn set_password(&self, old: &str, new: &str) -> Result<(), String> {
        self.proxy.set_password(old, new).map_err(|e| {
            let m = e.to_string();
            if m.contains("not the keyring's password") { "That is not the keyring's password".to_string() } else { m }
        })
    }
}
