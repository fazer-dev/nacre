//! Everything kept on this computer: calendars, events and what still has to be sent to Google.
use crate::model::{Calendar, Event, LOCAL, Pending};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// An event removed here that Google has not heard about yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Removed {
    pub calendar: String,
    pub id: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub calendars: Vec<Calendar>,
    pub events: Vec<Event>,
    pub removed: Vec<Removed>,
    /// Google's marker per calendar for "everything since".
    pub sync_tokens: BTreeMap<String, String>,
    pub last_sync: Option<chrono::DateTime<chrono::Utc>>,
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
/// A new event id in the alphabet Google accepts (a-v and digits), so the same id serves both sides and sending
/// an event twice cannot make two of it.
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
            self.data.calendars.insert(0, Calendar { id: LOCAL.into(), name: "On this computer".into(), color: [64, 156, 255], google: false, writable: true, visible: true, primary: false });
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
    fn is_google(&self, calendar: &str) -> bool {
        self.calendar(calendar).is_some_and(|c| c.google)
    }
    /// Add or change an event made here; Google calendars are told at the next sync.
    pub fn put(&mut self, mut e: Event) {
        let google = self.is_google(&e.calendar);
        match self.data.events.iter().position(|x| x.calendar == e.calendar && x.id == e.id) {
            Some(i) => {
                let old = &self.data.events[i];
                e.revision = old.revision + 1;
                e.pending = if !google { Pending::No } else if old.pending == Pending::Create { Pending::Create } else { Pending::Update };
                self.data.events[i] = e;
            }
            None => {
                e.revision += 1;
                e.pending = if google { Pending::Create } else { Pending::No };
                self.data.events.push(e);
            }
        }
    }
    /// Move an event to another calendar (a new event there, removed here).
    pub fn move_to(&mut self, from: &str, id: &str, mut e: Event) {
        self.remove(from, id);
        e.id = new_id();
        e.etag = None;
        e.series = None;
        e.link = None;
        e.pending = Pending::No;
        self.put(e);
    }
    pub fn remove(&mut self, calendar: &str, id: &str) {
        let Some(i) = self.data.events.iter().position(|x| x.calendar == calendar && x.id == id) else { return };
        let e = self.data.events.remove(i);
        // never sent: nothing to tell Google (if a send was under way, the sync notices and removes it there)
        if self.is_google(calendar) && e.pending != Pending::Create {
            self.data.removed.push(Removed { calendar: calendar.into(), id: id.into() });
        }
    }
    /// Remove every occurrence of a Google repeating event.
    pub fn remove_series(&mut self, calendar: &str, series: &str) {
        self.data.events.retain(|e| !(e.calendar == calendar && e.series.as_deref() == Some(series)));
        self.data.removed.push(Removed { calendar: calendar.into(), id: series.into() });
    }
    pub fn waiting(&self) -> usize {
        self.data.removed.len() + self.data.events.iter().filter(|e| e.pending != Pending::No).count()
    }
    /// Forget everything from Google (disconnecting). Unsent changes are kept as events on this computer.
    pub fn forget_google(&mut self) -> usize {
        let google: Vec<String> = self.data.calendars.iter().filter(|c| c.google).map(|c| c.id.clone()).collect();
        let mut kept = 0;
        for e in &mut self.data.events {
            if google.contains(&e.calendar) && e.pending != Pending::No {
                e.calendar = LOCAL.into();
                e.id = new_id();
                e.pending = Pending::No;
                e.series = None;
                e.etag = None;
                kept += 1;
            }
        }
        self.data.events.retain(|e| !google.contains(&e.calendar));
        self.data.calendars.retain(|c| !c.google);
        self.data.removed.clear();
        self.data.sync_tokens.clear();
        self.data.last_sync = None;
        kept
    }
}
