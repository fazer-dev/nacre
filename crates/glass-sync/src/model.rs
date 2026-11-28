//! What to keep in step, and when. Kept in `sync.json` in the settings folder.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The name of the Google Drive connection in rclone's settings.
pub const DRIVE: &str = "nacre-drive";

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Where {
    /// Google Drive itself (through rclone).
    #[default]
    Drive,
    /// A folder on this computer: one another program already syncs with Drive, an external disk, a network share.
    Folder,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Direction {
    /// From this computer to there.
    #[default]
    Up,
    /// From there to this computer.
    Down,
    /// Changes travel both ways.
    Both,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Every {
    Manual,
    Day,
    #[default]
    Week,
}
pub const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub id: u32,
    pub name: String,
    /// The folder on this computer.
    pub local: String,
    pub place: Where,
    /// The folder there: inside Drive ("Backups/Photos"), or a folder on this computer.
    pub remote: String,
    pub direction: Direction,
    /// One way only: what was removed at the source is removed at the destination too (and kept aside).
    pub mirror: bool,
    pub every: Every,
    /// 0: Monday.
    pub day: u8,
    pub hour: u8,
}
impl Default for Task {
    fn default() -> Task {
        Task { id: 0, name: String::new(), local: String::new(), place: Where::Drive, remote: String::new(), direction: Direction::Up, mirror: false, every: Every::Week, day: 6, hour: 12 }
    }
}

pub fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    match (p.strip_prefix('~'), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => PathBuf::from(home).join(rest.trim_start_matches('/')),
        _ => PathBuf::from(p),
    }
}
/// Is one folder the other, or inside it?
fn overlap(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (a, b) = (real(a), real(b));
    a.starts_with(&b) || b.starts_with(&a)
}

impl Task {
    /// The destination as rclone names it.
    pub fn there(&self) -> String {
        match self.place {
            Where::Drive => format!("{DRIVE}:{}", self.remote.trim().trim_matches('/')),
            Where::Folder => expand(&self.remote).display().to_string(),
        }
    }
    /// Why this cannot be run, if it cannot.
    pub fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("Give it a name".into());
        }
        let local = expand(&self.local);
        if !local.is_absolute() {
            return Some("Choose the folder on this computer".into());
        }
        // a whole home or disk is never what is meant, and mirroring into it would be a disaster
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let too_big = |p: &Path| p.parent().is_none() || p == home || home.starts_with(p);
        if too_big(&local) {
            return Some("Choose a folder inside your home folder, not all of it".into());
        }
        match self.place {
            Where::Drive => {
                if self.remote.trim().trim_matches('/').is_empty() {
                    return Some("Name the folder in Google Drive (it is made if it is not there)".into());
                }
                if self.remote.split('/').any(|part| part == "..") {
                    return Some("The Drive folder cannot contain \"..\"".into());
                }
            }
            Where::Folder => {
                let remote = expand(&self.remote);
                if !remote.is_absolute() {
                    return Some("Choose the other folder".into());
                }
                if too_big(&remote) {
                    return Some("The other folder cannot be a whole disk or your home folder".into());
                }
                if overlap(&local, &remote) {
                    return Some("The two folders cannot be the same, or one inside the other".into());
                }
            }
        }
        None
    }
    /// systemd's calendar expression, if it runs by itself.
    pub fn calendar(&self) -> Option<String> {
        let hour = self.hour.min(23);
        match self.every {
            Every::Manual => None,
            Every::Day => Some(format!("*-*-* {hour:02}:00:00")),
            Every::Week => Some(format!("{} *-*-* {hour:02}:00:00", DAYS[usize::from(self.day.min(6))])),
        }
    }
    pub fn schedule_words(&self) -> String {
        let at = format!("{:02}:00", self.hour.min(23));
        match self.every {
            Every::Manual => "Only when you run it".into(),
            Every::Day => format!("Every day at {at}"),
            Every::Week => format!("Every {} at {at}", ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][usize::from(self.day.min(6))]),
        }
    }
}

/// How the last run went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    /// Seconds since 1970.
    pub at: i64,
    pub ok: bool,
    pub words: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub tasks: Vec<Task>,
}
impl Book {
    pub fn load(config: &Path) -> Result<Book, String> {
        match std::fs::read_to_string(config.join("sync.json")) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| format!("sync.json cannot be read ({e}); it was left as it is")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Book::default()),
            Err(e) => Err(format!("sync.json cannot be read: {e}")),
        }
    }
    pub fn save(&self, config: &Path) -> Result<(), String> {
        std::fs::create_dir_all(config).map_err(|e| e.to_string())?;
        let tmp = config.join(format!("sync.json.tmp-{}", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(tmp, config.join("sync.json")).map_err(|e| e.to_string())
    }
    pub fn task(&self, id: u32) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }
    /// Add or replace; a new one (id 0) gets a number.
    pub fn keep(&mut self, mut t: Task) -> u32 {
        if t.id == 0 {
            t.id = self.tasks.iter().map(|x| x.id).max().unwrap_or(0) + 1;
        }
        let id = t.id;
        match self.tasks.iter_mut().find(|x| x.id == id) {
            Some(x) => *x = t,
            None => self.tasks.push(t),
        }
        id
    }
}

pub fn outcome_file(config: &Path, id: u32) -> PathBuf {
    config.join(format!("sync-last-{id}.json"))
}
pub fn last_outcome(config: &Path, id: u32) -> Option<Outcome> {
    serde_json::from_str(&std::fs::read_to_string(outcome_file(config, id)).ok()?).ok()
}
