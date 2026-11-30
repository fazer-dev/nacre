//! The pages: welcome, language and keyboard, where to install, encryption, account, appearance, options, review,
//! progress and the end. The same pages serve the live installer, the flasher and the first start, in their own order.
use glass_installer::choices;
use glass_installer::partition_ui::Editor;
use glass_installer::*;
use glass_ui::caret::{Caret, Style};
use glass_ui::edit::{Mods, Outcome};
use glass_ui::{Canvas, Rect, Settings, Tokens, hello};
use std::io::Write;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Live,
    Flash,
    Setup,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Hello,
    Welcome,
    Region,
    Network,
    Where,
    Partitions,
    Encrypt,
    Account,
    Appearance,
    Options,
    Review,
    Install,
    Done,
    Failed,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Field(usize),
    Disk(usize),
    Erase,
    Manual,
    Editor(usize),
    Autologin,
    LoginScreen,
    Graphics,
    Gaming,
    Firewall,
    Drivers,
    Encrypt,
    Dark(bool),
    Confirm,
    Back,
    Next,
    Restart,
}

/// The text fields.
pub const HOST: usize = 0;
pub const USER: usize = 1;
pub const PASS: usize = 2;
pub const PASS2: usize = 3;
pub const ZONE: usize = 4;
pub const LOCALE: usize = 5;
pub const KEYBOARD: usize = 6;
pub const PHRASE: usize = 7;
pub const PHRASE2: usize = 8;
const FIELD_LABELS: [&str; 9] = ["Computer name", "User name", "Password", "Confirm password", "Time zone", "Language", "Keyboard layout", "Encryption passphrase", "Repeat the passphrase"];
const DROPDOWNS: [usize; 3] = [ZONE, LOCALE, KEYBOARD];

/// The scale at which the whole installer layout fits a `w` x `h` pixel window.
pub fn fit_zoom(w: f32, h: f32) -> f32 {
    (w / 940.0).min(h / 660.0).clamp(0.25, 4.0)
}

/// Window width and height, and the card on it (light or dark), if there is one.
type Under = (u32, u32, Option<bool>);

pub struct Installer {
    pub mode: Mode,
    /// The desktop is being drawn by the processor (no graphics driver could be used).
    software: bool,
    pub page: Page,
    pub disks: Vec<Disk>,
    pub disk_sel: Option<usize>,
    pub manual: bool,
    pub editor: Editor,
    pub wifi: glass_ui::wifi::Wifi,
    editor_hits: Vec<String>,
    pub fields: [String; 9],
    pub encrypt: bool,
    pub autologin: bool,
    pub login_screen: bool,
    pub graphics: Graphics,
    pub gaming: bool,
    pub firewall: bool,
    pub drivers: bool,
    pub dark: bool,
    cards: Vec<(u16, u16)>,
    hardware: hardware::Hardware,
    preset: Preset,
    pub confirmed: bool,
    pub focus: usize,
    pub error: String,
    firmware: Firmware,
    /// (First start) the disk was encrypted when it was written.
    pub encrypted_system: bool,
    dry_run: bool,
    rx: Option<Receiver<Event>>,
    step: (usize, usize, String),
    log: Vec<String>,
    failure: String,
    pub hits: Vec<(Rect, Hit)>,
    pub order: Vec<Hit>,
    pub mouse: (f32, f32),
    /// Shift is held (a click then selects up to there).
    pub shift: bool,
    /// The cursors of the text fields, and the one the pointer is selecting in.
    carets: [Caret; 9],
    held: Option<usize>,
    pub zoom: f32,
    timezones: Vec<(String, String)>,
    locales: Vec<(String, String)>,
    layouts: Vec<(String, String)>,
    pub dropdown: Option<(usize, glass_ui::dropdown::Dropdown)>,
    dd_input: glass_ui::dropdown::Input,
    dd_typed: String,
    pub tokens: Tokens,
    since: Instant,
    /// What lies under the page, drawn once for a size and look.
    backdrop: Option<(Under, tiny_skia::Pixmap)>,
    serial: Option<std::fs::File>,
    logfile: Option<std::fs::File>,
}

impl Installer {
    pub fn new(mode: Mode, preset: Preset, dry_run: bool) -> Installer {
        let open = |p: &str, create: bool| std::fs::OpenOptions::new().create(create).append(true).open(p).ok();
        let (serial, logfile) = if dry_run { (None, None) } else { (open("/dev/ttyS0", false), open("/tmp/glass-installer.log", true)) };
        let mut fields: [String; 9] = Default::default();
        fields[HOST] = preset.hostname.clone().unwrap_or_else(|| "nacre".into());
        fields[ZONE] = preset.timezone.clone().unwrap_or_else(|| "UTC".into());
        fields[LOCALE] = preset.locale.clone().unwrap_or_else(|| "en_US.UTF-8".into());
        fields[KEYBOARD] = preset.keyboard.clone().unwrap_or_else(|| "us".into());
        let mut settings = Settings::load();
        if mode != Mode::Live {
            // a screen of its own: dark and solid, over the backdrop
            settings.theme = 1;
        }
        let editor = Editor::new(disks::list);
        Installer {
            mode,
            software: false,
            page: Page::Hello,
            disks: list_disks(),
            disk_sel: None,
            manual: false,
            editor,
            wifi: Default::default(),
            editor_hits: vec![],
            fields,
            shift: false,
            carets: Default::default(),
            held: None,
            encrypt: preset.encrypt.unwrap_or(false),
            autologin: preset.autologin.unwrap_or(false),
            login_screen: preset.login_screen.unwrap_or(true),
            graphics: Default::default(),
            gaming: preset.gaming.unwrap_or(false),
            firewall: preset.firewall.unwrap_or(true),
            drivers: preset.drivers.unwrap_or(true),
            dark: preset.dark.unwrap_or(true),
            cards: Graphics::cards(std::path::Path::new("/sys")),
            hardware: hardware::Hardware::detect(std::path::Path::new("/sys")),
            preset,
            confirmed: false,
            focus: 0,
            error: String::new(),
            firmware: Firmware::detect(),
            encrypted_system: std::fs::read_to_string("/proc/cmdline").is_ok_and(|c| encrypted(&c)),
            dry_run,
            rx: None,
            step: (0, 0, String::new()),
            log: vec![],
            failure: String::new(),
            hits: vec![],
            order: vec![],
            mouse: (-1.0, -1.0),
            zoom: 1.0,
            timezones: choices::timezones(),
            locales: choices::locales(),
            layouts: glass_ui::input::available_layouts().into_iter().map(|(c, n)| (c.clone(), format!("{n}  ·  {c}"))).collect(),
            dropdown: None,
            dd_input: Default::default(),
            dd_typed: String::new(),
            tokens: Tokens::from_settings(&settings),
            since: Instant::now(),
            backdrop: None,
            serial,
            logfile,
        }
    }
    /// Without a graphics driver, a window on the live desktop makes the processor redraw all the glass behind it at
    /// every key press. The installer then keeps the whole screen, which costs the desktop next to nothing.
    pub fn without_graphics(&mut self) {
        self.software = true;
        self.tokens = Tokens::from_settings(&Settings { theme: 1, ..Settings::load() });
    }
    /// The installer fills the screen and draws its own backdrop (always, except as a window on the live desktop).
    pub fn own_screen(&self) -> bool {
        self.mode != Mode::Live || self.software
    }
    pub fn note(&mut self, line: &str) {
        for f in [self.serial.as_mut(), self.logfile.as_mut()].into_iter().flatten() {
            let _ = writeln!(f, "GLASS-INSTALL: {line}");
        }
    }
    /// The pages this job goes through, in order.
    pub fn flow(&self) -> Vec<Page> {
        use Page::*;
        let mut v = match self.mode {
            Mode::Live => vec![Hello, Welcome, Region, Network, Where, Partitions, Encrypt, Account, Options, Review, Install, Done],
            Mode::Flash => vec![Hello, Welcome, Region, Network, Where, Partitions, Encrypt, Options, Review, Install, Done],
            Mode::Setup => vec![Hello, Region, Network, Account, Appearance, Review, Install, Done],
        };
        if !self.manual {
            v.retain(|p| *p != Partitions);
        }
        v
    }
    pub fn working(&self) -> bool {
        self.rx.is_some() || self.editor.busy()
    }
    pub fn config(&self) -> Option<Config> {
        let (disk, target) = if self.manual {
            let r = &self.editor.roles;
            let root = r.system.clone()?;
            let disk = self.editor.devices.iter().find(|d| d.parts.iter().any(|p| p.path == root)).map(|d| d.path.clone())?;
            let format_efi = r.efi.as_ref().is_some_and(|e| self.editor.devices.iter().flat_map(|d| &d.parts).any(|p| &p.path == e && p.fs != "vfat"));
            (disk, Target::Partitions { root, efi: r.efi.clone(), boot: r.boot.clone(), format_efi })
        } else {
            (self.disks.get(self.disk_sel?)?.path.clone(), Target::Erase)
        };
        let serial_console = std::fs::read_to_string("/proc/cmdline").map(|c| c.contains("console=ttyS0")).unwrap_or(false);
        let setup_later = self.mode == Mode::Flash;
        Some(Config {
            disk,
            hostname: self.fields[HOST].clone(),
            username: if setup_later { String::new() } else { self.fields[USER].clone() },
            password: if setup_later { String::new() } else { self.fields[PASS].clone() },
            timezone: self.fields[ZONE].clone(),
            locale: self.fields[LOCALE].clone(),
            keyboard: self.fields[KEYBOARD].clone(),
            dark: self.dark,
            autologin: self.autologin,
            firmware: self.firmware,
            serial_console,
            login_screen: self.login_screen,
            graphics: self.graphics.resolve(&self.cards),
            gaming: self.gaming,
            target,
            encrypt: self.encrypt,
            passphrase: if self.encrypt { self.fields[PHRASE].clone() } else { String::new() },
            setup_later,
            firewall: self.firewall,
            drivers: self.drivers,
            hardware: self.hardware.clone(),
            extra_packages: self.preset.extra_packages.clone(),
            offline_config: self.preset.offline_config.clone(),
            preset_dir: self.preset.preset_dir.clone(),
            flatpaks: self.preset.flatpaks.clone(),
        })
    }
    pub fn setup(&self) -> Setup {
        Setup { hostname: self.fields[HOST].clone(), username: self.fields[USER].clone(), password: self.fields[PASS].clone(), timezone: self.fields[ZONE].clone(), locale: self.fields[LOCALE].clone(), keyboard: self.fields[KEYBOARD].clone(), dark: self.dark, autologin: self.autologin, gaming_group: true }
    }
    pub fn goto(&mut self, p: Page) {
        self.page = p;
        self.focus = 0;
        self.error.clear();
        self.dropdown = None;
        self.editor.armed = false;
        self.note(&format!("page {p:?}"));
    }
    fn zone_exists(&self) -> bool {
        let dir = std::path::Path::new("/usr/share/zoneinfo");
        !dir.exists() || dir.join(&self.fields[ZONE]).is_file()
    }
    /// What stands in the way of leaving this page.
    fn check_page(&self) -> Result<(), String> {
        match self.page {
            Page::Region => {
                valid_timezone(&self.fields[ZONE])?;
                if !self.zone_exists() {
                    return Err("Unknown time zone".into());
                }
                valid_locale(&self.fields[LOCALE])?;
                if !valid_layout(&self.fields[KEYBOARD]) {
                    return Err("Choose a keyboard layout".into());
                }
            }
            Page::Where => {
                if !self.manual && self.disk_sel.is_none() {
                    return Err("Choose the disk to install on".into());
                }
            }
            Page::Partitions => {
                if !self.editor.changes.is_empty() || self.editor.busy() {
                    return Err("Apply the queued changes (or undo them) first".into());
                }
                if self.editor.roles.system.is_none() {
                    return Err("Select a partition and choose \"Use for Nacre\"".into());
                }
                if self.firmware == Firmware::Uefi && self.editor.roles.efi.is_none() {
                    return Err("Select the EFI partition and press EFI".into());
                }
            }
            Page::Encrypt => {
                if self.encrypt {
                    valid_passphrase(&self.fields[PHRASE], &self.fields[PHRASE2])?;
                    if self.manual && self.firmware == Firmware::Bios && self.editor.roles.boot.is_none() {
                        return Err("Encryption needs a separate boot partition: choose one on the previous page".into());
                    }
                }
            }
            Page::Account => {
                valid_hostname(&self.fields[HOST])?;
                valid_username(&self.fields[USER])?;
                valid_password(&self.fields[PASS], &self.fields[PASS2])?;
            }
            Page::Review => {
                if self.mode != Mode::Setup && !self.confirmed {
                    return Err(if self.manual { "Tick the box to confirm that the chosen partition will be erased".into() } else { "Tick the box to confirm that the disk will be erased".into() });
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub fn next(&mut self) {
        if let Err(e) = self.check_page() {
            self.error = e;
            return;
        }
        match self.page {
            Page::Review => self.start(),
            Page::Failed => self.goto(Page::Review),
            Page::Done | Page::Install => {}
            page => {
                let flow = self.flow();
                if let Some(next) = flow.iter().position(|p| *p == page).and_then(|i| flow.get(i + 1)) {
                    self.goto(*next);
                }
            }
        }
    }
    pub fn back(&mut self) {
        match self.page {
            Page::Failed => self.goto(Page::Review),
            Page::Install | Page::Done | Page::Hello => {}
            page => {
                if self.editor.busy() {
                    return;
                }
                let flow = self.flow();
                if let Some(i) = flow.iter().position(|p| *p == page).filter(|&i| i > 0) {
                    // the welcome animation is not a page to go back to
                    if flow[i - 1] != Page::Hello {
                        self.goto(flow[i - 1]);
                    }
                }
            }
        }
    }
    /// Install, flash or finish setup.
    fn start(&mut self) {
        let steps = if self.mode == Mode::Setup {
            let s = self.setup();
            if let Err(e) = s.validate() {
                self.error = e;
                return;
            }
            setup_plan(&s, "", self.encrypted_system)
        } else {
            let Some(cfg) = self.config() else {
                self.error = "Choose where to install".into();
                return;
            };
            if let Err(e) = cfg.validate() {
                self.error = e;
                return;
            }
            plan(&cfg, &target_packages(), "/mnt")
        };
        if !self.dry_run && !is_root() {
            self.error = "This needs administrator rights: run \"sudo glass-installer\"".into();
            return;
        }
        let root = if self.mode == Mode::Setup { "" } else { "/mnt" };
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
                        std::thread::sleep(Duration::from_millis(120));
                    }
                }
                let _ = tx.send(Event::Finished);
            } else {
                let _ = execute(&steps, root, |e| {
                    let _ = tx.send(e);
                });
            }
        });
        self.goto(Page::Install);
    }
    pub fn poll(&mut self) -> bool {
        let wifi = self.page == Page::Network && self.wifi.poll();
        let mut changed = self.editor.poll();
        if changed && !self.editor.busy() {
            self.disks = list_disks();
        }
        let evs: Vec<Event> = self.rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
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
                    glass_ui::sound::play(glass_ui::sound::Sfx::Error);
                    self.goto(Page::Failed);
                }
                Event::Finished => {
                    self.note("DONE");
                    self.rx = None;
                    glass_ui::sound::play(glass_ui::sound::Sfx::Success);
                    self.goto(Page::Done);
                }
            }
        }
        changed || wifi
    }
    fn choices_for(&self, i: usize) -> &[(String, String)] {
        match i {
            ZONE => &self.timezones,
            LOCALE => &self.locales,
            KEYBOARD => &self.layouts,
            _ => &[],
        }
    }
    fn open_dropdown(&mut self, i: usize) {
        let Some((r, _)) = self.hits.iter().find(|(_, h)| *h == Hit::Field(i)).copied() else { return };
        let list = self.choices_for(i);
        let at = list.iter().position(|(v, _)| *v == self.fields[i]).unwrap_or(0);
        let box_r = Rect::new(r.x, r.y + 18.0, r.w, 32.0);
        self.dropdown = Some((i, glass_ui::dropdown::Dropdown::new(list.iter().map(|(_, l)| l.clone()).collect(), at, box_r)));
        self.dd_input = Default::default();
        self.dd_typed.clear();
    }
    /// A chosen keyboard layout applies to this session at once, so passwords are typed as they will be later.
    fn apply_keyboard(&mut self) {
        if self.dry_run {
            return;
        }
        let mut s = Settings::load();
        let chosen = vec![self.fields[KEYBOARD].clone()];
        if s.kb_layouts != chosen {
            s.kb_layouts = chosen;
            s.kb_variant.clear();
            let _ = s.save();
        }
    }
    pub fn wheel(&mut self, lines: f32) {
        self.dd_input.wheel += lines;
    }
    pub fn activate(&mut self, h: Hit) {
        glass_ui::sound::play(glass_ui::sound::Sfx::Tap);
        match h {
            Hit::Next => self.next(),
            Hit::Back => self.back(),
            Hit::Disk(i) => {
                (self.disk_sel, self.manual, self.confirmed) = (Some(i), false, false);
                self.error.clear();
            }
            Hit::Erase => (self.manual, self.confirmed) = (false, false),
            Hit::Manual => {
                (self.manual, self.confirmed) = (true, false);
                self.editor = Editor::new(self.editor.reader);
                self.editor.choosing = true;
                self.error.clear();
            }
            Hit::Editor(k) => {
                if let Some(name) = self.editor_hits.get(k).cloned() {
                    self.error.clear();
                    if self.dry_run && name == "apply" {
                        self.error = "Dry run: disks are not changed".into();
                    } else {
                        self.editor.press(&name);
                    }
                }
            }
            Hit::Autologin => self.autologin = !self.autologin,
            Hit::LoginScreen => self.login_screen = !self.login_screen,
            Hit::Graphics => {
                let all = Graphics::ALL;
                self.graphics = all[(all.iter().position(|g| *g == self.graphics).unwrap_or(0) + 1) % all.len()];
            }
            Hit::Gaming => self.gaming = !self.gaming,
            Hit::Firewall => self.firewall = !self.firewall,
            Hit::Drivers => self.drivers = !self.drivers,
            Hit::Encrypt => {
                self.encrypt = !self.encrypt;
                self.error.clear();
            }
            Hit::Dark(d) => {
                self.dark = d;
                self.tokens = Tokens::from_settings(&Settings { theme: u8::from(d).into(), ..Settings::load() });
            }
            Hit::Confirm => {
                self.confirmed = !self.confirmed;
                self.error.clear();
            }
            Hit::Restart => {
                self.note("reboot requested");
                if !self.dry_run {
                    let _ = std::process::Command::new("systemctl").arg("reboot").status();
                }
            }
            Hit::Field(i) if DROPDOWNS.contains(&i) => self.open_dropdown(i),
            Hit::Field(_) => {}
        }
    }
    pub fn key(&mut self, k: &Key, text: Option<&str>, mods: ModifiersState) {
        if self.page == Page::Hello {
            // any key begins (but not one that only changes others)
            if !matches!(k, Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Super)) && self.since.elapsed() > Duration::from_millis(400) {
                glass_ui::sound::play(glass_ui::sound::Sfx::Unlock);
                self.next();
            }
            return;
        }
        if self.page == Page::Network {
            use glass_ui::edit::Key as E;
            let typed: Vec<E> = match k {
                Key::Named(NamedKey::Backspace) => vec![E::Backspace],
                Key::Named(NamedKey::Enter) => vec![E::Enter],
                _ => text.unwrap_or_default().chars().filter(|c| !c.is_control()).map(E::Char).collect(),
            };
            let plain = !mods.control_key() && !mods.alt_key();
            let used = plain && typed.into_iter().fold(false, |used, key| self.wifi.key(key, Mods::default()) || used);
            // Enter without a password box open goes on to the next page
            if used {
                return;
            }
        }
        if self.dropdown.is_some() {
            match k {
                Key::Named(NamedKey::Escape) => self.dd_input.escape = true,
                Key::Named(NamedKey::Enter) => self.dd_input.enter = true,
                Key::Named(NamedKey::ArrowUp) => self.dd_input.up = true,
                Key::Named(NamedKey::ArrowDown) => self.dd_input.down = true,
                Key::Named(NamedKey::Backspace) => self.dd_input.backspace = true,
                Key::Named(NamedKey::Space) => self.dd_typed.push(' '),
                Key::Named(NamedKey::Tab) => self.dropdown = None,
                Key::Named(n @ (NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Home | NamedKey::End | NamedKey::Delete)) => {
                    use glass_ui::edit::Key as E;
                    let key = match n {
                        NamedKey::ArrowLeft => E::Left,
                        NamedKey::ArrowRight => E::Right,
                        NamedKey::Home => E::Home,
                        NamedKey::End => E::End,
                        _ => E::Delete,
                    };
                    if let Some((_, d)) = self.dropdown.as_mut() {
                        d.key(key, Mods::default());
                    }
                }
                _ => self.dd_typed.extend(text.unwrap_or("").chars().filter(|c| !c.is_control())),
            }
            return;
        }
        let n = self.order.len().max(1);
        if let Some(Hit::Field(i)) = self.order.get(self.focus).copied() {
            if DROPDOWNS.contains(&i) {
                if matches!(k, Key::Named(NamedKey::Space | NamedKey::Enter | NamedKey::ArrowDown | NamedKey::ArrowUp)) {
                    return self.open_dropdown(i);
                }
                if !matches!(k, Key::Named(NamedKey::Tab | NamedKey::Escape)) {
                    return;
                }
            }
        }
        match k {
            Key::Named(NamedKey::Tab) => {
                self.focus = if mods.shift_key() { (self.focus + n - 1) % n } else { (self.focus + 1) % n };
                return;
            }
            Key::Named(NamedKey::Escape) => return self.back(),
            Key::Named(NamedKey::ArrowDown) | Key::Named(NamedKey::ArrowUp) if self.page == Page::Where && !self.manual && !self.disks.is_empty() => {
                let cur = self.disk_sel.map_or(-1, |d| d as isize);
                let d = if matches!(k, Key::Named(NamedKey::ArrowDown)) { 1 } else { -1 };
                self.disk_sel = Some((cur + d).clamp(0, self.disks.len() as isize - 1) as usize);
                self.error.clear();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                match self.order.get(self.focus).copied() {
                    Some(Hit::Field(_)) => {
                        // Enter in a text field moves on; in the last field it continues
                        if matches!(self.order.get(self.focus + 1), Some(Hit::Field(_))) {
                            self.focus += 1;
                        } else {
                            self.next();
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
            Some(Hit::Field(i)) => {
                let m = Mods { ctrl: mods.control_key(), alt: mods.alt_key(), shift: mods.shift_key() };
                let secret = matches!(i, PASS | PASS2 | PHRASE | PHRASE2);
                let before = self.fields[i].clone();
                if let Some(key) = glass_app::translate(k, text, m) {
                    match self.carets[i].key(&mut self.fields[i], key, m, 128, secret) {
                        Outcome::Copy(t, _) => drop(glass_app::clipboard::copy(&t)),
                        Outcome::Paste => {
                            if let Some(t) = glass_app::clipboard::paste() {
                                self.carets[i].insert(&mut self.fields[i], t.lines().next().unwrap_or(""), 128);
                            }
                        }
                        _ => {}
                    }
                } else if let Some(t) = text {
                    self.carets[i].insert(&mut self.fields[i], t, 128);
                }
                if self.fields[i] != before {
                    self.error.clear();
                }
            }
            Some(h) if matches!(k, Key::Named(NamedKey::Space)) => self.activate(h),
            _ => {}
        }
    }
    /// The pointer moved (in window units). True when the picture changes with it.
    pub fn moved(&mut self, x: f32, y: f32) -> bool {
        let before = self.under_pointer();
        self.mouse = (x, y);
        if let Some(i) = self.held {
            self.carets[i].drag(&self.fields[i], x / self.zoom);
        }
        self.held.is_some() || self.dropdown.is_some() || self.under_pointer() != before
    }
    /// The control that lights up under the pointer, and whether the pointer is below its label.
    fn under_pointer(&self) -> Option<(usize, bool)> {
        let (x, y) = (self.mouse.0 / self.zoom, self.mouse.1 / self.zoom);
        self.hits.iter().rposition(|(r, _)| r.contains(x, y)).map(|k| (k, y >= self.hits[k].0.y + 18.0))
    }
    pub fn release(&mut self) {
        if let Some(i) = self.held.take() {
            self.carets[i].release();
        }
    }
    pub fn click(&mut self, x: f32, y: f32) {
        if self.page == Page::Hello {
            if self.since.elapsed() > Duration::from_millis(400) {
                self.next();
            }
            return;
        }
        let (x, y) = (x / self.zoom, y / self.zoom);
        if self.page == Page::Network && self.wifi.press(x, y) {
            return;
        }
        if self.dropdown.is_some() {
            self.dd_input.clicked = true;
            return;
        }
        let hit = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h);
        if let Some(Hit::Field(i)) = hit {
            if !DROPDOWNS.contains(&i) {
                // the cursor goes where the box was clicked
                self.carets[i].press(&self.fields[i], x, self.shift);
                self.held = Some(i);
            }
        }
        if let Some(h) = hit {
            if let Some(p) = self.order.iter().position(|o| *o == h) {
                self.focus = p;
            }
            self.activate(h);
        }
    }

    // ------------------------------------------------------------------------------------------------ drawing
    /// The backdrop of a screen of our own, with the page's card (`light` or dark) when `card` says so. Its soft
    /// shadow costs far more than the rest of a page, so the whole is kept and copied.
    fn background(&mut self, c: &mut Canvas, card: Option<bool>) {
        let under: Under = (c.width() as u32, c.height() as u32, card);
        if self.backdrop.as_ref().is_none_or(|b| b.0 != under) {
            let (w, h) = (under.0, under.1);
            let mut made = Canvas::new(w, h);
            made.pm = hello::backdrop(w, h);
            if let Some(light) = card {
                made.set_scale(self.zoom);
                let (w, h) = made.logical_size();
                let card = Rect::new((w - 700.0) / 2.0, (h - 640.0) / 2.0, 700.0, 640.0);
                made.soft_shadow(card, 26.0, 40.0, 0.9);
                made.fill_rrect(card, 26.0, if light { [242, 244, 250, 244] } else { [22, 22, 34, 232] });
                made.stroke_rrect(card.inset(0.5), 26.0, 1.0, [255, 255, 255, 36]);
            }
            self.backdrop = Some((under, made.pm));
        }
        if let Some((_, pm)) = &self.backdrop {
            if c.pm.data().len() == pm.data().len() {
                c.pm.data_mut().copy_from_slice(pm.data());
            }
        }
    }
    pub fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        c.clear();
        if self.page == Page::Hello {
            self.hits.clear();
            self.order.clear();
            self.zoom = fit_zoom(c.width(), c.height());
            c.set_scale(1.0);
            self.background(c, None);
            c.set_scale(self.zoom);
            let (w, h) = c.logical_size();
            hello::draw(c, (w, h), self.since.elapsed().as_secs_f32());
            return;
        }
        // the pages are designed for 940 x 660: scale them to whatever size the window really has, so nothing is cut off
        self.zoom = fit_zoom(c.width(), c.height());
        c.set_scale(1.0);
        let own = self.own_screen();
        if own {
            // the card follows the chosen look, so its text always reads
            self.background(c, Some(self.mode == Mode::Setup && !self.dark));
        }
        c.set_scale(self.zoom);
        let (w, h) = c.logical_size();
        if !own {
            let bg = if t.opaque || t.high_contrast { t.opaque_surface } else { [0, 0, 0, 0] };
            c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, bg);
        }
        self.hits.clear();
        self.order.clear();
        let mouse = self.mouse;
        self.mouse = if self.dropdown.is_some() { (-1.0e4, -1.0e4) } else { (mouse.0 / self.zoom, mouse.1 / self.zoom) };
        let cw = 600.0f32.min(w - 48.0);
        let x = (w - cw) / 2.0;
        let top = if own { (h - 640.0) / 2.0 + 22.0 } else { 28.0 };
        // the foot of the page area
        let foot = if own { (h + 640.0) / 2.0 } else { h };
        glass_ui::brand::lockup(c, x, top + 17.0, 34.0, "", t.text, t.text_dim);
        // where we are: a dot for each step
        let steps: Vec<Page> = self.flow().into_iter().filter(|p| !matches!(p, Page::Hello | Page::Done)).collect();
        let current = if self.page == Page::Failed { Page::Review } else { self.page };
        let at = steps.iter().position(|p| *p == current).unwrap_or(steps.len());
        for i in 0..steps.len() {
            let sx = x + cw - (steps.len() - i) as f32 * 18.0 + 8.0;
            let col = if i == at { t.accent } else if i < at { t.text } else { t.wash(60) };
            c.fill_circle(sx, top + 17.0, if i == at { 5.0 } else { 3.5 }, col);
        }
        let y = top + 54.0;
        match self.page {
            Page::Hello => {}
            Page::Welcome => self.page_welcome(c, x, y, cw, foot),
            Page::Network => {
                self.title(c, x, y, "Wi-Fi", "A network lets the newest packages and drivers be fetched. A cable also counts.");
                self.wifi.draw(c, &t, Rect::new(x, y + 70.0, cw, foot - y - 70.0 - 84.0));
                let label = if self.wifi.online == Some(true) { "Continue" } else { "Continue offline" };
                self.buttons(c, x, foot, cw, true, Some(label), true);
            }
            Page::Region => {
                self.title(c, x, y, "Language and region", "How dates look, which keys do what, and the time.");
                for (k, i) in [LOCALE, KEYBOARD, ZONE].into_iter().enumerate() {
                    self.field(c, Rect::new(x, y + 70.0 + k as f32 * 62.0, cw, 50.0), i, false);
                }
                if self.mode == Mode::Setup && self.encrypted_system {
                    let note = c.ellipsize("The disk passphrase is still typed with the layout it was chosen with.", 12.0, false, cw);
                    c.text(x, y + 276.0, &note, 12.0, false, t.text_dim);
                }
                self.buttons(c, x, foot, cw, true, Some("Continue"), true);
            }
            Page::Where => self.page_where(c, x, y, cw, foot),
            Page::Partitions => {
                self.title(c, x, y, "Choose partitions", "Make or pick the partition for Nacre. It will be formatted.");
                let area = Rect::new(x, y + 60.0, cw, foot - y - 60.0 - 108.0);
                let found = self.editor.draw(c, area, &t, self.mouse);
                self.editor_hits = found.iter().map(|h| h.0.clone()).collect();
                for (k, (_, r)) in found.iter().enumerate() {
                    self.hits.push((*r, Hit::Editor(k)));
                    self.order.push(Hit::Editor(k));
                }
                self.buttons(c, x, foot, cw, true, Some("Continue"), !self.editor.busy());
            }
            Page::Encrypt => {
                self.title(c, x, y, "Protect your files", "Encryption keeps everything unreadable without your passphrase.");
                self.check(c, Rect::new(x, y + 70.0, cw, 34.0), "Encrypt this computer (LUKS)", self.encrypt, Hit::Encrypt);
                if self.encrypt {
                    self.field(c, Rect::new(x, y + 116.0, cw, 50.0), PHRASE, true);
                    self.field(c, Rect::new(x, y + 178.0, cw, 50.0), PHRASE2, true);
                    for (k, line) in ["You will type this every time the computer starts.", "If it is forgotten, nothing on this computer can be recovered. Write it down somewhere safe."].iter().enumerate() {
                        let line = c.ellipsize(line, 13.0, false, cw);
                        c.text(x, y + 262.0 + k as f32 * 22.0, &line, 13.0, false, if k == 1 { [240, 170, 70, 255] } else { t.text_dim });
                    }
                } else {
                    c.text(x, y + 140.0, "Recommended for laptops and anything that leaves the house.", 13.0, false, t.text_dim);
                }
                self.buttons(c, x, foot, cw, true, Some("Continue"), true);
            }
            Page::Account => {
                self.title(c, x, y, "Create your account", "This is you on this computer.");
                for (k, (i, mask)) in [(USER, false), (PASS, true), (PASS2, true), (HOST, false)].into_iter().enumerate() {
                    self.field(c, Rect::new(x, y + 70.0 + k as f32 * 62.0, cw, 50.0), i, mask);
                }
                if self.mode == Mode::Live {
                    self.check(c, Rect::new(x, y + 330.0, cw, 34.0), "Log in automatically", self.autologin, Hit::Autologin);
                }
                self.buttons(c, x, foot, cw, true, Some("Continue"), true);
            }
            Page::Appearance => {
                self.title(c, x, y, "Choose a look", "It can be changed any time in Settings.");
                let half = (cw - 20.0) / 2.0;
                for (k, (dark, name)) in [(false, "Light"), (true, "Dark")].into_iter().enumerate() {
                    let r = Rect::new(x + k as f32 * (half + 20.0), y + 70.0, half, 200.0);
                    self.item(c, r, self.dark == dark, Hit::Dark(dark));
                    let screen = Rect::new(r.x + 20.0, r.y + 20.0, r.w - 40.0, 130.0);
                    if let Some(pm) = glass_ui::art::render("art/tide/first-light", (screen.w * self.zoom) as u32, (screen.h * self.zoom) as u32) {
                        c.draw_image_k(screen.x, screen.y, &pm, screen.w * self.zoom / pm.width() as f32, 10.0);
                    }
                    let bar = Rect::new(screen.x + 30.0, screen.bottom() - 26.0, screen.w - 60.0, 18.0);
                    c.fill_rrect(bar, 7.0, if dark { [30, 32, 44, 220] } else { [244, 246, 252, 220] });
                    for i in 0..4 {
                        c.fill_rrect(Rect::new(bar.x + 6.0 + i as f32 * 16.0, bar.y + 3.0, 12.0, 12.0), 4.0, [120, 140, 240, 255]);
                    }
                    let lw = c.text_width(name, 15.0, true);
                    c.text(r.x + (r.w - lw) / 2.0, r.bottom() - 18.0, name, 15.0, true, t.text);
                }
                self.check(c, Rect::new(x, y + 296.0, cw, 34.0), "Log in automatically", self.autologin, Hit::Autologin);
                self.buttons(c, x, foot, cw, true, Some("Continue"), true);
            }
            Page::Options => self.page_options(c, x, y, cw, foot),
            Page::Review => self.page_review(c, x, y, cw, foot),
            Page::Install => self.page_progress(c, x, y, cw, foot),
            Page::Done => {
                let (head, a, b) = match self.mode {
                    Mode::Live => ("Nacre is installed", "Remove the installation medium, then restart.".to_string(), format!("Sign in as \"{}\".", self.fields[USER])),
                    Mode::Flash => ("The computer is ready", "Remove the medium, then restart.".to_string(), "It will say hello and set itself up for its owner.".to_string()),
                    Mode::Setup => ("All set", format!("Welcome, {}.", self.fields[USER]), "Restart to sign in.".to_string()),
                };
                glass_ui::brand::mark(c, Rect::new(x + cw / 2.0 - 48.0, y + 60.0, 96.0, 96.0));
                for (text, size, bold, dy, col) in [(head.to_string(), 26.0, true, 208.0, t.text), (a, 15.0, false, 244.0, t.text), (b, 13.5, false, 270.0, t.text_dim)] {
                    let tw = c.text_width(&text, size, bold);
                    c.text(x + (cw - tw) / 2.0, y + dy, &text, size, bold, col);
                }
                self.button(c, Rect::new(x + cw / 2.0 - 95.0, foot - 96.0, 190.0, 44.0), "Restart now", true, Hit::Restart, true);
            }
            Page::Failed => {
                c.text(x, y + 20.0, "It stopped", 22.0, true, t.danger);
                let fail = c.ellipsize(&self.failure, 13.0, false, cw);
                c.text(x, y + 52.0, &fail, 13.0, false, t.text);
                self.log_box(c, Rect::new(x, y + 72.0, cw, foot - y - 180.0));
                self.buttons(c, x, foot, cw, true, Some("Try again"), true);
            }
        }
        if !self.error.is_empty() {
            let e = c.ellipsize(&self.error, 13.0, true, cw);
            c.text(x, foot - 98.0, &e, 13.0, true, t.danger);
        }
        self.mouse = mouse;
        if let Some((i, d)) = self.dropdown.as_mut() {
            let i = *i;
            d.type_text(&std::mem::take(&mut self.dd_typed));
            let mut input = std::mem::take(&mut self.dd_input);
            (input.mx, input.my) = (mouse.0 / self.zoom, mouse.1 / self.zoom);
            let outcome = d.draw(c, &t, w, h, input);
            match outcome {
                glass_ui::dropdown::Outcome::Open => {}
                glass_ui::dropdown::Outcome::Pick(k) => {
                    self.fields[i] = self.choices_for(i)[k].0.clone();
                    self.dropdown = None;
                    self.error.clear();
                    if i == KEYBOARD {
                        self.apply_keyboard();
                    }
                }
                glass_ui::dropdown::Outcome::Close => self.dropdown = None,
            }
        }
    }
    fn title(&mut self, c: &mut Canvas, x: f32, y: f32, head: &str, sub: &str) {
        let t = self.tokens.clone();
        c.text(x, y + 20.0, head, 22.0, true, t.text);
        let sub = c.ellipsize(sub, 13.0, false, 600.0);
        c.text(x, y + 44.0, &sub, 13.0, false, t.text_dim);
    }
    fn page_welcome(&mut self, c: &mut Canvas, x: f32, y: f32, cw: f32, foot: f32) {
        let t = self.tokens.clone();
        let boot = format!("This computer starts in {} mode.", if self.firmware == Firmware::Uefi { "UEFI" } else { "BIOS (legacy)" });
        let (head, mut lines): (&str, Vec<&str>) = match self.mode {
            Mode::Flash => ("Put Nacre on this computer", vec!["Choose a disk or partitions and Nacre is written to them.", "There is nothing to set up now: its first start says hello", "and asks whoever uses it for their language and account.", "Nothing on any disk changes until you confirm."]),
            _ => ("Install Nacre", vec!["This installs Arch Linux with the Nacre desktop on this computer.", "You will pick the disk, create your account and review everything first.", "Nothing on any disk changes until you confirm on the review page.", "You can keep using the live desktop before you start."]),
        };
        if self.mode == Mode::Live && self.software {
            // the installer keeps the whole screen then
            lines.pop();
        }
        glass_ui::brand::mark(c, Rect::new(x + cw / 2.0 - 44.0, y + 10.0, 88.0, 88.0));
        let hw = c.text_width(head, 26.0, true);
        c.text(x + (cw - hw) / 2.0, y + 150.0, head, 26.0, true, t.text);
        for (i, l) in lines.iter().chain(std::iter::once(&boot.as_str())).enumerate() {
            let size = if i == lines.len() { 12.5 } else { 14.0 };
            let lw = c.text_width(l, size, false);
            c.text(x + (cw - lw) / 2.0, y + 190.0 + i as f32 * 25.0 + if i == lines.len() { 14.0 } else { 0.0 }, l, size, false, if i == lines.len() { t.text_dim } else { t.text });
        }
        self.buttons(c, x, foot, cw, false, Some("Get started"), true);
    }
    fn page_where(&mut self, c: &mut Canvas, x: f32, y: f32, cw: f32, foot: f32) {
        let t = self.tokens.clone();
        self.title(c, x, y, "Where should Nacre go?", "Use a whole disk, or choose partitions yourself (for example beside Windows).");
        let half = (cw - 12.0) / 2.0;
        for (k, (hit, name, sub)) in [(Hit::Erase, "Use a whole disk", "Everything on it is erased"), (Hit::Manual, "Choose partitions…", "Keep other systems and files")].into_iter().enumerate() {
            let r = Rect::new(x + k as f32 * (half + 12.0), y + 64.0, half, 60.0);
            self.item(c, r, (k == 1) == self.manual, hit);
            c.text(r.x + 16.0, r.y + 26.0, name, 15.0, true, t.text);
            c.text(r.x + 16.0, r.y + 46.0, sub, 12.0, false, t.text_dim);
        }
        if self.manual {
            c.text(x, y + 168.0, "The next page shows your disks.", 14.0, false, t.text);
        } else {
            c.text(x, y + 150.0, "Everything on the disk you choose will be erased.", 13.0, false, t.danger);
            if self.disks.is_empty() {
                c.text(x, y + 190.0, "No suitable disk found (at least 8 GB, not the installation medium).", 14.0, false, t.text);
            }
            let room = ((foot - y - 160.0 - 108.0) / 62.0) as usize;
            for (i, d) in self.disks.clone().iter().enumerate().take(room.max(1)) {
                let r = Rect::new(x, y + 164.0 + i as f32 * 62.0, cw, 54.0);
                self.item(c, r, self.disk_sel == Some(i), Hit::Disk(i));
                c.text(r.x + 16.0, r.y + 23.0, &format!("{}  ·  {}", d.path, d.size_text()), 15.0, true, t.text);
                let sub = format!("{}{}{}", if d.model.is_empty() { "Disk" } else { &d.model }, if d.removable { " · removable" } else { "" }, if d.mounts.is_empty() { String::new() } else { format!(" · in use: {}", d.mounts.join(", ")) });
                let sub = c.ellipsize(&sub, 12.0, false, cw - 32.0);
                c.text(r.x + 16.0, r.y + 43.0, &sub, 12.0, false, t.text_dim);
            }
        }
        self.buttons(c, x, foot, cw, true, Some("Continue"), self.manual || self.disk_sel.is_some());
    }
    fn page_options(&mut self, c: &mut Canvas, x: f32, y: f32, cw: f32, foot: f32) {
        let t = self.tokens.clone();
        self.title(c, x, y, "Options", "Sensible choices are already made.");
        let found = Graphics::detect(&self.cards).label();
        let graphics = if self.graphics == Graphics::Auto { format!("Graphics: automatic · {found}") } else { format!("Graphics: {}", self.graphics.label()) };
        let mut at = y + 64.0;
        self.button(c, Rect::new(x, at, cw, 32.0), &format!("{graphics}  ▸ change"), false, Hit::Graphics, true);
        at += 46.0;
        self.check(c, Rect::new(x, at, cw, 32.0), "Add drivers and firmware for this computer", self.drivers, Hit::Drivers);
        at += 34.0;
        let list = self.hardware.packages();
        let what = if !self.drivers { "Only the usual drivers.".to_string() } else if list.is_empty() { "The usual drivers cover everything found.".into() } else { list.iter().map(|p| p.1).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ") };
        let what = c.ellipsize(&what, 12.0, false, cw - 36.0);
        c.text(x + 34.0, at + 12.0, &what, 12.0, false, t.text_dim);
        at += 30.0;
        self.check(c, Rect::new(x, at, cw, 32.0), "Firewall and protections (ufw, AppArmor)", self.firewall, Hit::Firewall);
        at += 40.0;
        self.check(c, Rect::new(x, at, cw, 32.0), "Set up for games (Steam, 32-bit libraries, GameMode)", self.gaming, Hit::Gaming);
        at += 40.0;
        self.check(c, Rect::new(x, at, cw, 32.0), "Graphical login screen", self.login_screen, Hit::LoginScreen);
        at += 46.0;
        if !self.preset.extra_packages.is_empty() || !self.preset.flatpaks.is_empty() {
            let extra = format!("This medium also adds: {}", self.preset.extra_packages.iter().chain(&self.preset.flatpaks).cloned().collect::<Vec<_>>().join(", "));
            let extra = c.ellipsize(&extra, 12.0, false, cw);
            c.text(x, at + 10.0, &extra, 12.0, false, t.text_dim);
        }
        self.buttons(c, x, foot, cw, true, Some("Continue"), true);
    }
    fn page_review(&mut self, c: &mut Canvas, x: f32, y: f32, cw: f32, foot: f32) {
        let t = self.tokens.clone();
        let setup = self.mode == Mode::Setup;
        self.title(c, x, y, if setup { "Ready" } else { "Ready to install" }, if setup { "This takes a minute, then the computer restarts." } else { "Check this carefully." });
        let name = |list: &[(String, String)], v: &str| list.iter().find(|x| x.0 == v).map(|x| x.1.clone()).unwrap_or_else(|| v.to_string());
        let mut rows: Vec<(&str, String)> = vec![];
        if !setup {
            let place = if self.manual {
                let r = &self.editor.roles;
                format!("{}{}{}", r.system.clone().unwrap_or_default(), r.efi.as_ref().map(|e| format!(" · EFI {e}")).unwrap_or_default(), r.boot.as_ref().map(|b| format!(" · boot {b}")).unwrap_or_default())
            } else {
                self.disk_sel.and_then(|i| self.disks.get(i)).map(|d| format!("{} ({}), the whole disk", d.path, d.size_text())).unwrap_or_default()
            };
            rows.push(("Where", place));
            rows.push(("Encryption", if self.encrypt { "On".into() } else { "Off".into() }));
        }
        rows.push(("Language", name(&self.locales, &self.fields[LOCALE])));
        rows.push(("Keyboard", name(&self.layouts, &self.fields[KEYBOARD])));
        rows.push(("Time zone", self.fields[ZONE].clone()));
        if self.mode != Mode::Flash {
            rows.push(("Account", format!("{} on {}{}", self.fields[USER], self.fields[HOST], if self.autologin { ", signs in by itself" } else { "" })));
        } else {
            rows.push(("Account", "Made at the first start".into()));
        }
        if setup {
            rows.push(("Look", if self.dark { "Dark".into() } else { "Light".into() }));
        } else {
            let extras: Vec<&str> = [(self.drivers, "drivers"), (self.firewall, "firewall"), (self.gaming, "games"), (self.login_screen, "login screen")].iter().filter(|x| x.0).map(|x| x.1).collect();
            rows.push(("Includes", extras.join(", ")));
        }
        for (i, (k, v)) in rows.iter().enumerate() {
            c.text(x, y + 82.0 + i as f32 * 27.0, k, 13.0, false, t.text_dim);
            let v = c.ellipsize(v, 14.0, true, cw - 150.0);
            c.text(x + 150.0, y + 82.0 + i as f32 * 27.0, &v, 14.0, true, t.text);
        }
        if !setup {
            let r = Rect::new(x, y + 82.0 + rows.len() as f32 * 27.0 + 10.0, cw, 34.0);
            let what = if self.manual { self.editor.roles.system.clone().unwrap_or_default() } else { self.disk_sel.and_then(|i| self.disks.get(i)).map(|d| d.path.clone()).unwrap_or_default() };
            let label = format!("Erase {what} and {}", if self.mode == Mode::Flash { "write Nacre to it" } else { "install Nacre" });
            self.check(c, r, &label, self.confirmed, Hit::Confirm);
        }
        let go = match self.mode {
            Mode::Live => "Install",
            Mode::Flash => "Write Nacre",
            Mode::Setup => "Finish",
        };
        self.buttons(c, x, foot, cw, true, Some(go), setup || self.confirmed);
    }
    fn log_box(&mut self, c: &mut Canvas, lr: Rect) {
        let t = self.tokens.clone();
        c.fill_rrect(lr, 10.0, [0, 0, 0, 70]);
        let rows = ((lr.h - 16.0) / 17.0).max(0.0) as usize;
        let start = self.log.len().saturating_sub(rows);
        for (k, l) in self.log[start..].iter().enumerate() {
            let line = c.ellipsize(l, 11.5, false, lr.w - 20.0);
            c.text(lr.x + 10.0, lr.y + 20.0 + k as f32 * 17.0, &line, 11.5, false, t.text_dim);
        }
    }
    fn page_progress(&mut self, c: &mut Canvas, x: f32, y: f32, cw: f32, foot: f32) {
        let t = self.tokens.clone();
        // the mark with a slim bar under it, as everywhere else the computer is busy
        glass_ui::brand::silhouette(c, Rect::new(x + cw / 2.0 - 46.0, y + 42.0, 92.0, 92.0), t.text);
        let (i, n, title) = self.step.clone();
        let bar = Rect::new(x + cw / 2.0 - 130.0, y + 176.0, 260.0, 6.0);
        c.fill_rrect(bar, 3.0, t.wash(40));
        if n > 0 {
            c.fill_rrect(Rect::new(bar.x, bar.y, (bar.w * (i.saturating_sub(1)) as f32 / n as f32).max(8.0), bar.h), 3.0, [255, 255, 255, 230]);
        }
        let title = if title.is_empty() { "Starting…".to_string() } else { title };
        let tw = c.text_width(&title, 14.0, true).min(cw);
        let title = c.ellipsize(&title, 14.0, true, cw);
        c.text(x + (cw - tw) / 2.0, y + 214.0, &title, 14.0, true, t.text);
        let sub = format!("Step {i} of {n}  ·  keep the computer on and the medium in");
        let sw = c.text_width(&sub, 12.0, false);
        c.text(x + (cw - sw) / 2.0, y + 236.0, &sub, 12.0, false, t.text_dim);
        let h = foot - y - 300.0;
        if h > 40.0 {
            self.log_box(c, Rect::new(x, y + 258.0, cw, h));
        }
    }
    fn item(&mut self, c: &mut Canvas, r: Rect, selected: bool, hit: Hit) {
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        let hov = r.contains(self.mouse.0, self.mouse.1);
        c.fill_rrect(r, 12.0, if selected { [t.accent[0], t.accent[1], t.accent[2], 70] } else if hov { t.wash(26) } else { t.wash(14) });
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
        if DROPDOWNS.contains(&i) {
            let label = self.choices_for(i).iter().find(|(v, _)| *v == self.fields[i]).map(|(_, l)| l.clone()).unwrap_or_else(|| self.fields[i].clone());
            let hov = box_r.contains(self.mouse.0, self.mouse.1);
            glass_ui::dropdown::button(c, &t, box_r, &label, hov, focused);
            return;
        }
        c.fill_rrect(box_r, 9.0, t.wash(20));
        c.stroke_rrect(box_r.inset(0.5), 9.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else { t.wash(34) });
        let area = Rect::new(box_r.x + 12.0, box_r.y, box_r.w - 24.0, box_r.h);
        self.carets[i].draw(c, area, &self.fields[i], &Style::new(&t, 14.0, "").secret(mask), focused);
    }
    fn check(&mut self, c: &mut Canvas, r: Rect, label: &str, on: bool, hit: Hit) {
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        let b = Rect::new(r.x + 2.0, r.y + 6.0, 22.0, 22.0);
        c.fill_rrect(b, 6.0, if on { t.accent } else { t.wash(20) });
        c.stroke_rrect(b.inset(0.5), 6.0, if focused { 2.0 } else { 1.0 }, if focused { t.text } else { t.wash(40) });
        if on {
            c.polyline(&[(b.x + 5.0, b.y + 11.5), (b.x + 9.5, b.y + 16.0), (b.x + 17.0, b.y + 6.5)], 2.2, [255, 255, 255, 255]);
        }
        let label = c.ellipsize(label, 14.0, false, r.w - 36.0);
        c.text(r.x + 34.0, r.y + 22.0, &label, 14.0, false, t.text);
    }
    fn button(&mut self, c: &mut Canvas, r: Rect, label: &str, primary: bool, hit: Hit, enabled: bool) {
        c.cursor_area(r, "pointer");
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        if enabled {
            self.hits.push((r, hit));
        }
        let hov = enabled && r.contains(self.mouse.0, self.mouse.1);
        let fill = if !enabled { t.wash(12) } else if primary { if hov { [t.accent[0].saturating_add(20), t.accent[1].saturating_add(20), t.accent[2].saturating_add(20), 255] } else { t.accent } } else if hov { t.control_hover } else { t.control_fill };
        c.fill_rrect(r, 11.0, fill);
        if focused {
            c.stroke_rrect(r.inset(-1.0), 12.0, 2.0, t.text);
        }
        let col = if !enabled { t.text_dim } else if primary { [255, 255, 255, 255] } else { t.text };
        let label = c.ellipsize(label, 14.5, true, r.w - 20.0);
        let wd = c.text_width(&label, 14.5, true);
        c.text(r.x + (r.w - wd) / 2.0, r.y + r.h / 2.0 + 5.0, &label, 14.5, true, col);
    }
    fn buttons(&mut self, c: &mut Canvas, x: f32, foot: f32, cw: f32, back: bool, next: Option<&str>, next_enabled: bool) {
        // the first page after the welcome animation has nothing to go back to
        let first = self.flow().get(1) == Some(&self.page);
        if back && !first {
            self.button(c, Rect::new(x, foot - 80.0, 120.0, 42.0), "Back", false, Hit::Back, true);
        }
        if let Some(n) = next {
            self.button(c, Rect::new(x + cw - 170.0, foot - 80.0, 170.0, 42.0), n, true, Hit::Next, next_enabled);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn disks() -> Vec<glass_installer::disks::Device> {
        glass_installer::disks::parse(r#"{"blockdevices":[{"path":"/dev/vda","size":64000000000,"model":"Test disk","type":"disk","rm":false,"ro":false,"pttype":"gpt","children":[
          {"path":"/dev/vda1","size":600000000,"type":"part","fstype":"vfat","partn":1,"start":2048,"parttypename":"EFI System"},
          {"path":"/dev/vda2","size":40000000000,"type":"part","fstype":"ext4","partn":2,"start":2000000}]}]}"#)
    }
    fn installer(mode: Mode) -> Installer {
        let mut i = Installer::new(mode, Preset::default(), true);
        i.disks = vec![Disk { path: "/dev/vda".into(), size: 64_000_000_000, model: "Test disk".into(), removable: false, mounts: vec![] }];
        i.editor = Editor::new(disks);
        i.editor.reader = disks;
        i.firmware = Firmware::Uefi;
        i
    }
    fn shot(c: &Canvas, name: &str) {
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            let _ = std::fs::create_dir_all(&dir);
            c.save_png(&std::path::Path::new(&dir).join(name)).unwrap();
        }
    }
    fn press(i: &mut Installer, c: &mut Canvas, h: Hit) {
        i.render(c);
        let (r, _) = i.hits.iter().find(|(_, x)| *x == h).copied().unwrap_or_else(|| panic!("{h:?} not on {:?}: {:?}", i.page, i.hits.iter().map(|x| x.1).collect::<Vec<_>>()));
        i.mouse = ((r.x + r.w / 2.0) * i.zoom, (r.y + 10.0) * i.zoom);
        i.click((r.x + r.w / 2.0) * i.zoom, (r.y + 10.0) * i.zoom);
        i.render(c);
        // the walks go straight past the Wi-Fi page (it is looked at once)
        if h == Hit::Next && i.page == Page::Network {
            assert!(i.hits.iter().any(|x| x.1 == Hit::Back) && i.wifi.control("again").is_some(), "the Wi-Fi page");
            shot(c, "inst-network.png");
            press(i, c, Hit::Next);
        }
    }
    fn editor(i: &mut Installer, c: &mut Canvas, name: &str) {
        i.render(c);
        let k = i.editor_hits.iter().position(|h| h == name).unwrap_or_else(|| panic!("{name}: {:?}", i.editor_hits));
        press(i, c, Hit::Editor(k));
    }
    fn typed(i: &mut Installer, c: &mut Canvas, field: usize, text: &str) {
        press(i, c, Hit::Field(field));
        for ch in text.chars() {
            i.key(&Key::Character(ch.to_string().into()), Some(&ch.to_string()), ModifiersState::empty());
        }
        i.render(c);
    }
    fn begin(i: &mut Installer, c: &mut Canvas) {
        i.render(c);
        i.since = Instant::now() - Duration::from_millis(2600);
        i.render(c);
        shot(c, &format!("inst-{:?}-0-hello.png", i.mode));
        i.key(&Key::Named(NamedKey::Space), None, ModifiersState::empty());
    }
    fn finish(i: &mut Installer) {
        let end = Instant::now() + Duration::from_secs(10);
        while i.page == Page::Install && Instant::now() < end {
            i.poll();
            std::thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(i.page, Page::Done);
    }

    #[test]
    fn a_live_install_with_encryption_walks_every_page() {
        let mut i = installer(Mode::Live);
        let mut c = Canvas::new(940, 660);
        begin(&mut i, &mut c);
        assert_eq!(i.page, Page::Welcome);
        shot(&c, "inst-live-1-welcome.png");
        press(&mut i, &mut c, Hit::Next);
        shot(&c, "inst-live-2-region.png");
        press(&mut i, &mut c, Hit::Next);
        assert_eq!(i.page, Page::Where);
        press(&mut i, &mut c, Hit::Disk(0));
        shot(&c, "inst-live-3-where.png");
        press(&mut i, &mut c, Hit::Next);
        assert_eq!(i.page, Page::Encrypt);
        press(&mut i, &mut c, Hit::Encrypt);
        press(&mut i, &mut c, Hit::Next);
        assert!(i.page == Page::Encrypt && !i.error.is_empty(), "a passphrase is needed");
        typed(&mut i, &mut c, PHRASE, "ocean pearl");
        typed(&mut i, &mut c, PHRASE2, "ocean pearl");
        shot(&c, "inst-live-4-encrypt.png");
        press(&mut i, &mut c, Hit::Next);
        typed(&mut i, &mut c, USER, "ada");
        typed(&mut i, &mut c, PASS, "pearl123");
        typed(&mut i, &mut c, PASS2, "pearl123");
        shot(&c, "inst-live-5-account.png");
        press(&mut i, &mut c, Hit::Next);
        assert_eq!(i.page, Page::Options);
        shot(&c, "inst-live-6-options.png");
        press(&mut i, &mut c, Hit::Next);
        i.next();
        assert!(i.page == Page::Review && i.error.contains("Tick the box"), "not before the box is ticked");
        press(&mut i, &mut c, Hit::Confirm);
        shot(&c, "inst-live-7-review.png");
        let cfg = i.config().unwrap();
        assert!(cfg.encrypt && cfg.passphrase == "ocean pearl" && cfg.username == "ada" && !cfg.setup_later && cfg.firewall && cfg.drivers && cfg.validate().is_ok());
        press(&mut i, &mut c, Hit::Next);
        i.poll();
        i.render(&mut c);
        shot(&c, "inst-live-8-progress.png");
        finish(&mut i);
        i.render(&mut c);
        shot(&c, "inst-live-9-done.png");
    }

    #[test]
    fn flashing_onto_chosen_partitions_asks_for_no_account() {
        let mut i = installer(Mode::Flash);
        let mut c = Canvas::new(1280, 800);
        begin(&mut i, &mut c);
        shot(&c, "inst-flash-1-welcome.png");
        press(&mut i, &mut c, Hit::Next);
        press(&mut i, &mut c, Hit::Next);
        press(&mut i, &mut c, Hit::Manual);
        shot(&c, "inst-flash-2-where.png");
        press(&mut i, &mut c, Hit::Next);
        assert_eq!(i.page, Page::Partitions);
        press(&mut i, &mut c, Hit::Next);
        assert!(i.error.contains("Use for Nacre"));
        editor(&mut i, &mut c, "part:/dev/vda2");
        editor(&mut i, &mut c, "role:system");
        editor(&mut i, &mut c, "part:/dev/vda1");
        editor(&mut i, &mut c, "role:efi");
        shot(&c, "inst-flash-3-partitions.png");
        press(&mut i, &mut c, Hit::Next);
        press(&mut i, &mut c, Hit::Next);
        assert_eq!(i.page, Page::Options, "no account page");
        press(&mut i, &mut c, Hit::Next);
        press(&mut i, &mut c, Hit::Confirm);
        shot(&c, "inst-flash-4-review.png");
        let cfg = i.config().unwrap();
        assert!(cfg.setup_later && cfg.username.is_empty() && cfg.validate().is_ok(), "{:?}", cfg.validate());
        assert_eq!(cfg.target, Target::Partitions { root: "/dev/vda2".into(), efi: Some("/dev/vda1".into()), boot: None, format_efi: false });
        press(&mut i, &mut c, Hit::Next);
        finish(&mut i);
        i.render(&mut c);
        shot(&c, "inst-flash-5-done.png");
    }

    #[test]
    fn the_pointer_redraws_only_what_it_changes() {
        let mut i = installer(Mode::Flash);
        let mut c = Canvas::new(2560, 1440);
        begin(&mut i, &mut c);
        i.render(&mut c);
        let (r, _) = i.hits.iter().find(|(_, h)| *h == Hit::Next).copied().unwrap();
        let k = i.zoom;
        assert!(!i.moved(3.0, 3.0) && !i.moved(5.0, 9.0), "over nothing");
        assert!(i.moved((r.x + 5.0) * k, (r.y + 25.0) * k), "onto the button");
        assert!(!i.moved((r.x + 9.0) * k, (r.y + 25.0) * k), "still on it");
        assert!(i.moved(3.0, 3.0), "off it again");
    }

    /// The kept backdrop gives the same picture as one drawn afresh, and follows the look.
    #[test]
    fn the_card_follows_the_look_though_it_is_drawn_once() {
        let mut i = installer(Mode::Setup);
        let mut c = Canvas::new(1280, 800);
        i.page = Page::Appearance;
        i.render(&mut c);
        let at = |c: &Canvas| c.pm.pixel(640 - 400, 400).unwrap().red();
        let dark = at(&c);
        i.render(&mut c);
        assert_eq!(at(&c), dark);
        press(&mut i, &mut c, Hit::Dark(false));
        assert!(at(&c) > 200 && dark < 80, "light {} dark {dark}", at(&c));
    }

    #[test]
    fn without_a_graphics_driver_the_live_installer_keeps_the_screen() {
        let mut i = installer(Mode::Live);
        let mut c = Canvas::new(1920, 1080);
        i.page = Page::Welcome;
        i.render(&mut c);
        assert!(!i.own_screen() && c.pm.pixel(5, 5).unwrap().alpha() == 0, "a window of glass");
        i.without_graphics();
        i.render(&mut c);
        assert!(i.own_screen() && c.pm.data().chunks_exact(4).all(|p| p[3] == 255), "solid from corner to corner");
        shot(&c, "inst-live-software-welcome.png");
    }

    #[test]
    fn a_click_moves_the_cursor_in_the_boxes() {
        let mut i = installer(Mode::Live);
        let mut c = Canvas::new(940, 660);
        begin(&mut i, &mut c);
        press(&mut i, &mut c, Hit::Next);
        press(&mut i, &mut c, Hit::Next);
        press(&mut i, &mut c, Hit::Disk(0));
        press(&mut i, &mut c, Hit::Next);
        press(&mut i, &mut c, Hit::Next);
        assert_eq!(i.page, Page::Account);
        i.fields[HOST].clear();
        typed(&mut i, &mut c, HOST, "nacrebox");
        let r = i.hits.iter().find(|(_, h)| *h == Hit::Field(HOST)).unwrap().0;
        let x = r.x + 12.0 + c.text_width("nacre", 14.0, false);
        i.click(x * i.zoom, (r.y + 34.0) * i.zoom);
        i.release();
        let key = |i: &mut Installer, s: &str| i.key(&Key::Character(s.into()), Some(s), ModifiersState::empty());
        key(&mut i, "-");
        assert_eq!(i.fields[HOST], "nacre-box");
        // dots take clicks too
        typed(&mut i, &mut c, PASS, "pearl123");
        let r = i.hits.iter().find(|(_, h)| *h == Hit::Field(PASS)).unwrap().0;
        let x = r.x + 12.0 + 5.0 * c.text_width("•", 14.0, false);
        i.click(x * i.zoom, (r.y + 34.0) * i.zoom);
        i.release();
        key(&mut i, "!");
        assert_eq!(i.fields[PASS], "pearl!123");
        i.render(&mut c);
        i.key(&Key::Named(NamedKey::Backspace), None, ModifiersState::empty());
        i.key(&Key::Named(NamedKey::Home), None, ModifiersState::empty());
        i.key(&Key::Named(NamedKey::Delete), None, ModifiersState::empty());
        assert_eq!(i.fields[PASS], "earl123");
    }

    #[test]
    fn the_first_start_sets_up_the_owner() {
        let mut i = installer(Mode::Setup);
        i.encrypted_system = true;
        let mut c = Canvas::new(1280, 800);
        begin(&mut i, &mut c);
        assert_eq!(i.page, Page::Region);
        assert!(!i.hits.iter().any(|h| h.1 == Hit::Back));
        // keyboard from the list
        press(&mut i, &mut c, Hit::Field(KEYBOARD));
        for ch in "german".chars() {
            i.key(&Key::Character(ch.to_string().into()), Some(&ch.to_string()), ModifiersState::empty());
        }
        i.render(&mut c);
        shot(&c, "inst-setup-1-keyboard.png");
        i.key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty());
        i.render(&mut c);
        assert!(i.fields[KEYBOARD] == "de" || i.fields[KEYBOARD].starts_with("de"), "{}", i.fields[KEYBOARD]);
        press(&mut i, &mut c, Hit::Next);
        typed(&mut i, &mut c, USER, "ada");
        typed(&mut i, &mut c, PASS, "pearl123");
        typed(&mut i, &mut c, PASS2, "pearl123");
        press(&mut i, &mut c, Hit::Next);
        press(&mut i, &mut c, Hit::Dark(false));
        assert!(i.tokens.text[0] < 100, "dark text on the light card: {:?}", i.tokens.text);
        shot(&c, "inst-setup-2-appearance.png");
        press(&mut i, &mut c, Hit::Next);
        shot(&c, "inst-setup-3-review.png");
        assert!(i.setup().validate().is_ok() && !i.setup().dark);
        press(&mut i, &mut c, Hit::Next);
        finish(&mut i);
        i.render(&mut c);
        shot(&c, "inst-setup-4-done.png");
    }

    /// Whatever size the window ends up with, every control stays inside it and can be clicked.
    #[test]
    fn every_page_fits_its_window() {
        for (mode, software) in [(Mode::Live, false), (Mode::Live, true), (Mode::Flash, false), (Mode::Setup, false)] {
            let mut i = installer(mode);
            if software {
                i.without_graphics();
            }
            i.disk_sel = Some(0);
            i.encrypt = true;
            for (w, h) in [(940u32, 660u32), (800, 520), (640, 700), (1900, 1000)] {
                let mut c = Canvas::new(w, h);
                for page in i.flow().into_iter().filter(|p| *p != Page::Hello).chain([Page::Failed]) {
                    i.page = page;
                    i.render(&mut c);
                    let (lw, lh) = c.logical_size();
                    for (r, hit) in &i.hits {
                        assert!(r.x >= -0.5 && r.y >= -0.5 && r.right() <= lw + 0.5 && r.bottom() <= lh + 0.5, "{mode:?} {w}x{h} {page:?} {hit:?}: {r:?} outside {lw}x{lh}");
                    }
                    // controls do not sit on top of each other (the partition editor's bar and list repeat targets)
                    let solid: Vec<_> = i.hits.iter().filter(|h| !matches!(h.1, Hit::Editor(_))).collect();
                    for (a, x) in solid.iter().enumerate() {
                        for y in &solid[a + 1..] {
                            let overlap = (x.0.right().min(y.0.right()) - x.0.x.max(y.0.x)).max(0.0) * (x.0.bottom().min(y.0.bottom()) - x.0.y.max(y.0.y)).max(0.0);
                            assert!(overlap < 8.0, "{mode:?} {page:?}: {:?} and {:?} overlap", x.1, y.1);
                        }
                    }
                }
            }
        }
    }
}
