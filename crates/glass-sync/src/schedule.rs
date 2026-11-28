//! Running tasks by themselves: one systemd user timer each, so they happen with the app closed, and a run missed while
//! the computer was off happens when it is next on.
use crate::model::Task;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug)]
pub struct Scheduler {
    /// Where user units live.
    pub units: PathBuf,
    pub systemctl: PathBuf,
    /// This program, as the timer runs it.
    pub program: PathBuf,
}
impl Default for Scheduler {
    fn default() -> Scheduler {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))).unwrap_or_default();
        Scheduler { units: config.join("systemd/user"), systemctl: std::env::var_os("NACRE_SYSTEMCTL").map_or_else(|| "systemctl".into(), PathBuf::from), program: std::env::current_exe().unwrap_or_else(|_| "glass-sync".into()) }
    }
}
fn unit(id: u32) -> String {
    format!("nacre-sync-{id}")
}
/// One line, with what systemd would read as its own escaped.
fn plain(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect::<String>().replace('%', "%%")
}
impl Scheduler {
    fn ctl(&self, args: &[&str]) -> Result<(), String> {
        let out = Command::new(&self.systemctl).arg("--user").args(args).stdin(Stdio::null()).output().map_err(|e| format!("systemctl: {e}"))?;
        if out.status.success() { Ok(()) } else { Err(format!("The schedule could not be set: {}", String::from_utf8_lossy(&out.stderr).trim())) }
    }
    pub fn files(&self, id: u32) -> (PathBuf, PathBuf) {
        (self.units.join(format!("{}.service", unit(id))), self.units.join(format!("{}.timer", unit(id))))
    }
    pub fn service_text(&self, t: &Task) -> String {
        let program = plain(&self.program.display().to_string()).replace('\\', "\\\\").replace('"', "\\\"");
        format!("# Written by Nacre Cloud Sync\n[Unit]\nDescription=Cloud Sync: {}\nAfter=network-online.target\n\n[Service]\nType=oneshot\nExecStart=\"{program}\" --run {}\nNice=10\n", plain(&t.name), t.id)
    }
    pub fn timer_text(&self, t: &Task, calendar: &str) -> String {
        format!("# Written by Nacre Cloud Sync\n[Unit]\nDescription=Cloud Sync schedule: {}\n\n[Timer]\nOnCalendar={calendar}\nPersistent=true\nRandomizedDelaySec=120\n\n[Install]\nWantedBy=timers.target\n", plain(&t.name))
    }
    /// Make the timer match the task (removing it for one run only by hand).
    pub fn apply(&self, t: &Task) -> Result<(), String> {
        let Some(calendar) = t.calendar() else { return self.remove(t.id) };
        let (service, timer) = self.files(t.id);
        std::fs::create_dir_all(&self.units).map_err(|e| e.to_string())?;
        let write = |p: &Path, text: String| std::fs::write(p, text).map_err(|e| format!("{}: {e}", p.display()));
        write(&service, self.service_text(t))?;
        write(&timer, self.timer_text(t, &calendar))?;
        let name = format!("{}.timer", unit(t.id));
        self.ctl(&["daemon-reload"])?;
        self.ctl(&["enable", &name])?;
        // restarted so that a changed time takes effect
        self.ctl(&["restart", &name])
    }
    pub fn remove(&self, id: u32) -> Result<(), String> {
        let (service, timer) = self.files(id);
        if !timer.exists() && !service.exists() {
            return Ok(());
        }
        let stopped = self.ctl(&["disable", "--now", &format!("{}.timer", unit(id))]);
        let _ = std::fs::remove_file(timer);
        let _ = std::fs::remove_file(service);
        stopped.and_then(|()| self.ctl(&["daemon-reload"]))
    }
}
