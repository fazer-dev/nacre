//! The secrets, on disk. One keyring ("login", the default one). Everything in it (labels, attributes, secrets) is
//! encrypted with AES-256-GCM. The key is either
//! - a random key in a file only you can read, next to the keyring (the default: the keyring opens by itself, and what is
//!   protected is the copying of the keyring file on its own, to a backup or by mistake), or
//! - made from a password you chose (PBKDF2): the keyring stays locked until it is given, and a program running as
//!   you cannot read it without.
//! Disk encryption protects both when the computer is lost.
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FILE: &str = "login.keyring";
const KEY_FILE: &str = "login.key";
const ITERATIONS: u32 = 200_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub label: String,
    pub attributes: BTreeMap<String, String>,
    pub secret: Vec<u8>,
    pub content_type: String,
    pub created: u64,
    pub modified: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Plain {
    next_id: u64,
    items: Vec<Item>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Kdf {
    salt: String,
    iterations: u32,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    version: u32,
    created: u64,
    kdf: Option<Kdf>,
    nonce: String,
    data: String,
}

#[derive(Debug, PartialEq)]
pub enum Error {
    Locked,
    WrongPassword,
    NoPassword,
    Missing,
    Io(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Locked => write!(f, "the keyring is locked"),
            Error::WrongPassword => write!(f, "that is not the keyring's password"),
            Error::NoPassword => write!(f, "the keyring has no password"),
            Error::Missing => write!(f, "no such item"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e.to_string())
    }
}

/// Where the keyring lives (GLASS_KEYRING_DIR for tests).
pub fn default_dir() -> PathBuf {
    std::env::var_os("GLASS_KEYRING_DIR").map(PathBuf::from).unwrap_or_else(|| glass_ui::settings::data_dir().join("keyring"))
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
fn b64(d: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(d)
}
fn unb64(s: &str) -> Result<Vec<u8>, Error> {
    base64::engine::general_purpose::STANDARD.decode(s).map_err(|e| Error::Io(e.to_string()))
}
fn from_password(password: &str, kdf: &Kdf) -> Result<[u8; 32], Error> {
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2::<hmac::Hmac<sha2::Sha256>>(password.as_bytes(), &unb64(&kdf.salt)?, kdf.iterations, &mut key).map_err(|e| Error::Io(e.to_string()))?;
    Ok(key)
}
/// Write a file only its owner can read, all at once (a crash leaves the old one or the new one).
fn write_private(path: &Path, data: &[u8]) -> Result<(), Error> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub struct Vault {
    dir: PathBuf,
    /// None: locked.
    key: Option<[u8; 32]>,
    kdf: Option<Kdf>,
    envelope_data: Option<(String, String)>,
    created: u64,
    plain: Plain,
}

impl Vault {
    /// Open the keyring in `dir` (made, empty, the first time). One with a password starts locked.
    pub fn open(dir: &Path) -> Result<Vault, Error> {
        let path = dir.join(FILE);
        if !path.exists() {
            let mut v = Vault { dir: dir.to_path_buf(), key: Some(Self::master_key(dir)?), kdf: None, envelope_data: None, created: now(), plain: Plain { next_id: 1, items: vec![] } };
            v.save()?;
            return Ok(v);
        }
        let env: Envelope = serde_json::from_slice(&std::fs::read(&path)?).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
        let mut v = Vault { dir: dir.to_path_buf(), key: None, kdf: env.kdf.clone(), envelope_data: Some((env.nonce, env.data)), created: env.created, plain: Plain::default() };
        if v.kdf.is_none() {
            let key = Self::master_key(dir)?;
            v.decrypt_with(key)?;
        }
        Ok(v)
    }
    fn master_key(dir: &Path) -> Result<[u8; 32], Error> {
        let path = dir.join(KEY_FILE);
        if let Ok(k) = std::fs::read(&path) {
            if let Ok(k) = <[u8; 32]>::try_from(k.as_slice()) {
                return Ok(k);
            }
        }
        let key = rand::random::<[u8; 32]>();
        write_private(&path, &key)?;
        Ok(key)
    }
    fn decrypt_with(&mut self, key: [u8; 32]) -> Result<(), Error> {
        let Some((nonce, data)) = &self.envelope_data else { return Ok(()) };
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| Error::Io(e.to_string()))?;
        let plain = cipher.decrypt(Nonce::from_slice(&unb64(nonce)?), unb64(data)?.as_slice()).map_err(|_| Error::WrongPassword)?;
        self.plain = serde_json::from_slice(&plain).map_err(|e| Error::Io(e.to_string()))?;
        self.key = Some(key);
        Ok(())
    }
    pub fn locked(&self) -> bool {
        self.key.is_none()
    }
    pub fn has_password(&self) -> bool {
        self.kdf.is_some()
    }
    pub fn created(&self) -> u64 {
        self.created
    }
    pub fn unlock(&mut self, password: &str) -> Result<(), Error> {
        let Some(kdf) = self.kdf.clone() else { return Ok(()) };
        self.decrypt_with(from_password(password, &kdf)?)
    }
    /// Forget the key and the secrets in memory (a keyring without a password cannot be locked: it opens by itself).
    pub fn lock(&mut self) -> Result<(), Error> {
        if self.kdf.is_none() {
            return Err(Error::NoPassword);
        }
        self.key = None;
        self.plain = Plain::default();
        Ok(())
    }
    /// Give the keyring a password (or, with an empty one, go back to opening by itself). `old` is needed when there is one.
    pub fn set_password(&mut self, old: &str, new: &str) -> Result<(), Error> {
        if self.locked() {
            self.unlock(old)?;
        } else if self.has_password() {
            let kdf = self.kdf.clone().unwrap();
            if from_password(old, &kdf)? != self.key.unwrap() {
                return Err(Error::WrongPassword);
            }
        }
        if new.is_empty() {
            self.kdf = None;
            self.key = Some(Self::master_key(&self.dir)?);
        } else {
            let kdf = Kdf { salt: b64(&rand::random::<[u8; 16]>()), iterations: ITERATIONS };
            self.key = Some(from_password(new, &kdf)?);
            self.kdf = Some(kdf);
        }
        self.save()
    }
    fn save(&mut self) -> Result<(), Error> {
        let key = self.key.ok_or(Error::Locked)?;
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| Error::Io(e.to_string()))?;
        let nonce = rand::random::<[u8; 12]>();
        let data = cipher.encrypt(Nonce::from_slice(&nonce), serde_json::to_vec(&self.plain).map_err(|e| Error::Io(e.to_string()))?.as_slice()).map_err(|e| Error::Io(e.to_string()))?;
        let env = Envelope { version: 1, created: self.created, kdf: self.kdf.clone(), nonce: b64(&nonce), data: b64(&data) };
        write_private(&self.dir.join(FILE), &serde_json::to_vec_pretty(&env).map_err(|e| Error::Io(e.to_string()))?)?;
        self.envelope_data = Some((env.nonce, env.data));
        Ok(())
    }

    pub fn items(&self) -> Result<&[Item], Error> {
        if self.locked() {
            return Err(Error::Locked);
        }
        Ok(&self.plain.items)
    }
    pub fn get(&self, id: u64) -> Result<&Item, Error> {
        self.items()?.iter().find(|i| i.id == id).ok_or(Error::Missing)
    }
    /// The items whose attributes include all of `attrs`.
    pub fn search(&self, attrs: &BTreeMap<String, String>) -> Result<Vec<&Item>, Error> {
        Ok(self.items()?.iter().filter(|i| attrs.iter().all(|(k, v)| i.attributes.get(k) == Some(v))).collect())
    }
    /// A new item; with `replace`, one with the same attributes is changed instead.
    pub fn create(&mut self, label: &str, attributes: BTreeMap<String, String>, secret: Vec<u8>, content_type: &str, replace: bool) -> Result<u64, Error> {
        if self.locked() {
            return Err(Error::Locked);
        }
        let t = now();
        if replace && !attributes.is_empty() {
            if let Some(item) = self.plain.items.iter_mut().find(|i| i.attributes == attributes) {
                (item.label, item.secret, item.content_type, item.modified) = (label.to_string(), secret, content_type.to_string(), t);
                let id = item.id;
                self.save()?;
                return Ok(id);
            }
        }
        let id = self.plain.next_id.max(1);
        self.plain.next_id = id + 1;
        self.plain.items.push(Item { id, label: label.to_string(), attributes, secret, content_type: content_type.to_string(), created: t, modified: t });
        self.save()?;
        Ok(id)
    }
    pub fn set_secret(&mut self, id: u64, secret: Vec<u8>, content_type: &str) -> Result<(), Error> {
        let item = self.plain.items.iter_mut().find(|i| i.id == id).ok_or(Error::Missing)?;
        (item.secret, item.content_type, item.modified) = (secret, content_type.to_string(), now());
        self.save()
    }
    pub fn set_label(&mut self, id: u64, label: &str) -> Result<(), Error> {
        let item = self.plain.items.iter_mut().find(|i| i.id == id).ok_or(Error::Missing)?;
        (item.label, item.modified) = (label.to_string(), now());
        self.save()
    }
    pub fn set_attributes(&mut self, id: u64, attributes: BTreeMap<String, String>) -> Result<(), Error> {
        let item = self.plain.items.iter_mut().find(|i| i.id == id).ok_or(Error::Missing)?;
        (item.attributes, item.modified) = (attributes, now());
        self.save()
    }
    pub fn delete(&mut self, id: u64) -> Result<(), Error> {
        if self.locked() {
            return Err(Error::Locked);
        }
        let before = self.plain.items.len();
        self.plain.items.retain(|i| i.id != id);
        if self.plain.items.len() == before {
            return Err(Error::Missing);
        }
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn attrs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }
    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nacre-keyring-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn secrets_are_kept_between_runs_and_not_readable_in_the_file() {
        let d = dir("keep");
        let mut v = Vault::open(&d).unwrap();
        let id = v.create("Mail", attrs(&[("application", "mail"), ("user", "ada")]), b"hunter2-secret".to_vec(), "text/plain", false).unwrap();
        v.create("Chat", attrs(&[("application", "chat")]), b"other".to_vec(), "text/plain", false).unwrap();
        drop(v);
        let on_disk = std::fs::read_to_string(d.join(FILE)).unwrap();
        assert!(!on_disk.contains("hunter2") && !on_disk.contains("Mail") && !on_disk.contains("ada"), "labels, attributes and secrets are all encrypted");
        let v = Vault::open(&d).unwrap();
        assert!(!v.locked());
        assert_eq!(v.get(id).unwrap().secret, b"hunter2-secret");
        assert_eq!(v.search(&attrs(&[("application", "mail")])).unwrap().len(), 1);
        assert_eq!(v.search(&attrs(&[("user", "ada"), ("application", "mail")])).unwrap().len(), 1);
        assert_eq!(v.search(&attrs(&[("application", "none")])).unwrap().len(), 0);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(d.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(d.join(KEY_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn replace_changes_the_item_with_the_same_attributes() {
        let d = dir("replace");
        let mut v = Vault::open(&d).unwrap();
        let a = v.create("Site", attrs(&[("url", "x")]), b"one".to_vec(), "text/plain", true).unwrap();
        let b = v.create("Site", attrs(&[("url", "x")]), b"two".to_vec(), "text/plain", true).unwrap();
        assert_eq!(a, b);
        assert_eq!(v.items().unwrap().len(), 1);
        assert_eq!(v.get(a).unwrap().secret, b"two");
        let c = v.create("Site", attrs(&[("url", "x")]), b"three".to_vec(), "text/plain", false).unwrap();
        assert_ne!(a, c, "without replace it is a second one");
        v.delete(a).unwrap();
        assert_eq!(v.get(a), Err(Error::Missing));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_password_locks_the_keyring_until_it_is_given() {
        let d = dir("password");
        let mut v = Vault::open(&d).unwrap();
        let id = v.create("Bank", attrs(&[("site", "bank")]), b"pin1234".to_vec(), "text/plain", false).unwrap();
        assert_eq!(v.lock(), Err(Error::NoPassword), "without a password it opens by itself");
        v.set_password("", "correct horse").unwrap();
        assert!(v.has_password() && !v.locked());
        v.lock().unwrap();
        assert_eq!(v.items().err(), Some(Error::Locked));
        assert_eq!(v.create("x", attrs(&[]), vec![], "text/plain", false), Err(Error::Locked));
        drop(v);
        // a new start finds it locked, and the file says nothing
        let mut v = Vault::open(&d).unwrap();
        assert!(v.locked());
        assert_eq!(v.unlock("wrong"), Err(Error::WrongPassword));
        assert!(v.locked());
        v.unlock("correct horse").unwrap();
        assert_eq!(v.get(id).unwrap().secret, b"pin1234");
        // changing it needs the old one
        assert_eq!(v.set_password("nope", "new one"), Err(Error::WrongPassword));
        v.set_password("correct horse", "new one").unwrap();
        v.lock().unwrap();
        assert_eq!(v.unlock("correct horse"), Err(Error::WrongPassword));
        v.unlock("new one").unwrap();
        // and with an empty new one it opens by itself again
        v.set_password("new one", "").unwrap();
        drop(v);
        let v = Vault::open(&d).unwrap();
        assert!(!v.locked() && !v.has_password() && v.get(id).is_ok());
        let _ = std::fs::remove_dir_all(d);
    }
}
