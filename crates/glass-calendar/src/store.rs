//! Everything kept on this computer: calendars and events.
use crate::model::{Calendar, Event, LOCAL};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub calendars: Vec<Calendar>,
    pub events: Vec<Event>,
}

pub struct Store {
    pub data: Data,
    file: Option<PathBuf>,
}

/// Random bytes from the system.
pub fn random_bytes(n: usize) -> std::io::Result<Vec<u8>> {
    let mut v = vec![0; n];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut v)?;
    Ok(v)
}
/// A new event id.
pub fn new_id() -> String {
    const ABC: &[u8] = b"0123456789abcdefghijklmnopqrstuv";
    let bytes = random_bytes(26).unwrap_or_else(|_| {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        (0..26).map(|i| (t >> (i % 16 * 5)) as u8 ^ i).collect()
    });
    bytes.iter().map(|b| ABC[(b & 31) as usize] as char).collect()
}

/// Write a private file in one step.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(tmp, path)
}

impl Store {
    pub fn memory() -> Store {
        let mut s = Store { data: Data::default(), file: None };
        s.ensure_local();
        s
    }
    /// Read `file`. A file that cannot be understood is set aside, never overwritten; the message says so.
    pub fn open(file: PathBuf) -> (Store, Option<String>) {
        let mut problem = None;
        let mut keep = Some(file.clone());
        let data = match std::fs::read(&file) {
            Ok(b) => match serde_json::from_slice(&b) {
                Ok(d) => d,
                Err(e) => {
                    let stamp = chrono::Utc::now().timestamp();
                    let aside = file.with_extension(format!("broken-{stamp}"));
                    if std::fs::rename(&file, &aside).is_ok() {
                        problem = Some(format!("The calendar file was damaged ({e}); it was kept as {}", aside.display()));
                    } else {
                        problem = Some("The calendar file is damaged and cannot be set aside; changes will not be saved".into());
                        keep = None;
                    }
                    Data::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Data::default(),
            Err(e) => {
                problem = Some(format!("The calendar could not be read ({e}); changes will not be saved"));
                keep = None;
                Data::default()
            }
        };
        let mut s = Store { data, file: keep };
        s.ensure_local();
        (s, problem)
    }
    fn ensure_local(&mut self) {
        if !self.data.calendars.iter().any(|c| c.id == LOCAL) {
            self.data.calendars.insert(0, Calendar { id: LOCAL.into(), name: "On this computer".into(), color: [64, 156, 255], visible: true });
        }
    }
    pub fn save(&self) -> Result<(), String> {
        let Some(f) = &self.file else { return Ok(()) };
        let bytes = serde_json::to_vec_pretty(&self.data).map_err(|e| e.to_string())?;
        write_private(f, &bytes).map_err(|e| format!("The calendar could not be saved: {e}"))
    }
    pub fn calendar(&self, id: &str) -> Option<&Calendar> {
        self.data.calendars.iter().find(|c| c.id == id)
    }
    pub fn event(&self, calendar: &str, id: &str) -> Option<&Event> {
        self.data.events.iter().find(|e| e.calendar == calendar && e.id == id)
    }
    /// Add or change an event.
    pub fn put(&mut self, e: Event) {
        match self.data.events.iter().position(|x| x.calendar == e.calendar && x.id == e.id) {
            Some(i) => self.data.events[i] = e,
            None => self.data.events.push(e),
        }
    }
    /// Move an event to another calendar (a new event there, removed here).
    pub fn move_to(&mut self, from: &str, id: &str, mut e: Event) {
        self.remove(from, id);
        e.id = new_id();
        self.put(e);
    }
    pub fn remove(&mut self, calendar: &str, id: &str) {
        self.data.events.retain(|e| !(e.calendar == calendar && e.id == id));
    }
}
