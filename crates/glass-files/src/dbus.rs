//! `org.freedesktop.FileManager1`: the interface browsers, chat apps, editors and download managers use to "show in
//! folder". Firefox calls `ShowItems` for "Show in folder". Each request opens a Files window; the service exits after
//! it has been quiet for a while when D-Bus started it (a Nacre session keeps it running).
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const NAME: &str = "org.freedesktop.FileManager1";
pub const PATH: &str = "/org/freedesktop/FileManager1";
/// A request cannot open more windows than this.
const MOST: usize = 8;
const QUIET_EXIT: Duration = Duration::from_secs(60);

fn local(uris: &[String]) -> Vec<PathBuf> {
    uris.iter().filter(|u| u.starts_with("file://") || u.starts_with('/')).map(|u| glass_ui::mime::path_of(u)).filter(|p| p.is_absolute()).collect()
}
/// The argument lists of the windows to open.
pub fn windows(method: &str, uris: &[String]) -> Vec<Vec<String>> {
    let paths = local(uris);
    let s = |p: &PathBuf| p.display().to_string();
    match method {
        "ShowItems" => {
            // one window per folder, with all of its items selected
            let mut by: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
            for p in &paths {
                let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| p.clone());
                by.entry(dir).or_default().push(s(p));
            }
            by.into_values()
                .map(|v| {
                    // a folder to be shown must be selected in its parent, not opened
                    let mut args = vec!["--select".to_string()];
                    args.extend(v);
                    args
                })
                .take(MOST)
                .collect()
        }
        "ShowFolders" => paths.iter().take(MOST).map(|p| vec![s(p)]).collect(),
        "ShowItemProperties" => paths.iter().take(MOST).map(|p| vec!["--properties".to_string(), s(p)]).collect(),
        _ => vec![],
    }
}

struct Service {
    last: Arc<AtomicU64>,
    started: Instant,
}
impl Service {
    fn open(&self, method: &str, uris: &[String], startup_id: &str) {
        self.last.store(self.started.elapsed().as_secs(), Ordering::Relaxed);
        let program = std::env::var_os("GLASS_FILES_SPAWN").map(PathBuf::from).or_else(|| std::env::current_exe().ok()).unwrap_or_else(|| "glass-files".into());
        for args in windows(method, uris) {
            let mut c = std::process::Command::new(&program);
            c.args(&args).stdin(std::process::Stdio::null());
            if !startup_id.is_empty() {
                c.env("XDG_ACTIVATION_TOKEN", startup_id);
            }
            match c.spawn() {
                Ok(mut child) => {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                }
                Err(e) => eprintln!("glass-files: cannot open a window: {e}"),
            }
        }
    }
}

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl Service {
    fn show_folders(&self, uris: Vec<String>, startup_id: String) {
        self.open("ShowFolders", &uris, &startup_id);
    }
    fn show_items(&self, uris: Vec<String>, startup_id: String) {
        self.open("ShowItems", &uris, &startup_id);
    }
    fn show_item_properties(&self, uris: Vec<String>, startup_id: String) {
        self.open("ShowItemProperties", &uris, &startup_id);
    }
}

/// Serve until another file manager has the name (then there is nothing to do). Started by D-Bus it exits after a quiet
/// minute; with `GLASS_FILES_DBUS_PERSIST` (a Nacre session) it stays until the program that started it ends.
pub fn serve() -> Result<(), String> {
    let persist = std::env::var_os("GLASS_FILES_DBUS_PERSIST").is_some();
    let started = Instant::now();
    let last = Arc::new(AtomicU64::new(0));
    let connection = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.serve_at(PATH, Service { last: last.clone(), started }))
        .and_then(|b| b.build())
        .map_err(|e| format!("no session bus: {e}"))?;
    let flags = zbus::fdo::RequestNameFlags::DoNotQueue.into();
    match connection.request_name_with_flags(NAME, flags) {
        Ok(_) => {}
        Err(zbus::Error::NameTaken) => return Ok(()),
        Err(e) => return Err(format!("cannot provide {NAME}: {e}")),
    }
    println!("glass-files: serving {NAME}");
    let parent = std::os::unix::process::parent_id();
    loop {
        std::thread::sleep(Duration::from_secs(1));
        // started by a session: it ends with the session
        if persist && std::os::unix::process::parent_id() != parent {
            return Ok(());
        }
        // the session bus went away
        if connection.inner().is_closed() {
            return Ok(());
        }
        if !persist && started.elapsed().as_secs().saturating_sub(last.load(Ordering::Relaxed)) >= QUIET_EXIT.as_secs() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requests_become_windows() {
        let u = |s: &str| s.to_string();
        let w = windows("ShowItems", &[u("file:///home/a/Downloads/one%20file.pdf"), u("file:///home/a/Downloads/two.zip"), u("file:///tmp/x"), u("https://example.org/no")]);
        assert_eq!(w, vec![vec![u("--select"), u("/home/a/Downloads/one file.pdf"), u("/home/a/Downloads/two.zip")], vec![u("--select"), u("/tmp/x")]]);
        assert_eq!(windows("ShowFolders", &[u("file:///usr/share")]), vec![vec![u("/usr/share")]]);
        assert_eq!(windows("ShowItemProperties", &[u("file:///etc/hostname")]), vec![vec![u("--properties"), u("/etc/hostname")]]);
        assert!(windows("ShowItems", &[u("trash:///x")]).is_empty());
        let many: Vec<String> = (0..30).map(|i| format!("file:///d{i}/f")).collect();
        assert_eq!(windows("ShowItems", &many).len(), MOST);
    }
}
