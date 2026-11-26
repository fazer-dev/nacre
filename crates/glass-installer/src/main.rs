//! glass-installer: the graphical installer of Glass OS. Runs as a normal window inside the live Glass session.
//!   glass-installer                 the installer (keyboard and mouse)
//!   glass-installer --plan [--disk /dev/vda] [--bios]   print exactly what an install would do, change nothing
//!   glass-installer --list-disks    list the disks it would offer
//!   glass-installer --auto FILE     unattended install from a JSON config (used by automated tests)
//!   glass-installer --dry-run       the full interface, but the install step only simulates progress
//! Keys: Tab / Shift+Tab move, Enter continues, arrows choose a disk, Space toggles, Esc goes back.
use glass_installer::*;
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::io::Write;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use glass_ui::tokens::Rgba;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Window, WindowId};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Welcome,
    Disk,
    Account,
    Review,
    Install,
    Done,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Field(usize),
    Disk(usize),
    Autologin,
    LoginScreen,
    Confirm,
    Back,
    Next,
    Restart,
}

struct Installer {
    page: Page,
    disks: Vec<Disk>,
    disk_sel: Option<usize>,
    /// hostname, username, password, confirm, timezone, locale
    fields: [String; 6],
    autologin: bool,
    login_screen: bool,
    confirmed: bool,
    focus: usize,
    error: String,
    firmware: Firmware,
    dry_run: bool,
    // install progress
    rx: Option<Receiver<Event>>,
    step: (usize, usize, String),
    log: Vec<String>,
    failure: String,
    hits: Vec<(Rect, Hit)>,
    order: Vec<Hit>,
    mouse: (f32, f32),
    /// How much the 940 x 660 layout is scaled to fill the window.
    zoom: f32,
    tokens: Tokens,
    serial: Option<std::fs::File>,
    logfile: Option<std::fs::File>,
}

/// The scale at which the whole installer layout fits a `w` x `h` pixel window.
fn fit_zoom(w: f32, h: f32) -> f32 {
    (w / 940.0).min(h / 660.0).clamp(0.25, 4.0)
}

fn mix(a: Rgba, b: Rgba, k: f32) -> Rgba {
    let m = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * k).round() as u8;
    [m(0), m(1), m(2), 255]
}
/// A control's fill, `a` (0-255) towards the text colour. The window's background is a colour key the desktop turns into
/// glass, so a see-through fill would blend with the key and come out black: controls are solid.
fn surface(t: &Tokens, a: u8) -> Rgba {
    mix(t.opaque_card, [t.ink[0], t.ink[1], t.ink[2], 255], a as f32 / 255.0 * if t.dark { 0.8 } else { 0.4 })
}

const FIELD_LABELS: [&str; 6] = ["Computer name", "User name", "Password", "Confirm password", "Time zone", "Language (locale)"];

impl Installer {
    fn new(dry_run: bool) -> Installer {
        let serial = std::fs::OpenOptions::new().append(true).open("/dev/ttyS0").ok();
        let logfile = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/glass-installer.log").ok();
        Installer {
            page: Page::Welcome,
            disks: list_disks(),
            disk_sel: None,
            fields: ["glass-pc".into(), "".into(), "".into(), "".into(), "UTC".into(), "en_US.UTF-8".into()],
            autologin: true,
            login_screen: true,
            confirmed: false,
            focus: 0,
            error: String::new(),
            firmware: Firmware::detect(),
            dry_run,
            rx: None,
            step: (0, 0, String::new()),
            log: vec![],
            failure: String::new(),
            hits: vec![],
            order: vec![],
            mouse: (0.0, 0.0),
            zoom: 1.0,
            tokens: Tokens::from_settings(&Settings::load()),
            serial,
            logfile,
        }
    }
    fn note(&mut self, line: &str) {
        for f in [self.serial.as_mut(), self.logfile.as_mut()].into_iter().flatten() {
            let _ = writeln!(f, "GLASS-INSTALL: {line}");
        }
    }
    fn config(&self) -> Option<Config> {
        let disk = self.disks.get(self.disk_sel?)?.path.clone();
        Some(Config { disk, hostname: self.fields[0].clone(), username: self.fields[1].clone(), password: self.fields[2].clone(), timezone: self.fields[4].clone(), locale: self.fields[5].clone(), autologin: self.autologin, firmware: self.firmware, serial_console: std::fs::read_to_string("/proc/cmdline").map(|c| c.contains("console=ttyS0")).unwrap_or(false), login_screen: self.login_screen })
    }
    fn goto(&mut self, p: Page) {
        self.page = p;
        self.focus = 0;
        self.error.clear();
        self.note(&format!("page {p:?}"));
    }
    fn validate_account(&self) -> Result<(), String> {
        valid_hostname(&self.fields[0]).map_err(String::from)?;
        valid_username(&self.fields[1]).map_err(String::from)?;
        valid_password(&self.fields[2], &self.fields[3]).map_err(String::from)?;
        valid_timezone(&self.fields[4]).map_err(String::from)?;
        if !std::path::Path::new("/usr/share/zoneinfo").join(&self.fields[4]).is_file() && std::path::Path::new("/usr/share/zoneinfo").exists() {
            return Err("Unknown time zone (try Europe/Berlin or America/New_York)".into());
        }
        valid_locale(&self.fields[5]).map_err(String::from)
    }
    fn next(&mut self) {
        match self.page {
            Page::Welcome => self.goto(Page::Disk),
            Page::Disk => {
                if self.disk_sel.is_none() {
                    self.error = "Choose the disk to install on".into();
                } else {
                    self.goto(Page::Account)
                }
            }
            Page::Account => match self.validate_account() {
                Ok(()) => self.goto(Page::Review),
                Err(e) => self.error = e,
            },
            Page::Review => {
                if !self.confirmed {
                    self.error = "Tick the box to confirm that the disk will be erased".into();
                } else {
                    self.start_install();
                }
            }
            Page::Failed => self.goto(Page::Review),
            _ => {}
        }
    }
    fn back(&mut self) {
        match self.page {
            Page::Disk => self.goto(Page::Welcome),
            Page::Account => self.goto(Page::Disk),
            Page::Review => self.goto(Page::Account),
            Page::Failed => self.goto(Page::Review),
            _ => {}
        }
    }
    fn start_install(&mut self) {
        let Some(cfg) = self.config() else { return };
        if let Err(e) = cfg.validate() {
            self.error = e;
            return;
        }
        let steps = plan(&cfg, &package_list(DEFAULT_PACKAGES), "/mnt");
        self.log.clear();
        self.step = (0, steps.len(), String::new());
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let dry = self.dry_run;
        std::thread::spawn(move || {
            if dry {
                for (i, s) in steps.iter().enumerate() {
                    let _ = tx.send(Event::Step { index: i + 1, total: steps.len(), title: s.title.clone() });
                    for _ in 0..3 {
                        let _ = tx.send(Event::Line(format!("(dry run) {}", s.title)));
                        std::thread::sleep(Duration::from_millis(250));
                    }
                }
                let _ = tx.send(Event::Finished);
            } else {
                let _ = execute(&steps, "/mnt", |e| {
                    let _ = tx.send(e);
                });
            }
        });
        self.goto(Page::Install);
    }
    fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut evs = vec![];
        if let Some(rx) = &self.rx {
            while let Ok(e) = rx.try_recv() {
                evs.push(e);
            }
        }
        for e in evs {
            changed = true;
            match e {
                Event::Step { index, total, title } => {
                    self.note(&format!("step {index}/{total} {title}"));
                    self.step = (index, total, title);
                }
                Event::Line(l) => {
                    self.note(&format!("log {l}"));
                    self.log.push(l);
                    if self.log.len() > 400 {
                        self.log.remove(0);
                    }
                }
                Event::Failed(m) => {
                    self.note(&format!("FAILED {m}"));
                    self.failure = m;
                    self.rx = None;
                    self.goto(Page::Failed);
                }
                Event::Finished => {
                    self.note("DONE");
                    self.rx = None;
                    self.goto(Page::Done);
                }
            }
        }
        changed
    }
    fn activate(&mut self, h: Hit) {
        match h {
            Hit::Next => self.next(),
            Hit::Back => self.back(),
            Hit::Disk(i) => {
                self.disk_sel = Some(i);
                self.error.clear();
            }
            Hit::Autologin => self.autologin = !self.autologin,
            Hit::LoginScreen => self.login_screen = !self.login_screen,
            Hit::Confirm => self.confirmed = !self.confirmed,
            Hit::Restart => {
                self.note("reboot requested");
                let _ = std::process::Command::new("systemctl").arg("reboot").status();
            }
            Hit::Field(_) => {}
        }
    }

    fn key(&mut self, k: &Key, text: Option<&str>, mods: ModifiersState) {
        let n = self.order.len().max(1);
        match k {
            Key::Named(NamedKey::Tab) => {
                self.focus = if mods.shift_key() { (self.focus + n - 1) % n } else { (self.focus + 1) % n };
                return;
            }
            Key::Named(NamedKey::Escape) => return self.back(),
            Key::Named(NamedKey::ArrowDown) | Key::Named(NamedKey::ArrowUp) if self.page == Page::Disk && !self.disks.is_empty() => {
                let cur = self.disk_sel.unwrap_or(0) as isize;
                let d = if matches!(k, Key::Named(NamedKey::ArrowDown)) { 1 } else { -1 };
                self.disk_sel = Some((cur + d).clamp(0, self.disks.len() as isize - 1) as usize);
                self.error.clear();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                match self.order.get(self.focus).copied() {
                    Some(Hit::Field(i)) => {
                        // Enter in a text field moves on; in the last field it continues
                        if self.focus + 1 < self.order.len() && matches!(self.order[self.focus + 1], Hit::Field(_)) {
                            self.focus += 1;
                        } else if i == 5 {
                            self.next();
                        } else {
                            self.focus = (self.focus + 1) % n;
                        }
                    }
                    Some(Hit::Disk(_)) | None => self.next(),
                    Some(h) => self.activate(h),
                }
                return;
            }
            _ => {}
        }
        match self.order.get(self.focus).copied() {
            Some(Hit::Field(i)) => match k {
                Key::Named(NamedKey::Backspace) => {
                    self.fields[i].pop();
                    self.error.clear();
                }
                Key::Named(NamedKey::Space) => self.fields[i].push(' '),
                _ => {
                    if let Some(t) = text {
                        if self.fields[i].len() < 64 {
                            self.fields[i].extend(t.chars().filter(|c| !c.is_control()));
                        }
                    }
                }
            },
            Some(h @ (Hit::Autologin | Hit::Confirm | Hit::LoginScreen)) if matches!(k, Key::Named(NamedKey::Space)) => self.activate(h),
            _ => {}
        }
    }
    fn click(&mut self, x: f32, y: f32) {
        let (x, y) = (x / self.zoom, y / self.zoom);
        let hit = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h);
        if let Some(h) = hit {
            if let Some(p) = self.order.iter().position(|o| *o == h) {
                self.focus = p;
            }
            self.activate(h);
        }
    }

    // ------------------------------------------------------------------------------------------------ drawing
    fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        // the pages are designed for 940 x 660: scale them to whatever size the window really has, so nothing is cut off
        self.zoom = fit_zoom(c.width(), c.height());
        c.set_scale(self.zoom);
        let (w, h) = c.logical_size();
        let key = glass_ui::tokens::GLASS_KEY;
        let bg = if t.opaque || t.high_contrast { t.opaque_surface } else { [key[0], key[1], key[2], 255] };
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, bg);
        self.hits.clear();
        self.order.clear();
        let cw = 600.0f32.min(w - 48.0);
        let x = (w - cw) / 2.0;
        let mut y = 34.0;
        // header
        c.text(x, y + 22.0, "Glass OS", 26.0, true, t.text);
        let steps = ["Welcome", "Disk", "Account", "Review", "Install"];
        let cur = match self.page {
            Page::Welcome => 0,
            Page::Disk => 1,
            Page::Account => 2,
            Page::Review | Page::Failed => 3,
            Page::Install | Page::Done => 4,
        };
        for (i, s) in steps.iter().enumerate() {
            let sx = x + cw - (steps.len() - i) as f32 * 82.0;
            let col = if i == cur { t.accent } else if i < cur { t.text } else { t.text_dim };
            c.fill_circle(sx + 6.0, y + 16.0, 4.0, col);
            c.text(sx + 15.0, y + 20.0, s, 12.0, i == cur, col);
        }
        y += 64.0;
        match self.page {
            Page::Welcome => {
                c.text(x, y + 20.0, "Install Glass OS", 22.0, true, t.text);
                let lines = ["This installs Arch Linux with the Glass desktop on a disk of this computer.", "", "• You will pick the disk, create your account and review everything first.", "• Nothing is changed on any disk until you confirm on the last page.", "• You can keep using the live desktop (Wi-Fi, apps) before you start.", "", &format!("This computer starts in {} mode.", if self.firmware == Firmware::Uefi { "UEFI" } else { "BIOS (legacy)" })];
                for (i, l) in lines.iter().enumerate() {
                    c.text(x, y + 56.0 + i as f32 * 24.0, l, 14.0, false, if i == 6 { t.text_dim } else { t.text });
                }
                self.buttons(c, x, h, cw, None, Some("Get started"), true);
            }
            Page::Disk => {
                c.text(x, y + 20.0, "Where do you want to install?", 22.0, true, t.text);
                c.text(x, y + 46.0, "Everything on the disk you choose will be erased.", 13.0, false, t.danger);
                if self.disks.is_empty() {
                    c.text(x, y + 100.0, "No suitable disk found (at least 8 GB, not the installation medium).", 14.0, false, t.text);
                }
                for (i, d) in self.disks.clone().iter().enumerate() {
                    let r = Rect::new(x, y + 70.0 + i as f32 * 64.0, cw, 56.0);
                    let sel = self.disk_sel == Some(i);
                    self.item(c, r, sel, Hit::Disk(i));
                    c.text(r.x + 16.0, r.y + 24.0, &format!("{}  ·  {}", d.path, d.size_text()), 15.0, true, t.text);
                    let sub = format!("{}{}{}", if d.model.is_empty() { "Disk" } else { &d.model }, if d.removable { " · removable" } else { "" }, if d.mounts.is_empty() { String::new() } else { format!(" · in use: {}", d.mounts.join(", ")) });
                    let sub = c.ellipsize(&sub, 12.0, false, cw - 32.0);
                    c.text(r.x + 16.0, r.y + 44.0, &sub, 12.0, false, t.text_dim);
                }
                self.buttons(c, x, h, cw, Some("Back"), Some("Next"), self.disk_sel.is_some());
            }
            Page::Account => {
                c.text(x, y + 20.0, "Your account", 22.0, true, t.text);
                for i in 0..6 {
                    let r = Rect::new(x, y + 46.0 + i as f32 * 58.0, cw, 50.0);
                    let mask = i == 2 || i == 3;
                    self.field(c, r, i, mask);
                }
                let r = Rect::new(x, y + 46.0 + 6.0 * 58.0, cw, 34.0);
                self.check(c, r, "Log in automatically", self.autologin, Hit::Autologin);
                let r2 = Rect::new(x, y + 46.0 + 6.0 * 58.0 + 36.0, cw, 34.0);
                self.check(c, r2, "Graphical login screen (SDDM with the Glass theme)", self.login_screen, Hit::LoginScreen);
                self.buttons(c, x, h, cw, Some("Back"), Some("Next"), true);
            }
            Page::Review => {
                c.text(x, y + 20.0, "Ready to install", 22.0, true, t.text);
                let d = self.disk_sel.and_then(|i| self.disks.get(i)).cloned();
                let rows = [
                    ("Disk", d.map(|d| format!("{} ({})", d.path, d.size_text())).unwrap_or_default()),
                    ("Computer name", self.fields[0].clone()),
                    ("User", self.fields[1].clone()),
                    ("Time zone", self.fields[4].clone()),
                    ("Language", self.fields[5].clone()),
                    ("Login", format!("{}, {}", if self.login_screen { "Glass login screen" } else { "text console" }, if self.autologin { "automatic" } else { "asks for the password" })),
                    ("Boot", if self.firmware == Firmware::Uefi { "UEFI (GRUB)".into() } else { "BIOS (GRUB)".into() }),
                ];
                for (i, (k, v)) in rows.iter().enumerate() {
                    c.text(x, y + 62.0 + i as f32 * 26.0, k, 13.0, false, t.text_dim);
                    c.text(x + 160.0, y + 62.0 + i as f32 * 26.0, v, 14.0, true, t.text);
                }
                let r = Rect::new(x, y + 62.0 + 7.0 * 26.0 + 10.0, cw, 34.0);
                let label = format!("Erase {} and install Glass OS", self.disk_sel.and_then(|i| self.disks.get(i)).map(|d| d.path.clone()).unwrap_or_default());
                self.check(c, r, &label, self.confirmed, Hit::Confirm);
                self.buttons(c, x, h, cw, Some("Back"), Some("Install"), self.confirmed);
            }
            Page::Install => {
                c.text(x, y + 20.0, "Installing…", 22.0, true, t.text);
                let (i, n, title) = self.step.clone();
                c.text(x, y + 52.0, &format!("Step {} of {}: {}", i, n, title), 14.0, true, t.text);
                let bar = Rect::new(x, y + 66.0, cw, 10.0);
                c.fill_rrect(bar, 5.0, surface(&t, 40));
                if n > 0 {
                    c.fill_rrect(Rect::new(bar.x, bar.y, (bar.w * (i.saturating_sub(1)) as f32 / n as f32).max(10.0), 10.0), 5.0, t.accent);
                }
                let lr = Rect::new(x, y + 96.0, cw, h - y - 140.0);
                c.fill_rrect(lr, 10.0, surface(&t, 14));
                let rows = ((lr.h - 16.0) / 17.0) as usize;
                let start = self.log.len().saturating_sub(rows);
                for (k, l) in self.log[start..].iter().enumerate() {
                    let line = c.ellipsize(l, 11.5, false, lr.w - 20.0);
                    c.text(lr.x + 10.0, lr.y + 20.0 + k as f32 * 17.0, &line, 11.5, false, t.text_dim);
                }
                c.text(x, h - 40.0, "Please keep this computer on and do not remove the installation medium.", 12.0, false, t.text_dim);
            }
            Page::Done => {
                c.text(x, y + 20.0, "Installation complete", 22.0, true, t.text);
                c.text(x, y + 56.0, "Glass OS is installed. Remove the installation medium, then restart.", 14.0, false, t.text);
                c.text(x, y + 80.0, &format!("Sign in as \"{}\"; Glass starts automatically on the first console.", self.fields[1]), 13.0, false, t.text_dim);
                let b = Rect::new(x + cw - 170.0, h - 80.0, 170.0, 42.0);
                self.button(c, b, "Restart now", true, Hit::Restart, true);
            }
            Page::Failed => {
                c.text(x, y + 20.0, "The installation stopped", 22.0, true, t.danger);
                let fail = c.ellipsize(&self.failure, 13.0, false, cw);
                c.text(x, y + 52.0, &fail, 13.0, false, t.text);
                let lr = Rect::new(x, y + 72.0, cw, h - y - 140.0);
                c.fill_rrect(lr, 10.0, surface(&t, 14));
                let rows = ((lr.h - 16.0) / 17.0) as usize;
                let start = self.log.len().saturating_sub(rows);
                for (k, l) in self.log[start..].iter().enumerate() {
                    let line = c.ellipsize(l, 11.5, false, lr.w - 20.0);
                    c.text(lr.x + 10.0, lr.y + 20.0 + k as f32 * 17.0, &line, 11.5, false, t.text_dim);
                }
                self.buttons(c, x, h, cw, Some("Back"), Some("Try again"), true);
            }
        }
        if !self.error.is_empty() {
            let e = c.ellipsize(&self.error, 13.0, true, cw);
            c.text(x, h - 96.0, &e, 13.0, true, t.danger);
        }
    }
    fn item(&mut self, c: &mut Canvas, r: Rect, selected: bool, hit: Hit) {
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        let hov = r.contains(self.mouse.0, self.mouse.1);
        c.fill_rrect(r, 12.0, if selected { mix(surface(&t, 14), t.accent, 0.3) } else { surface(&t, if hov { 26 } else { 14 }) });
        c.stroke_rrect(r.inset(0.5), 12.0, if selected || focused { 2.0 } else { 1.0 }, if selected { t.accent } else if focused { t.text } else { t.wash(30) });
        self.hits.push((r, hit));
    }
    fn field(&mut self, c: &mut Canvas, r: Rect, i: usize, mask: bool) {
        let t = self.tokens.clone();
        let hit = Hit::Field(i);
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        c.text(r.x + 2.0, r.y + 13.0, FIELD_LABELS[i], 12.0, false, t.text_dim);
        let box_r = Rect::new(r.x, r.y + 18.0, r.w, 32.0);
        c.fill_rrect(box_r, 9.0, surface(&t, 20));
        c.stroke_rrect(box_r.inset(0.5), 9.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else { t.wash(34) });
        let shown = if mask { "•".repeat(self.fields[i].chars().count()) } else { self.fields[i].clone() };
        let shown = c.ellipsize(&shown, 14.0, false, box_r.w - 28.0);
        let wd = c.text(box_r.x + 12.0, box_r.y + 21.0, &shown, 14.0, false, t.text);
        if focused {
            c.fill_rrect(Rect::new(box_r.x + 13.0 + wd, box_r.y + 7.0, 2.0, 18.0), 1.0, t.accent);
        }
    }
    fn check(&mut self, c: &mut Canvas, r: Rect, label: &str, on: bool, hit: Hit) {
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        let b = Rect::new(r.x + 2.0, r.y + 6.0, 22.0, 22.0);
        c.fill_rrect(b, 6.0, if on { t.accent } else { surface(&t, 30) });
        c.stroke_rrect(b.inset(0.5), 6.0, if focused { 2.0 } else { 1.0 }, if focused { t.text } else { t.wash(40) });
        if on {
            c.polyline(&[(b.x + 5.0, b.y + 11.5), (b.x + 9.5, b.y + 16.0), (b.x + 17.0, b.y + 6.5)], 2.2, [255, 255, 255, 255]);
        }
        c.text(r.x + 34.0, r.y + 23.0, label, 14.0, false, t.text);
    }
    fn button(&mut self, c: &mut Canvas, r: Rect, label: &str, primary: bool, hit: Hit, enabled: bool) {
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        if enabled {
            self.hits.push((r, hit));
        }
        let hov = enabled && r.contains(self.mouse.0, self.mouse.1);
        let fill = if !enabled { surface(&t, 12) } else if primary { if hov { [t.accent[0].saturating_add(20), t.accent[1].saturating_add(20), t.accent[2].saturating_add(20), 255] } else { t.accent } } else { surface(&t, if hov { 60 } else { 34 }) };
        c.fill_rrect(r, 11.0, fill);
        if focused {
            c.stroke_rrect(r.inset(-1.0), 12.0, 2.0, t.text);
        }
        let col = if !enabled { t.text_dim } else if primary { [255, 255, 255, 255] } else { t.text };
        let wd = c.text_width(label, 15.0, true);
        c.text(r.x + (r.w - wd) / 2.0, r.y + r.h / 2.0 + 5.0, label, 15.0, true, col);
    }
    fn buttons(&mut self, c: &mut Canvas, x: f32, h: f32, cw: f32, back: Option<&str>, next: Option<&str>, next_enabled: bool) {
        if let Some(b) = back {
            self.button(c, Rect::new(x, h - 80.0, 120.0, 42.0), b, false, Hit::Back, true);
        }
        if let Some(n) = next {
            self.button(c, Rect::new(x + cw - 170.0, h - 80.0, 170.0, 42.0), n, true, Hit::Next, next_enabled);
        }
    }
}

struct App {
    inst: Installer,
    canvas: Canvas,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    mods: ModifiersState,
    last_theme: Instant,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Install Glass OS").with_inner_size(LogicalSize::new(940.0, 660.0)).with_decorations(false).with_name("glass-installer", "glass-installer");
        let win = Arc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface"));
        win.request_redraw();
        self.window = Some(win);
        self.inst.note("installer window opened");
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => {
                let Some(win) = self.window.clone() else { return };
                let size = win.inner_size();
                let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
                self.inst.poll();
                if self.last_theme.elapsed().as_millis() > 1500 {
                    self.last_theme = Instant::now();
                    self.inst.tokens = Tokens::from_settings(&Settings::load());
                }
                self.canvas.resize(size.width, size.height);
                self.inst.render(&mut self.canvas);
                if let Some(s) = self.surface.as_mut() {
                    s.resize(w, h).ok();
                    if let Ok(mut buf) = s.buffer_mut() {
                        for (dst, px) in buf.iter_mut().zip(self.canvas.pm.data().chunks_exact(4)) {
                            *dst = (px[0] as u32) << 16 | (px[1] as u32) << 8 | px[2] as u32;
                        }
                        buf.present().ok();
                    }
                }
                // keep redrawing while an install runs (progress) and for the caret
                if self.inst.rx.is_some() {
                    win.request_redraw();
                }
                return;
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => self.inst.mouse = (position.x as f32, position.y as f32),
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let (x, y) = self.inst.mouse;
                self.inst.click(x, y);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let text = event.text.as_ref().map(|t| t.to_string());
                self.inst.key(&event.logical_key, text.as_deref(), self.mods);
            }
            _ => {}
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if self.inst.rx.is_some() {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    if flag("--help") || flag("-h") {
        println!("{}", include_str!("main.rs").lines().take(7).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    if flag("--list-disks") {
        for d in list_disks() {
            println!("{}\t{}\t{}{}", d.path, d.size_text(), d.model, if d.mounts.is_empty() { "" } else { "\t(in use)" });
        }
        return;
    }
    if flag("--plan") {
        let cfg = Config { disk: value("--disk").unwrap_or_else(|| "/dev/vda".into()), hostname: "glass-pc".into(), username: "user".into(), password: "********".into(), timezone: "UTC".into(), locale: "en_US.UTF-8".into(), autologin: true, firmware: if flag("--bios") { Firmware::Bios } else { Firmware::Uefi }, serial_console: flag("--serial"), login_screen: !flag("--no-login-screen") };
        print!("{}", describe(&plan(&cfg, &package_list(DEFAULT_PACKAGES), "/mnt")));
        return;
    }
    if let Some(path) = value("--auto") {
        let cfg: Config = serde_json::from_str(&std::fs::read_to_string(&path).expect("read config")).expect("parse config");
        if let Err(e) = cfg.validate() {
            eprintln!("invalid config: {e}");
            std::process::exit(2);
        }
        let steps = plan(&cfg, &package_list(DEFAULT_PACKAGES), "/mnt");
        let res = execute(&steps, "/mnt", |e| match e {
            Event::Step { index, total, title } => println!("GLASS-INSTALL: step {index}/{total} {title}"),
            Event::Line(l) => println!("{l}"),
            Event::Failed(m) => println!("GLASS-INSTALL: FAILED {m}"),
            Event::Finished => println!("GLASS-INSTALL: DONE"),
        });
        std::process::exit(if res.is_ok() { 0 } else { 1 });
    }
    let el = EventLoop::new().expect("event loop (needs a Wayland or X11 display)");
    el.set_control_flow(ControlFlow::Wait);
    let mut app = App { inst: Installer::new(flag("--dry-run")), canvas: Canvas::new(940, 660), window: None, surface: None, mods: ModifiersState::empty(), last_theme: Instant::now() };
    el.run_app(&mut app).expect("run");
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Whatever size the window ends up with (small screen, maximized, HiDPI), every control stays inside it and can be clicked.
    #[test]
    fn every_page_fits_its_window_and_clicks_follow_the_scale() {
        let mut inst = Installer::new(true);
        for (w, h) in [(940u32, 660u32), (800, 520), (640, 700), (1900, 1000), (1880, 1320)] {
            let mut c = Canvas::new(w, h);
            for page in [Page::Welcome, Page::Disk, Page::Account, Page::Review] {
                inst.page = page;
                inst.render(&mut c);
                let (lw, lh) = c.logical_size();
                assert!(!inst.hits.is_empty(), "{page:?}");
                for (r, hit) in &inst.hits {
                    assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= lw + 0.5 && r.bottom() <= lh + 0.5, "{w}x{h} {page:?} {hit:?}: {r:?} outside {lw}x{lh}");
                }
                assert!(lw >= 939.0 && lh >= 659.0, "the whole design is visible: {lw}x{lh}");
            }
        }
        // a click in window pixels reaches the control drawn there
        let mut c = Canvas::new(470, 330);
        inst.page = Page::Welcome;
        inst.render(&mut c);
        let (r, _) = inst.hits.iter().find(|(_, h)| inst.order.contains(h)).copied().unwrap();
        inst.click((r.x + r.w / 2.0) * 0.5, (r.y + r.h / 2.0) * 0.5);
        assert!(inst.page == Page::Disk, "Get started at half size: {:?}", inst.page);
    }
}
