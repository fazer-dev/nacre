//! Settings → Software Updates: what can be updated (system packages, the AUR, Flatpak), checking by itself once a day
//! if asked, and starting the update in a terminal where it can be watched and the password typed.
use super::*;
use super::settings_ui::row_h;
use glass_pkg::{Package, Source, System, Updates};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

const DAY: u64 = 24 * 60 * 60;

#[derive(Default)]
pub struct UpdatesState {
    /// How the computer is asked; none until the session says it may be (tests give a stand-in).
    system: Option<Arc<dyn System>>,
    pub result: Option<Updates>,
    rx: Option<Receiver<Updates>>,
    /// The check under way was started by the clock, not by the user: say what it found.
    by_itself: bool,
}

impl UpdatesState {
    /// The computer, when this session may ask it things.
    pub(super) fn system(&self) -> Option<Arc<dyn System>> {
        self.system.clone()
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
fn ago(then: u64) -> String {
    let s = now().saturating_sub(then);
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..DAY => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / DAY),
    }
}
fn count(n: usize) -> String {
    format!("{n} update{}", if n == 1 { "" } else { "s" })
}

impl Desktop {
    pub fn set_package_system(&mut self, system: Arc<dyn System>) {
        self.updates.system = Some(system);
    }
    pub fn checking_updates(&self) -> bool {
        self.updates.rx.is_some()
    }
    pub fn check_updates(&mut self, by_itself: bool) {
        let Some(system) = self.updates.system.clone() else { return };
        if self.updates.rx.is_some() || self.indexing {
            return;
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(glass_pkg::updates(system.as_ref(), &glass_ui::settings::cache_dir().join("checkdb")));
        });
        (self.updates.rx, self.updates.by_itself) = (Some(rx), by_itself);
    }
    /// Take in a finished check, and start the daily one when it is due.
    pub(super) fn tick_updates(&mut self) {
        if let Some(rx) = &self.updates.rx {
            match rx.try_recv() {
                Ok(found) => {
                    self.updates.rx = None;
                    self.settings.updates_checked = now();
                    self.settings_dirty = true;
                    let n = found.packages.len();
                    if self.updates.by_itself && n > 0 {
                        self.notify(&format!("{} available", count(n)), "Open Settings → Software Updates to see them.");
                    }
                    self.updates.result = Some(found);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.updates.rx = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        } else if self.settings.updates_daily && !self.kiosk && now().saturating_sub(self.settings.updates_checked) >= DAY {
            self.check_updates(true);
        }
    }
    pub(super) fn page_updates(&mut self, c: &mut Canvas) {
        // looking at the page checks, when nothing has been looked up yet
        if self.updates.result.is_none() {
            self.check_updates(false);
        }
        let checking = self.checking_updates();
        let found = self.updates.result.clone();
        let headline = match &found {
            _ if self.updates.system.is_none() => "Updates are checked in the Nacre session".to_string(),
            _ if checking => "Checking…".into(),
            Some(u) if u.packages.is_empty() => "Everything is up to date".into(),
            Some(u) => format!("{} available", count(u.packages.len())),
            None => "Not checked yet".into(),
        };
        let when = if self.settings.updates_checked == 0 { String::new() } else { format!("Last checked {}", ago(self.settings.updates_checked)) };
        self.card(c, row_h() * 2.0);
        if self.row_button(c, &headline, &when, "Check now", false) {
            self.check_updates(false);
        }
        let v = self.row_toggle(c, "Check every day", "Tells you what is new; installs nothing by itself", self.settings.updates_daily);
        if v != self.settings.updates_daily {
            self.settings.updates_daily = v;
            self.settings_dirty = true;
        }
        let Some(found) = found else { return self.updates_store(c) };
        for note in &found.notes {
            let note = c.ellipsize(note, 12.0, false, self.sp.w - 24.0);
            c.text(self.sp.x + 8.0, self.sp.y + 14.0, &note, 12.0, false, [235, 160, 60, 255]);
            self.sp.y += 22.0;
        }
        let (flat, system): (Vec<&Package>, Vec<&Package>) = found.packages.iter().partition(|p| p.source == Source::Flatpak);
        for (list, title, flatpak) in [(system, "System packages", false), (flat, "Flatpak applications", true)] {
            if list.is_empty() {
                continue;
            }
            self.caption(c, &format!("{title} ({})", list.len()));
            self.card(c, row_h() * (list.len() + 1) as f32);
            let sub = if flatpak { "Opens a terminal window" } else { "In a terminal: watch it and type your password" };
            if self.row_button(c, if flatpak { "Update the applications" } else { "Update the system" }, sub, "Update…", true) {
                let change = if flatpak {
                    Some(glass_pkg::update_flatpaks())
                } else {
                    self.updates.system.as_ref().map(|s| glass_pkg::update_system(s.as_ref()))
                };
                // fixed words only (the program and its options), nothing from the list
                if let Some(change) = change {
                    self.run_in_terminal(&change.argv.join(" "));
                }
            }
            for p in list {
                let r = Rect::new(self.sp.x, self.sp.ry, self.sp.w, row_h());
                if !self.visible(r) {
                    self.sp.ry += row_h();
                    self.sp.first = false;
                    continue;
                }
                let change = if p.version.is_empty() { format!("→ {}", p.update) } else { format!("{} → {}", p.version, p.update) };
                let change = if p.source == Source::Aur { format!("{change}  (AUR)") } else { change };
                let change = c.ellipsize(&change, 12.0, false, r.w - 40.0);
                let name = c.ellipsize(if p.title.is_empty() { &p.name } else { &p.title }, 13.5, false, r.w - 40.0);
                self.row_begin(c, &name, &change, row_h());
            }
        }
        self.updates_store(c);
    }
    fn updates_store(&mut self, c: &mut Canvas) {
        self.card(c, row_h());
        if self.row_button(c, "Software", "Browse, install and remove packages, AUR and Flatpak applications", "Open", false) {
            self.open_software(&[]);
        }
    }
    pub(super) fn open_software(&mut self, args: &[&str]) {
        let mut argv = match self.installed.iter().find(|a| a.id == "glass-software.desktop") {
            Some(app) => crate::apps::launch_argv(app),
            None => vec!["glass-software".into()],
        };
        argv.extend(args.iter().map(|a| a.to_string()));
        self.events.push(ShellEvent::Launch { argv });
    }
}
