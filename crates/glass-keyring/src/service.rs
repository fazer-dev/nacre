//! The freedesktop Secret Service (`org.freedesktop.secrets`) on the session bus: what libsecret, and so browsers,
//! network and chat programs, use to keep passwords. Paths follow the specification: the default collection is
//! `/org/freedesktop/secrets/collection/login` (also `/aliases/default`), its items are numbered below it.
//! `org.glass.Keyring` on `/org/glass/Keyring` is for the manager window and Settings (list, forget, lock, password).
use crate::crypto::{Cipher, DH, PLAIN};
use crate::store::{Error, Vault};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use zbus::fdo;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Type, Value};
use zbus::{interface, Connection, ObjectServer};

pub const NAME: &str = "org.freedesktop.secrets";
pub const MANAGE: &str = "/org/glass/Keyring";
const ROOT: &str = "/org/freedesktop/secrets";
const COLLECTION: &str = "/org/freedesktop/secrets/collection/login";
const ALIAS: &str = "/org/freedesktop/secrets/aliases/default";
const LABEL: &str = "org.freedesktop.Secret.Item.Label";
const ATTRIBUTES: &str = "org.freedesktop.Secret.Item.Attributes";
const NONE: &str = "/";

/// A secret on the bus: (session, parameters, value, content type).
#[derive(Debug, Serialize, Deserialize, Type)]
pub struct Secret {
    pub session: OwnedObjectPath,
    pub parameters: Vec<u8>,
    pub value: Vec<u8>,
    pub content_type: String,
}

fn path(p: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(p.to_string()).expect("a valid object path")
}
fn item_path(id: u64) -> OwnedObjectPath {
    path(&format!("{COLLECTION}/{id}"))
}
fn item_id(p: &str) -> Option<u64> {
    p.strip_prefix(COLLECTION)?.strip_prefix('/')?.parse().ok()
}
fn failed(e: Error) -> fdo::Error {
    match e {
        Error::Locked => fdo::Error::AccessDenied("org.freedesktop.Secret.Error.IsLocked".into()),
        Error::Missing => fdo::Error::Failed("org.freedesktop.Secret.Error.NoSuchObject".into()),
        other => fdo::Error::Failed(other.to_string()),
    }
}

/// What every object of the service shares.
pub struct Shared {
    vault: Mutex<Vault>,
    sessions: Mutex<HashMap<String, Cipher>>,
    counter: AtomicU64,
}
impl Shared {
    pub fn new(vault: Vault) -> Arc<Shared> {
        Arc::new(Shared { vault: Mutex::new(vault), sessions: Mutex::new(HashMap::new()), counter: AtomicU64::new(1) })
    }
    fn next(&self) -> u64 {
        self.counter.fetch_add(1, Ordering::SeqCst)
    }
    fn vault(&self) -> std::sync::MutexGuard<'_, Vault> {
        self.vault.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn cipher(&self, session: &str) -> Result<Cipher, fdo::Error> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(session).cloned().ok_or_else(|| fdo::Error::Failed("org.freedesktop.Secret.Error.NoSession".into()))
    }
    fn items_where(&self, attrs: &HashMap<String, String>) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
        let attrs: BTreeMap<String, String> = attrs.clone().into_iter().collect();
        let v = self.vault();
        // (a locked keyring cannot say what is in it)
        (v.search(&attrs).map(|items| items.iter().map(|i| item_path(i.id)).collect()).unwrap_or_default(), vec![])
    }
}

fn attributes_of(props: &HashMap<String, OwnedValue>) -> BTreeMap<String, String> {
    props.get(ATTRIBUTES).and_then(|v| HashMap::<String, String>::try_from(v.clone()).ok()).map(|m| m.into_iter().collect()).unwrap_or_default()
}
fn label_of(props: &HashMap<String, OwnedValue>) -> String {
    props.get(LABEL).and_then(|v| String::try_from(v.clone()).ok()).unwrap_or_default()
}

// ------------------------------------------------------------------ the service

pub struct Service(pub Arc<Shared>);

#[interface(name = "org.freedesktop.Secret.Service")]
impl Service {
    async fn open_session(&self, algorithm: &str, input: Value<'_>, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<(OwnedValue, OwnedObjectPath)> {
        let (output, cipher) = match algorithm {
            PLAIN => (Value::from(""), Cipher::Plain),
            DH => {
                let theirs = Vec::<u8>::try_from(input).map_err(|_| fdo::Error::InvalidArgs("the key must be bytes".into()))?;
                let (public, cipher) = Cipher::exchange(&theirs).ok_or_else(|| fdo::Error::InvalidArgs("that is not a usable key".into()))?;
                (Value::from(public), cipher)
            }
            other => return Err(fdo::Error::NotSupported(format!("{other} is not offered"))),
        };
        let p = path(&format!("{ROOT}/session/s{}", self.0.next()));
        self.0.sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(p.to_string(), cipher);
        server.at(&p, Session(self.0.clone(), p.to_string())).await?;
        Ok((OwnedValue::try_from(output).map_err(|e| fdo::Error::Failed(e.to_string()))?, p))
    }
    async fn create_collection(&self, _properties: HashMap<String, OwnedValue>, alias: &str) -> fdo::Result<(OwnedObjectPath, OwnedObjectPath)> {
        if matches!(alias, "default" | "login" | "") {
            Ok((path(COLLECTION), path(NONE)))
        } else {
            Err(fdo::Error::NotSupported("there is one keyring".into()))
        }
    }
    fn search_items(&self, attributes: HashMap<String, String>) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
        self.0.items_where(&attributes)
    }
    async fn unlock(&self, objects: Vec<OwnedObjectPath>, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<(Vec<OwnedObjectPath>, OwnedObjectPath)> {
        if !self.0.vault().locked() {
            return Ok((objects, path(NONE)));
        }
        let p = path(&format!("{ROOT}/prompt/u{}", self.0.next()));
        server.at(&p, Prompt(self.0.clone(), p.to_string(), objects)).await?;
        Ok((vec![], p))
    }
    fn lock(&self, objects: Vec<OwnedObjectPath>) -> (Vec<OwnedObjectPath>, OwnedObjectPath) {
        // (a keyring with a password is locked; one without cannot be)
        if self.0.vault().lock().is_ok() {
            (objects, path(NONE))
        } else {
            (vec![], path(NONE))
        }
    }
    fn get_secrets(&self, items: Vec<OwnedObjectPath>, session: OwnedObjectPath) -> fdo::Result<HashMap<OwnedObjectPath, Secret>> {
        let cipher = self.0.cipher(&session)?;
        let v = self.0.vault();
        let mut out = HashMap::new();
        for p in items {
            let Some(item) = item_id(&p).and_then(|id| v.get(id).ok()) else { continue };
            let (parameters, value) = cipher.seal(&item.secret);
            out.insert(p, Secret { session: session.clone(), parameters, value, content_type: item.content_type.clone() });
        }
        Ok(out)
    }
    fn read_alias(&self, name: &str) -> OwnedObjectPath {
        path(if name == "default" { COLLECTION } else { NONE })
    }
    fn set_alias(&self, _name: &str, _collection: OwnedObjectPath) {}
    #[zbus(property)]
    fn collections(&self) -> Vec<OwnedObjectPath> {
        vec![path(COLLECTION)]
    }
}

// ------------------------------------------------------------------ the collection and its items

pub struct Collection(pub Arc<Shared>);

#[interface(name = "org.freedesktop.Secret.Collection")]
impl Collection {
    fn delete(&self) -> fdo::Result<OwnedObjectPath> {
        Err(fdo::Error::NotSupported("the keyring cannot be deleted".into()))
    }
    fn search_items(&self, attributes: HashMap<String, String>) -> Vec<OwnedObjectPath> {
        self.0.items_where(&attributes).0
    }
    async fn create_item(&self, properties: HashMap<String, OwnedValue>, secret: Secret, replace: bool, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<(OwnedObjectPath, OwnedObjectPath)> {
        let cipher = self.0.cipher(&secret.session)?;
        let value = cipher.open(&secret.parameters, &secret.value).ok_or_else(|| fdo::Error::InvalidArgs("the secret could not be decrypted".into()))?;
        let (id, fresh) = {
            let mut v = self.0.vault();
            let known: Vec<u64> = v.items().map(|i| i.iter().map(|i| i.id).collect()).unwrap_or_default();
            let id = v.create(&label_of(&properties), attributes_of(&properties), value, if secret.content_type.is_empty() { "text/plain" } else { &secret.content_type }, replace).map_err(failed)?;
            (id, !known.contains(&id))
        };
        if fresh {
            server.at(&item_path(id), Item(self.0.clone(), id)).await?;
        }
        Ok((item_path(id), path(NONE)))
    }
    #[zbus(property)]
    fn items(&self) -> Vec<OwnedObjectPath> {
        self.0.vault().items().map(|i| i.iter().map(|i| item_path(i.id)).collect()).unwrap_or_default()
    }
    #[zbus(property)]
    fn label(&self) -> String {
        "Login".into()
    }
    #[zbus(property)]
    fn locked(&self) -> bool {
        self.0.vault().locked()
    }
    #[zbus(property)]
    fn created(&self) -> u64 {
        self.0.vault().created()
    }
    #[zbus(property)]
    fn modified(&self) -> u64 {
        self.0.vault().items().ok().and_then(|i| i.iter().map(|i| i.modified).max()).unwrap_or_else(|| self.0.vault().created())
    }
}

pub struct Item(pub Arc<Shared>, pub u64);

#[interface(name = "org.freedesktop.Secret.Item")]
impl Item {
    async fn delete(&self, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<OwnedObjectPath> {
        self.0.vault().delete(self.1).map_err(failed)?;
        server.remove::<Item, _>(&item_path(self.1)).await?;
        Ok(path(NONE))
    }
    fn get_secret(&self, session: OwnedObjectPath) -> fdo::Result<Secret> {
        let cipher = self.0.cipher(&session)?;
        let v = self.0.vault();
        let item = v.get(self.1).map_err(failed)?;
        let (parameters, value) = cipher.seal(&item.secret);
        Ok(Secret { session, parameters, value, content_type: item.content_type.clone() })
    }
    fn set_secret(&self, secret: Secret) -> fdo::Result<()> {
        let cipher = self.0.cipher(&secret.session)?;
        let value = cipher.open(&secret.parameters, &secret.value).ok_or_else(|| fdo::Error::InvalidArgs("the secret could not be decrypted".into()))?;
        self.0.vault().set_secret(self.1, value, &secret.content_type).map_err(failed)
    }
    #[zbus(property)]
    fn locked(&self) -> bool {
        self.0.vault().locked()
    }
    #[zbus(property)]
    fn attributes(&self) -> HashMap<String, String> {
        self.0.vault().get(self.1).map(|i| i.attributes.clone().into_iter().collect()).unwrap_or_default()
    }
    #[zbus(property)]
    fn set_attributes(&self, attributes: HashMap<String, String>) -> zbus::Result<()> {
        self.0.vault().set_attributes(self.1, attributes.into_iter().collect()).map_err(|e| zbus::Error::Failure(e.to_string()))
    }
    #[zbus(property)]
    fn label(&self) -> String {
        self.0.vault().get(self.1).map(|i| i.label.clone()).unwrap_or_default()
    }
    #[zbus(property)]
    fn set_label(&self, label: String) -> zbus::Result<()> {
        self.0.vault().set_label(self.1, &label).map_err(|e| zbus::Error::Failure(e.to_string()))
    }
    #[zbus(property)]
    fn created(&self) -> u64 {
        self.0.vault().get(self.1).map(|i| i.created).unwrap_or(0)
    }
    #[zbus(property)]
    fn modified(&self) -> u64 {
        self.0.vault().get(self.1).map(|i| i.modified).unwrap_or(0)
    }
}

// ------------------------------------------------------------------ sessions and prompts

pub struct Session(Arc<Shared>, String);

#[interface(name = "org.freedesktop.Secret.Session")]
impl Session {
    async fn close(&self, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<()> {
        self.0.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.1);
        server.remove::<Session, _>(&path(&self.1)).await?;
        Ok(())
    }
}

/// A question to the person: for the password of a locked keyring. The window that asks is `glass-keyring --ask`.
pub struct Prompt(Arc<Shared>, String, Vec<OwnedObjectPath>);

#[interface(name = "org.freedesktop.Secret.Prompt")]
impl Prompt {
    async fn prompt(&self, _window_id: &str, #[zbus(connection)] conn: &Connection) -> fdo::Result<()> {
        let (shared, me, objects, conn) = (self.0.clone(), self.1.clone(), self.2.clone(), conn.clone());
        std::thread::spawn(move || {
            let child = std::process::Command::new(crate::program()).arg("--ask").spawn().ok();
            let mut child = child;
            let unlocked = loop {
                if !shared.vault().locked() {
                    break true;
                }
                if child.as_mut().is_none_or(|c| c.try_wait().ok().flatten().is_some()) {
                    // the window went away (it may have unlocked it just now)
                    break !shared.vault().locked();
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            };
            let result = if unlocked { Value::from(objects) } else { Value::from(Vec::<OwnedObjectPath>::new()) };
            if let Ok(emitter) = SignalEmitter::new(&conn, path(&me)) {
                let _ = zbus::block_on(Prompt::completed(&emitter, !unlocked, result));
            }
        });
        Ok(())
    }
    async fn dismiss(&self, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<()> {
        server.remove::<Prompt, _>(&path(&self.1)).await?;
        Ok(())
    }
    #[zbus(signal)]
    async fn completed(emitter: &SignalEmitter<'_>, dismissed: bool, result: Value<'_>) -> zbus::Result<()>;
}

// ------------------------------------------------------------------ for the manager window and Settings

pub struct Manage(pub Arc<Shared>);

#[interface(name = "org.glass.Keyring")]
impl Manage {
    /// (locked, has a password, number of items)
    fn status(&self) -> (bool, bool, u32) {
        let v = self.0.vault();
        (v.locked(), v.has_password(), v.items().map(|i| i.len() as u32).unwrap_or(0))
    }
    /// (id, label, attributes, created, modified), newest first.
    fn list(&self) -> Vec<(u64, String, HashMap<String, String>, u64, u64)> {
        let v = self.0.vault();
        let mut items: Vec<_> = v.items().map(|i| i.iter().map(|i| (i.id, i.label.clone(), i.attributes.clone().into_iter().collect(), i.created, i.modified)).collect()).unwrap_or_default();
        items.sort_by_key(|i: &(u64, String, HashMap<String, String>, u64, u64)| std::cmp::Reverse(i.4));
        items
    }
    fn reveal(&self, id: u64) -> fdo::Result<Vec<u8>> {
        self.0.vault().get(id).map(|i| i.secret.clone()).map_err(failed)
    }
    async fn forget(&self, id: u64, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<()> {
        self.0.vault().delete(id).map_err(failed)?;
        let _ = server.remove::<Item, _>(&item_path(id)).await;
        Ok(())
    }
    async fn add(&self, label: &str, attributes: HashMap<String, String>, secret: Vec<u8>, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<u64> {
        let id = self.0.vault().create(label, attributes.into_iter().collect(), secret, "text/plain", false).map_err(failed)?;
        server.at(&item_path(id), Item(self.0.clone(), id)).await?;
        Ok(id)
    }
    async fn unlock(&self, password: &str, #[zbus(object_server)] server: &ObjectServer) -> fdo::Result<bool> {
        match self.0.vault().unlock(password) {
            Ok(()) => {}
            Err(Error::WrongPassword) => return Ok(false),
            Err(e) => return Err(failed(e)),
        }
        register_items(&self.0, server).await;
        Ok(true)
    }
    fn lock(&self) -> bool {
        self.0.vault().lock().is_ok()
    }
    /// With an empty `new`, the keyring goes back to opening by itself.
    fn set_password(&self, old: &str, new: &str) -> fdo::Result<()> {
        self.0.vault().set_password(old, new).map_err(failed)
    }
}

/// Put the items on the bus (at the start, and after an unlock).
async fn register_items(shared: &Arc<Shared>, server: &ObjectServer) {
    let ids: Vec<u64> = shared.vault().items().map(|i| i.iter().map(|i| i.id).collect()).unwrap_or_default();
    for id in ids {
        let _ = server.at(&item_path(id), Item(shared.clone(), id)).await;
    }
}

/// Serve the keyring until the session ends.
pub fn run(dir: &std::path::Path) -> Result<(), String> {
    let vault = Vault::open(dir).map_err(|e| format!("the keyring at {}: {e}", dir.display()))?;
    let shared = Shared::new(vault);
    zbus::block_on(async {
        let conn = zbus::connection::Builder::session()
            .map_err(|e| format!("session bus: {e}"))?
            .name(NAME)
            .map_err(|e| format!("{NAME}: {e}"))?
            .serve_at(ROOT, Service(shared.clone()))
            .and_then(|b| b.serve_at(COLLECTION, Collection(shared.clone())))
            .and_then(|b| b.serve_at(ALIAS, Collection(shared.clone())))
            .and_then(|b| b.serve_at(MANAGE, Manage(shared.clone())))
            .map_err(|e| format!("serving: {e}"))?
            .build()
            .await
            .map_err(|e| format!("another keyring may already be running ({e})"))?;
        register_items(&shared, conn.object_server()).await;
        println!("keyring: serving {NAME} from {}", dir.display());
        // it ends with the session: when the bus has gone, so does the keyring
        let watch = conn.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            if zbus::block_on(watch.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetId", &())).is_err() {
                std::process::exit(0);
            }
        });
        std::future::pending::<()>().await;
        Ok(())
    })
}
