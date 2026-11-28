//! The list of things to fix, kept in `feedback.json` in the Glass configuration folder. Every change is made under a
//! lock on the latest copy on disk, so the app and the command line never undo each other's work.
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Open,
    Done,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: u64,
    pub text: String,
    /// Seconds since 1970.
    pub created: i64,
    pub status: Status,
    /// What was done about it (written by whoever fixed it).
    pub reply: String,
}

#[derive(Clone, Debug)]
pub struct Book {
    pub file: PathBuf,
}

impl Book {
    /// The user's own list.
    pub fn standard() -> Book {
        Book { file: glass_ui::settings::config_dir().join("feedback.json") }
    }
    /// The items on disk. A damaged file is set aside (never overwritten) and reported.
    pub fn read(&self) -> Result<Vec<Item>, String> {
        match std::fs::read(&self.file) {
            Ok(b) => serde_json::from_slice(&b).or_else(|e| {
                let stamp = chrono::Utc::now().timestamp();
                let aside = self.file.with_extension(format!("broken-{stamp}"));
                std::fs::rename(&self.file, &aside).map_err(|x| format!("The feedback file is damaged ({e}) and cannot be set aside: {x}"))?;
                Err(format!("The feedback file was damaged ({e}); it was kept as {}", aside.display()))
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(format!("The feedback could not be read: {e}")),
        }
    }
    /// Change the list: read, apply, write, all under the lock. Returns the new list.
    pub fn change(&self, apply: impl FnOnce(&mut Vec<Item>)) -> Result<Vec<Item>, String> {
        let fail = |e: std::io::Error| format!("The feedback could not be saved: {e}");
        let dir = self.file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(fail)?;
        let lock = std::fs::File::create(self.file.with_extension("lock")).map_err(fail)?;
        lock.lock().map_err(fail)?;
        let mut items = self.read()?;
        apply(&mut items);
        let tmp = self.file.with_extension(format!("tmp-{}", std::process::id()));
        let mut f = std::fs::File::create(&tmp).map_err(fail)?;
        f.write_all(&serde_json::to_vec_pretty(&items).map_err(|e| e.to_string())?).map_err(fail)?;
        f.sync_all().map_err(fail)?;
        std::fs::rename(tmp, &self.file).map_err(fail)?;
        Ok(items)
    }
    pub fn add(&self, text: &str) -> Result<Vec<Item>, String> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return self.read();
        }
        self.change(|items| {
            let id = items.iter().map(|i| i.id).max().unwrap_or(0) + 1;
            items.push(Item { id, text, created: chrono::Utc::now().timestamp(), ..Default::default() });
        })
    }
    /// Mark an item fixed (or open again), saying what was done. False: there is no such item.
    pub fn set_status(&self, id: u64, status: Status, reply: Option<&str>) -> Result<bool, String> {
        let mut found = false;
        self.change(|items| {
            if let Some(i) = items.iter_mut().find(|i| i.id == id) {
                i.status = status;
                if let Some(r) = reply {
                    i.reply = r.trim().to_string();
                }
                found = true;
            }
        })?;
        Ok(found)
    }
}
