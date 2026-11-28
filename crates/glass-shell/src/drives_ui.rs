//! USB sticks, memory cards and external disks: noticing them, asking what to do (or doing what was chosen), saying
//! when one was pulled out while in use, and Settings → Drives. A child module of `desktop`.
use super::settings_ui::row_h;
use super::*;
use glass_ui::drives::{self, Drive, size_text};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// What to do when a drive is connected.
pub const ASK: u8 = 0;
pub const OPEN: u8 = 1;
pub const MOUNT: u8 = 2;
pub const NOTHING: u8 = 3;
pub const ACTIONS: [&str; 4] = ["Ask me", "Mount and open", "Mount quietly", "Do nothing"];

pub trait DriveSystem: Send + Sync {
    fn list(&self) -> Vec<Drive>;
    fn mount(&self, d: &Drive) -> Result<PathBuf, String>;
    fn unmount(&self, d: &Drive) -> Result<(), String>;
    fn eject(&self, d: &Drive) -> Result<(), String>;
}
/// `lsblk` and `udisksctl`.
pub struct Udisks;
impl DriveSystem for Udisks {
    fn list(&self) -> Vec<Drive> {
        drives::list()
    }
    fn mount(&self, d: &Drive) -> Result<PathBuf, String> {
        drives::mount(d)
    }
    fn unmount(&self, d: &Drive) -> Result<(), String> {
        drives::unmount(d)
    }
    fn eject(&self, d: &Drive) -> Result<(), String> {
        drives::eject(d)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DriveOp {
    Mount { open: bool },
    Unmount,
    Eject,
}
struct Done {
    drive: Drive,
    op: DriveOp,
    result: Result<Option<PathBuf>, String>,
}

#[derive(Default)]
pub(super) struct DrivesState {
    system: Option<Arc<dyn DriveSystem>>,
    lists: Option<Receiver<Vec<Drive>>>,
    done: Option<(Sender<Done>, Receiver<Done>)>,
    /// The removable drives connected now (None until first seen).
    pub connected: Option<Vec<Drive>>,
    /// Drives waiting for an answer.
    pub prompts: VecDeque<Drive>,
    /// "Always do this for this drive" in the question.
    pub remember: bool,
    /// Devices being worked on, and those we took away ourselves (their leaving is expected).
    pub busy: HashSet<String>,
    let_go: HashSet<String>,
}

impl Desktop {
    /// Watch for drives (the real session, or a pretend system in tests).
    pub fn start_drives(&mut self, system: Arc<dyn DriveSystem>) {
        let (tx, rx) = channel();
        let s = system.clone();
        std::thread::spawn(move || {
            let mut last: Option<Vec<Drive>> = None;
            loop {
                let now = s.list();
                // told about changes, and now and then anyway so that a closed desktop ends this thread
                if tx.send(now.clone()).is_err() {
                    break;
                }
                let same = last.as_ref() == Some(&now);
                last = Some(now);
                std::thread::sleep(Duration::from_millis(if same { 1500 } else { 700 }));
            }
        });
        self.drives.system = Some(system);
        self.drives.lists = Some(rx);
        self.drives.done = Some(channel());
    }
    pub(super) fn poll_drives(&mut self) -> bool {
        let mut changed = false;
        let lists: Vec<Vec<Drive>> = self.drives.lists.as_ref().map(|r| r.try_iter().collect()).unwrap_or_default();
        for list in lists {
            changed |= self.see_drives(list);
        }
        let done: Vec<Done> = self.drives.done.as_ref().map(|c| c.1.try_iter().collect()).unwrap_or_default();
        for d in done {
            self.drive_finished(d);
            changed = true;
        }
        changed
    }
    /// Take in what is connected now.
    pub fn see_drives(&mut self, list: Vec<Drive>) -> bool {
        let now: Vec<Drive> = list.into_iter().filter(|d| d.removable).collect();
        let Some(before) = self.drives.connected.replace(now.clone()) else {
            // already there when the session started: mounted if that is the standing choice, never opened or asked
            for d in now.iter().filter(|d| d.mounted.is_none()) {
                if matches!(self.drive_choice(d), OPEN | MOUNT) {
                    self.drive_do(d.clone(), DriveOp::Mount { open: false });
                }
            }
            return true;
        };
        if before == now {
            return false;
        }
        for gone in before.iter().filter(|b| !now.iter().any(|n| n.device == b.device)) {
            let expected = self.drives.let_go.remove(&gone.device);
            self.drives.prompts.retain(|p| p.device != gone.device);
            if gone.mounted.is_some() && !expected && self.settings.drive_alerts {
                let body = format!("“{}” was pulled out while in use. Eject drives first, or files being written may be damaged.", gone.label);
                self.push_notification("Drive removed too soon", &body, "Drives", None, TOAST_MS * 2.0, true);
            }
        }
        for new in now.iter().filter(|n| !before.iter().any(|b| b.device == n.device)) {
            self.drives.let_go.remove(&new.device);
            if new.mounted.is_some() {
                continue;
            }
            match self.drive_choice(new) {
                ASK => {
                    self.drives.remember = false;
                    self.drives.prompts.push_back(new.clone());
                }
                OPEN => self.drive_do(new.clone(), DriveOp::Mount { open: true }),
                MOUNT => self.drive_do(new.clone(), DriveOp::Mount { open: false }),
                _ => {
                    if self.settings.drive_alerts {
                        let body = format!("{} · {}. Mount it in Files or Settings.", new.label, size_text(new.size));
                        self.push_notification("Drive connected", &body, "Drives", None, TOAST_MS, false);
                    }
                }
            }
        }
        true
    }
    /// What was chosen for this drive, else for drives in general.
    pub fn drive_choice(&self, d: &Drive) -> u8 {
        self.settings.drive_rules.get(&d.id()).copied().unwrap_or(self.settings.drive_action).min(NOTHING)
    }
    /// Answer the question about the first waiting drive.
    pub fn answer_drive(&mut self, action: u8) {
        let Some(d) = self.drives.prompts.pop_front() else { return };
        if std::mem::take(&mut self.drives.remember) {
            self.settings.drive_rules.insert(d.id(), action);
            self.settings_dirty = true;
        }
        match action {
            OPEN => self.drive_do(d, DriveOp::Mount { open: true }),
            MOUNT => self.drive_do(d, DriveOp::Mount { open: false }),
            _ => {}
        }
    }
    pub fn drive_do(&mut self, drive: Drive, op: DriveOp) {
        let (Some(system), Some((tx, _))) = (self.drives.system.clone(), self.drives.done.as_ref()) else { return };
        if !self.drives.busy.insert(drive.device.clone()) {
            return;
        }
        if op == DriveOp::Eject {
            // every part of the disk goes with it
            let same: Vec<String> = self.drives.connected.iter().flatten().filter(|d| d.disk == drive.disk).map(|d| d.device.clone()).collect();
            self.drives.let_go.extend(same);
        }
        let tx = tx.clone();
        std::thread::spawn(move || {
            let result = match op {
                DriveOp::Mount { .. } => system.mount(&drive).map(Some),
                DriveOp::Unmount => system.unmount(&drive).map(|_| None),
                DriveOp::Eject => system.eject(&drive).map(|_| None),
            };
            let _ = tx.send(Done { drive, op, result });
        });
    }
    fn drive_finished(&mut self, d: Done) {
        self.drives.busy.remove(&d.drive.device);
        let name = d.drive.label.clone();
        match (d.op, d.result) {
            (DriveOp::Mount { open: true }, Ok(Some(folder))) => {
                let argv = vec![glass_ui::beside_program("glass-files"), folder.display().to_string()];
                self.events.push(ShellEvent::Launch { argv });
            }
            (DriveOp::Mount { .. }, Ok(_)) => {
                if self.settings.drive_alerts {
                    self.push_notification("Drive ready", &format!("“{name}” is in Files."), "Drives", None, TOAST_MS, false);
                }
            }
            (DriveOp::Unmount, Ok(_)) => {
                self.push_notification("Drive unmounted", &format!("“{name}” can be mounted again from Files or Settings."), "Drives", None, TOAST_MS, false);
            }
            (DriveOp::Eject, Ok(_)) => {
                self.push_notification("Safe to remove", &format!("“{name}” has been ejected."), "Drives", None, TOAST_MS, false);
            }
            (op, Err(e)) => {
                if op == DriveOp::Eject {
                    let same: Vec<String> = self.drives.connected.iter().flatten().filter(|x| x.disk == d.drive.disk).map(|x| x.device.clone()).collect();
                    for x in &same {
                        self.drives.let_go.remove(x);
                    }
                }
                let what = match op {
                    DriveOp::Mount { .. } => "Could not mount",
                    DriveOp::Unmount => "Could not unmount",
                    DriveOp::Eject => "Could not eject",
                };
                self.push_notification(&format!("{what} “{name}”"), &e, "Drives", None, TOAST_MS * 2.0, true);
            }
        }
    }

    /// The question over the desktop about a newly connected drive.
    pub(super) fn draw_drive_prompt(&mut self, c: &mut Canvas) {
        let Some(d) = self.drives.prompts.front().cloned() else { return };
        let t = self.tokens.clone();
        let screen = self.primary();
        c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), 1.0);
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 100]);
        let (w, h) = (500.0, 230.0);
        let r = Rect::new(screen.x + (screen.w - w) / 2.0, screen.y + (screen.h - h) / 2.0 - 30.0, w, h);
        c.soft_shadow(r, 22.0, 26.0, 0.8);
        c.glass(r, t.rad(22.0), &t);
        // a stick
        let (ix, iy) = (r.x + 30.0, r.y + 28.0);
        c.fill_rrect(Rect::new(ix, iy + 10.0, 30.0, 30.0), 7.0, t.accent);
        c.fill_rrect(Rect::new(ix + 8.0, iy, 14.0, 12.0), 2.0, t.text_dim);
        let title = c.ellipsize(&format!("“{}” connected", d.label), 18.0, true, w - 110.0);
        c.text(r.x + 76.0, r.y + 50.0, &title, 18.0, true, t.text);
        let about = c.ellipsize(&format!("{} · {} · {}", size_text(d.size), d.fstype, d.device), 12.5, false, w - 110.0);
        c.text(r.x + 76.0, r.y + 72.0, &about, 12.5, false, t.text_dim);
        c.text(r.x + 30.0, r.y + 108.0, "What should Nacre do with it?", 13.5, false, t.text);
        let check = Rect::new(r.x + 30.0, r.y + 126.0, 20.0, 20.0);
        let line = Rect::new(check.x, check.y - 4.0, 300.0, 28.0);
        let on = self.drives.remember;
        c.fill_rrect(check, 6.0, if on { t.accent } else { t.wash(30) });
        c.stroke_rrect(check.inset(0.5), 6.0, 1.0, t.wash(80));
        if on {
            c.polyline(&[(check.x + 4.5, check.y + 10.5), (check.x + 8.5, check.y + 14.5), (check.x + 15.5, check.y + 6.0)], 2.0, [255, 255, 255, 255]);
        }
        c.text(check.right() + 12.0, check.y + 15.0, "Always do this for this drive", 13.0, false, t.text);
        self.reg("drive remember", line);
        if self.ui.clicked && line.contains(self.ui.mx, self.ui.my) {
            self.drives.remember = !on;
            self.ui.clicked = false;
        }
        let by = r.bottom() - 58.0;
        let buttons = [(NOTHING, "Ignore", Rect::new(r.x + 30.0, by, 110.0, 38.0), false), (MOUNT, "Mount only", Rect::new(r.right() - 30.0 - 160.0 - 12.0 - 130.0, by, 130.0, 38.0), false), (OPEN, "Open", Rect::new(r.right() - 30.0 - 160.0, by, 160.0, 38.0), true)];
        let mut answer = None;
        for (k, (action, label, rect, primary)) in buttons.into_iter().enumerate() {
            self.reg(&format!("drive prompt:{label}"), rect);
            if self.ui.button(c, &t, 9870 + k as u32, rect, label, primary) {
                answer = Some(action);
            }
        }
        if let Some(a) = answer {
            self.answer_drive(a);
        }
        c.end_layer();
    }

    pub(super) fn page_drives(&mut self, c: &mut Canvas) {
        if self.drives.system.is_none() {
            self.card(c, row_h());
            self.row_info(c, "Drives", "Managed in the Nacre session");
        } else {
            self.caption(c, "Connected");
            let list = self.drives.connected.clone().unwrap_or_default();
            if list.is_empty() {
                self.card(c, row_h());
                self.row_info(c, "No external drive", "Plug in a stick, card or disk");
            }
            for d in &list {
                self.card(c, row_h() * if d.mounted.is_some() { 2.0 } else { 1.0 });
                let busy = self.drives.busy.contains(&d.device);
                let sub = format!("{} · {}{}", size_text(d.size), d.fstype, d.mounted.as_ref().map(|m| format!(" · at {}", m.display())).unwrap_or_default());
                let label = if d.mounted.is_some() { "Eject" } else { "Mount" };
                if self.row_button(c, &d.label, &sub, if busy { "…" } else { label }, d.mounted.is_none()) && !busy {
                    self.drive_do(d.clone(), if d.mounted.is_some() { DriveOp::Eject } else { DriveOp::Mount { open: true } });
                }
                if d.mounted.is_some() && self.row_button(c, "Keep it plugged in, but unused", "Unmounts without powering it off", "Unmount", false) {
                    self.drive_do(d.clone(), DriveOp::Unmount);
                }
            }
        }
        self.caption(c, "When a drive is connected");
        self.card(c, row_h() * 2.0);
        let cur = self.settings.drive_action.min(NOTHING) as usize;
        let names = ACTIONS.iter().map(|s| s.to_string()).collect();
        if let Some(k) = self.row_dropdown(c, "Do this", "Mounting makes its files available", names, cur) {
            self.settings.drive_action = k as u8;
        }
        let v = self.row_toggle(c, "Drive notifications", "Ready, and pulled out too soon", self.settings.drive_alerts);
        self.settings.drive_alerts = v;
        if !self.settings.drive_rules.is_empty() {
            self.caption(c, "Remembered drives");
            let rules: Vec<(String, u8)> = self.settings.drive_rules.iter().map(|(k, v)| (k.clone(), *v)).collect();
            self.card(c, row_h() * rules.len() as f32);
            let connected = self.drives.connected.clone().unwrap_or_default();
            for (id, action) in rules {
                let name = connected.iter().find(|d| d.id() == id).map(|d| d.label.clone()).unwrap_or_else(|| id.split('|').next().unwrap_or(&id).to_string());
                if self.row_button(c, &name, ACTIONS[action.min(NOTHING) as usize], "Forget", false) {
                    self.settings.drive_rules.remove(&id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::canvas::Canvas;
    use std::sync::Mutex;

    /// A pretend computer: what is plugged in, and what was asked of it.
    #[derive(Default)]
    struct Pretend {
        drives: Mutex<Vec<Drive>>,
        log: Mutex<Vec<String>>,
        fail: Mutex<bool>,
    }
    impl DriveSystem for Pretend {
        fn list(&self) -> Vec<Drive> {
            self.drives.lock().unwrap().clone()
        }
        fn mount(&self, d: &Drive) -> Result<PathBuf, String> {
            self.log.lock().unwrap().push(format!("mount {}", d.device));
            let at = PathBuf::from(format!("/run/media/me/{}", d.label));
            self.drives.lock().unwrap().iter_mut().filter(|x| x.device == d.device).for_each(|x| x.mounted = Some(at.clone()));
            Ok(at)
        }
        fn unmount(&self, d: &Drive) -> Result<(), String> {
            self.log.lock().unwrap().push(format!("unmount {}", d.device));
            Ok(())
        }
        fn eject(&self, d: &Drive) -> Result<(), String> {
            self.log.lock().unwrap().push(format!("eject {}", d.device));
            if *self.fail.lock().unwrap() {
                return Err("The drive is in use".into());
            }
            self.drives.lock().unwrap().retain(|x| x.disk != d.disk);
            Ok(())
        }
    }
    fn stick(n: u32, label: &str) -> Drive {
        Drive { device: format!("/dev/sd{n}1"), disk: format!("/dev/sd{n}"), label: label.into(), size: 32_000_000_000, fstype: "exfat".into(), mounted: None, removable: true, uuid: format!("id-{n}") }
    }
    fn run(d: &mut Desktop, c: &mut Canvas) {
        for _ in 0..40 {
            d.frame(16.0, c);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    /// Wait until the watcher has seen the pretend computer's present state.
    fn seen(d: &mut Desktop, c: &mut Canvas, p: &Pretend) {
        let end = std::time::Instant::now() + Duration::from_secs(8);
        loop {
            run(d, c);
            let there: Vec<Drive> = p.list().into_iter().filter(|x| x.removable).collect();
            if d.drives.connected.as_ref().is_some_and(|x| *x == there) && d.drives.busy.is_empty() {
                break;
            }
            assert!(std::time::Instant::now() < end, "the drives were not noticed: {:?}", d.drives.connected);
        }
        run(d, c);
    }
    fn click(d: &mut Desktop, c: &mut Canvas, label: &str) {
        run(d, c);
        let r = d.srects.iter().rev().find(|(l, _)| l == label).unwrap_or_else(|| panic!("{label}: {:?}", d.srects.iter().map(|x| &x.0).collect::<Vec<_>>())).1;
        d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        d.frame(16.0, c);
        d.pointer_button(true);
        d.frame(16.0, c);
        d.pointer_button(false);
        run(d, c);
    }
    fn launched(d: &mut Desktop) -> Vec<String> {
        std::mem::take(&mut d.events).into_iter().filter_map(|e| match e {
            ShellEvent::Launch { argv } => Some(argv.last().cloned().unwrap_or_default()),
            _ => None,
        }).collect()
    }

    #[test]
    fn drives_are_asked_about_remembered_ejected_and_missed() {
        let dir = std::env::temp_dir().join(format!("nacre-drives-{}", std::process::id()));
        // SAFETY: tests of this module run one at a time in their own settings folder
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        let p = Arc::new(Pretend::default());
        p.drives.lock().unwrap().push(Drive { removable: false, ..stick(9, "Internal") });
        let mut d = Desktop::new(1280, 800, Settings::default());
        d.settings.reduced_motion = true;
        let mut c = Canvas::new(1280, 800);
        d.start_drives(p.clone());
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while d.drives.connected.is_none() && std::time::Instant::now() < end {
            run(&mut d, &mut c);
        }
        assert!(d.drives.connected.as_ref().is_some_and(|x| x.is_empty()), "internal disks are left alone");
        // a stick: asked, nothing touched until answered
        p.drives.lock().unwrap().push(stick(1, "PHOTOS"));
        let end = std::time::Instant::now() + Duration::from_secs(8);
        while d.drives.prompts.is_empty() && std::time::Instant::now() < end {
            run(&mut d, &mut c);
        }
        assert_eq!(d.drives.prompts.len(), 1);
        assert!(p.log.lock().unwrap().is_empty(), "asked before mounting");
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            c.save_png(&std::path::Path::new(&shots).join("drive-prompt.png")).unwrap();
        }
        click(&mut d, &mut c, "drive remember");
        launched(&mut d);
        click(&mut d, &mut c, "drive prompt:Open");
        seen(&mut d, &mut c, &p);
        assert_eq!(*p.log.lock().unwrap(), ["mount /dev/sd11"]);
        assert!(launched(&mut d).iter().any(|a| a == "/run/media/me/PHOTOS"), "Files opens on it");
        assert_eq!(d.settings.drive_rules.get("id-1"), Some(&OPEN));
        // ejected from Settings: expected, no warning
        d.open_settings_page(settings_pages::P_DRIVES);
        run(&mut d, &mut c);
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            c.save_png(&std::path::Path::new(&shots).join("drive-settings.png")).unwrap();
        }
        let history = |d: &Desktop| d.history.iter().map(|h| h.title.clone()).collect::<Vec<_>>();
        let mounted = d.drives.connected.clone().unwrap()[0].clone();
        *p.fail.lock().unwrap() = true;
        d.drive_do(mounted.clone(), DriveOp::Eject);
        seen(&mut d, &mut c, &p);
        assert!(history(&d).iter().any(|t| t.starts_with("Could not eject")));
        *p.fail.lock().unwrap() = false;
        d.drive_do(mounted, DriveOp::Eject);
        seen(&mut d, &mut c, &p);
        assert!(history(&d).iter().any(|t| t == "Safe to remove") && !history(&d).iter().any(|t| t.contains("too soon")), "{:?}", history(&d));
        // the same stick again: remembered, so no question
        p.drives.lock().unwrap().push(stick(1, "PHOTOS"));
        p.log.lock().unwrap().clear();
        seen(&mut d, &mut c, &p);
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while p.log.lock().unwrap().is_empty() && std::time::Instant::now() < end {
            run(&mut d, &mut c);
        }
        assert!(d.drives.prompts.is_empty() && *p.log.lock().unwrap() == ["mount /dev/sd11"]);
        seen(&mut d, &mut c, &p);
        // pulled out while mounted: told off
        p.drives.lock().unwrap().retain(|x| !x.removable);
        seen(&mut d, &mut c, &p);
        assert!(history(&d).iter().any(|t| t == "Drive removed too soon"), "{:?}", history(&d));
        // another stick, ignored with Escape; a standing choice of "nothing" only says it is there
        p.drives.lock().unwrap().push(stick(2, "OTHER"));
        let end = std::time::Instant::now() + Duration::from_secs(8);
        while d.drives.prompts.is_empty() && std::time::Instant::now() < end {
            run(&mut d, &mut c);
        }
        p.log.lock().unwrap().clear();
        d.key_escape();
        run(&mut d, &mut c);
        assert!(d.drives.prompts.is_empty() && p.log.lock().unwrap().is_empty() && !d.settings.drive_rules.contains_key("id-2"));
        d.settings.drive_action = NOTHING;
        p.drives.lock().unwrap().push(stick(3, "THIRD"));
        seen(&mut d, &mut c, &p);
        assert!(d.drives.prompts.is_empty() && p.log.lock().unwrap().is_empty() && history(&d).iter().any(|t| t == "Drive connected"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
