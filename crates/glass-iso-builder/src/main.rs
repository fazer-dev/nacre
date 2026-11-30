//! glass-iso-builder: Nacre's ISO Creator. It builds a live system with an installer, or a medium that writes Nacre to
//! disks (set up at their first start), with your choice of apps, packages, install defaults and files.
//!   glass-iso-builder                the app
//!   glass-iso-builder --check        print the preflight checklist and exit (exit code 1 if something is missing)
//!   glass-iso-builder --stage DIR    prepare a build of the saved choices into DIR and print the command that builds it
//!   glass-iso-builder --dry-run      the full interface with a simulated build (no root, nothing written)
//! Folders are chosen with the file picker (Browse) or typed.
//! Keys: Tab / Shift+Tab move, Space toggles, Enter activates, Esc cancels a running build.
use glass_installer::choices;
use glass_iso_builder::recipe::{INCLUDED, OPTIONAL, count_files, expand, package_files};
use glass_iso_builder::*;
use glass_ui::caret::{Caret, Style};
use glass_ui::edit::{Mods, Outcome};
use glass_ui::picker::{self, Browse};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Window, WindowId};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Image,
    Apps,
    Defaults,
    Files,
    Build,
}
const TABS: [(Tab, &str); 5] = [(Tab::Image, "Image"), (Tab::Apps, "Apps"), (Tab::Defaults, "Defaults"), (Tab::Files, "Files"), (Tab::Build, "Build")];

/// A yes/no choice.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Flag {
    Offline,
    Serial,
    Encrypt,
    Autologin,
    LoginScreen,
    Firewall,
    Drivers,
    Gaming,
    Dark,
    MySettings,
    Pkexec,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Tab(Tab),
    Field(usize),
    /// Choose this field's folder in the file picker.
    Browse(usize),
    Type(bool),
    Included(usize),
    Optional(usize),
    Flag(Flag),
    Build,
    Cancel,
    Vm,
    Folder,
}

const NAME: usize = 0;
const OUT: usize = 1;
const SRC: usize = 2;
const PACKAGES: usize = 3;
const AUR: usize = 4;
const PKGDIR: usize = 5;
const FLATPAKS: usize = 6;
const HOST: usize = 7;
const LOCALE: usize = 8;
const KEYBOARD: usize = 9;
const ZONE: usize = 10;
const HOMEFILES: usize = 11;
const SYSFILES: usize = 12;
const PASSWORD: usize = 13;
const LABELS: [&str; 14] = ["Image name", "Save the image in", "Nacre programs", "More packages (space separated)", "AUR packages", "Folder of package files (*.pkg.tar.zst)", "Flatpak apps (IDs such as org.gimp.GIMP)", "Computer name (empty: nacre)", "Language", "Keyboard layout", "Time zone", "Folder copied into every new user's home", "Folder copied over the system (laid out like /)", "Administrator password"];
const DROPDOWNS: [usize; 3] = [LOCALE, KEYBOARD, ZONE];
/// The fields that name a folder.
const PATHS: [usize; 5] = [OUT, SRC, PKGDIR, HOMEFILES, SYSFILES];
const ASK: &str = "Let the person installing choose";

enum Msg {
    Line(String),
    Exited(i32),
}

struct Builder {
    tab: Tab,
    recipe: Recipe,
    saved: Recipe,
    recipe_file: PathBuf,
    fields: [String; 14],
    pkexec: bool,
    rootless: bool,
    focus: usize,
    checks: Vec<Check>,
    checked: Instant,
    /// What the folders hold, refreshed with the checklist.
    folder_notes: [String; 3],
    progress: Progress,
    log: Vec<String>,
    running: bool,
    dry: bool,
    rx: Option<Receiver<Msg>>,
    child_pid: Option<u32>,
    status: String,
    status_ok: bool,
    started: Option<Instant>,
    hits: Vec<(Rect, Hit)>,
    order: Vec<Hit>,
    mouse: (f32, f32),
    zoom: f32,
    tokens: Tokens,
    tools: PathBuf,
    choices: [Vec<(String, String)>; 3],
    dropdown: Option<(usize, glass_ui::dropdown::Dropdown)>,
    dd_input: glass_ui::dropdown::Input,
    dd_typed: String,
    carets: [Caret; 14],
    /// The pointer is held down in this field, selecting.
    held: Option<usize>,
    shift: bool,
    browse: Browse<usize>,
}

fn uid_gid() -> (u32, u32) {
    let g = |a: &str| Command::new("id").arg(a).output().ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).unwrap_or(1000);
    (g("-u"), g("-g"))
}

impl Builder {
    fn new(dry: bool) -> Builder {
        let tools = find_tools().unwrap_or_else(|| PathBuf::from("tools/iso"));
        let src = find_programs().unwrap_or_else(|| PathBuf::from("target/release"));
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        let root = std::fs::canonicalize(tools.join("../..")).unwrap_or_else(|_| tools.join("../.."));
        let out = if root.join("Cargo.toml").exists() { root.join("build/iso/out") } else { PathBuf::from(&home).join("nacre-images") };
        let recipe_file = glass_ui::settings::config_dir().join("iso-recipe.json");
        let recipe = Recipe::load(&recipe_file);
        let mut fields: [String; 14] = Default::default();
        fields[OUT] = out.to_string_lossy().to_string();
        fields[SRC] = src.to_string_lossy().to_string();
        for (i, v) in [(NAME, &recipe.name), (PACKAGES, &recipe.packages), (AUR, &recipe.aur), (PKGDIR, &recipe.package_folder), (FLATPAKS, &recipe.flatpaks), (HOST, &recipe.hostname), (LOCALE, &recipe.locale), (KEYBOARD, &recipe.keyboard), (ZONE, &recipe.timezone), (HOMEFILES, &recipe.home_files), (SYSFILES, &recipe.system_files)] {
            fields[i] = v.clone();
        }
        let with_ask = |v: Vec<(String, String)>| std::iter::once((String::new(), ASK.to_string())).chain(v).collect::<Vec<_>>();
        let layouts = glass_ui::input::available_layouts().into_iter().map(|(c, n)| (c.clone(), format!("{n}  ·  {c}"))).collect();
        let mut b = Builder {
            tab: Tab::Image,
            saved: recipe.clone(),
            recipe,
            recipe_file,
            fields,
            pkexec: false,
            rootless: rootless_possible(),
            focus: 0,
            checks: vec![],
            checked: Instant::now() - Duration::from_secs(60),
            folder_notes: Default::default(),
            progress: Progress::default(),
            log: vec![],
            running: false,
            dry,
            rx: None,
            child_pid: None,
            status: String::new(),
            status_ok: true,
            started: None,
            hits: vec![],
            order: vec![],
            mouse: (-1.0, -1.0),
            zoom: 1.0,
            tokens: Tokens::from_settings(&Settings::load()),
            tools,
            choices: [with_ask(choices::locales()), with_ask(layouts), with_ask(choices::timezones())],
            dropdown: None,
            dd_input: Default::default(),
            dd_typed: String::new(),
            carets: Default::default(),
            held: None,
            shift: false,
            browse: Default::default(),
        };
        b.refresh();
        b
    }
    /// The recipe as the fields have it now.
    fn sync(&mut self) {
        let f = &self.fields;
        let r = &mut self.recipe;
        (r.name, r.packages, r.aur, r.package_folder, r.flatpaks) = (f[NAME].clone(), f[PACKAGES].clone(), f[AUR].clone(), f[PKGDIR].clone(), f[FLATPAKS].clone());
        (r.hostname, r.locale, r.keyboard, r.timezone, r.home_files, r.system_files) = (f[HOST].clone(), f[LOCALE].clone(), f[KEYBOARD].clone(), f[ZONE].clone(), f[HOMEFILES].clone(), f[SYSFILES].clone());
    }
    /// Keep the choices for next time.
    fn keep(&mut self) {
        self.sync();
        if self.recipe != self.saved && !self.dry && self.recipe.save(&self.recipe_file).is_ok() {
            self.saved = self.recipe.clone();
        }
    }
    fn opts(&self) -> Opts {
        Opts { tools_dir: self.tools.clone(), src_dir: PathBuf::from(&self.fields[SRC]), out_dir: expand(&self.fields[OUT]), recipe: self.recipe.clone() }
    }
    fn auth(&self) -> Auth {
        if uid_is_root() {
            Auth::Root
        } else if self.rootless {
            Auth::Rootless
        } else if self.pkexec && which("pkexec") {
            Auth::Pkexec
        } else {
            Auth::Password
        }
    }
    fn refresh(&mut self) {
        self.keep();
        self.checks = preflight(&self.opts(), self.auth());
        let note = |path: &str, files: &dyn Fn(&std::path::Path) -> String| {
            if path.trim().is_empty() {
                return String::new();
            }
            let d = expand(path);
            if d.is_dir() { files(&d) } else { "This folder does not exist".to_string() }
        };
        let counted = |d: &std::path::Path| {
            let n = count_files(d, 20_001);
            format!("{} file{} will be copied", if n > 20_000 { "More than 20000".to_string() } else { n.to_string() }, if n == 1 { "" } else { "s" })
        };
        self.folder_notes = [note(&self.fields[PKGDIR], &|d| match package_files(d).len() {
            0 => "No package files in this folder".into(),
            n => format!("{n} package file{}", if n == 1 { "" } else { "s" }),
        }), note(&self.fields[HOMEFILES], &counted), note(&self.fields[SYSFILES], &counted)];
        self.checked = Instant::now();
    }
    fn can_build(&self) -> bool {
        !self.running && (self.dry || all_ok(&self.checks)) && (self.auth() != Auth::Password || !self.fields[PASSWORD].is_empty() || self.dry)
    }
    fn iso(&self) -> Option<PathBuf> {
        iso_path(&self.opts())
    }

    fn build(&mut self) {
        self.refresh();
        if !self.can_build() {
            self.status = if self.auth() == Auth::Password && self.fields[PASSWORD].is_empty() { "Enter the administrator password to start".into() } else { "Fix the items marked with a cross first".into() };
            self.status_ok = false;
            return;
        }
        self.log.clear();
        self.progress = Progress::default();
        self.status = String::new();
        self.running = true;
        self.started = Some(Instant::now());
        let (tx, rx) = channel();
        self.rx = Some(rx);
        if self.dry {
            std::thread::spawn(move || {
                for l in ["building the ISO into /tmp/out (simulated)", ":: Retrieving packages...", "[mkarchiso] INFO: Installing packages to '/x/airootfs/'..."] {
                    let _ = tx.send(Msg::Line(l.into()));
                    std::thread::sleep(Duration::from_millis(300));
                }
                for i in 0..120 {
                    let _ = tx.send(Msg::Line(format!("installing package-{i}...")));
                    std::thread::sleep(Duration::from_millis(25));
                }
                for l in ["[mkarchiso] INFO: Creating SquashFS image, this may take some time...", "[mkarchiso] INFO: Creating FAT image of size: 23 MiB...", "[mkarchiso] INFO: Creating ISO image..."] {
                    let _ = tx.send(Msg::Line(l.into()));
                    std::thread::sleep(Duration::from_millis(600));
                }
                let _ = tx.send(Msg::Exited(0));
            });
            return;
        }
        let (uid, gid) = uid_gid();
        let opts = self.opts();
        let settings = glass_ui::settings::config_dir().join("settings.json");
        if let Err(e) = std::fs::create_dir_all(&opts.out_dir).map_err(|e| format!("{}: {e}", opts.out_dir.display())).and_then(|_| opts.recipe.stage(&opts.staging(), &settings)) {
            (self.running, self.status, self.status_ok) = (false, e, false);
            return;
        }
        let launch = build_launch(&opts, self.auth(), &self.fields[PASSWORD], uid, gid);
        self.log.push(format!("$ {}", describe(&launch)));
        let mut cmd = Command::new(&launch.prog);
        cmd.args(&launch.args).stdin(if launch.stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        match cmd.spawn() {
            Err(e) => {
                self.running = false;
                self.status = format!("Could not start: {e}");
                self.status_ok = false;
            }
            Ok(mut child) => {
                self.child_pid = Some(child.id());
                if let (Some(s), Some(mut si)) = (launch.stdin.clone(), child.stdin.take()) {
                    let _ = si.write_all(s.as_bytes());
                }
                self.fields[PASSWORD].clear(); // the password is gone from memory-visible state right after use
                for r in [child.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>)].into_iter().flatten() {
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        // pacman and mkarchiso redraw progress with carriage returns: split on both
                        let mut buf = Vec::new();
                        let mut rd = BufReader::new(r);
                        loop {
                            buf.clear();
                            match rd.read_until(b'\n', &mut buf) {
                                Ok(0) | Err(_) => break,
                                Ok(_) => {
                                    for part in String::from_utf8_lossy(&buf).split(['\n', '\r']) {
                                        if !part.trim().is_empty() {
                                            let _ = tx.send(Msg::Line(part.to_string()));
                                        }
                                    }
                                }
                            }
                        }
                    });
                }
                std::thread::spawn(move || {
                    let code = child.wait().map(|s| s.code().unwrap_or(-1)).unwrap_or(-1);
                    let _ = tx.send(Msg::Exited(code));
                });
            }
        }
    }
    fn cancel(&mut self) {
        if let Some(pid) = self.child_pid {
            let _ = Command::new("kill").args(["-TERM", &pid.to_string()]).status();
            self.status = "Cancelling…".into();
        } else if self.dry {
            self.rx = None;
            self.running = false;
            self.status = "Cancelled".into();
        }
    }
    fn poll(&mut self) -> bool {
        let mut msgs = vec![];
        if let Some(rx) = &self.rx {
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
        }
        let changed = !msgs.is_empty();
        for m in msgs {
            match m {
                Msg::Line(l) => {
                    self.progress.line(&l);
                    self.log.push(l);
                    if self.log.len() > 500 {
                        self.log.remove(0);
                    }
                }
                Msg::Exited(code) => {
                    self.running = false;
                    self.rx = None;
                    self.child_pid = None;
                    if code == 0 {
                        self.progress.done();
                        let secs = self.started.map(|s| s.elapsed().as_secs()).unwrap_or(0);
                        self.status = match self.iso() {
                            Some(p) => format!("Done in {}m {}s: {}", secs / 60, secs % 60, p.display()),
                            None => "Finished".into(),
                        };
                        self.status_ok = true;
                    } else {
                        self.status = if code == 1 && self.log.iter().any(|l| l.contains("incorrect password") || l.contains("Sorry, try again")) { "The administrator password was not accepted".into() } else { format!("The build stopped (exit code {code}). See the log below.") };
                        self.status_ok = false;
                    }
                }
            }
        }
        if let Some((i, chosen)) = self.browse.poll() {
            if let Some(path) = chosen.into_iter().next().filter(|_| !self.running) {
                self.fields[i] = path.display().to_string();
                self.carets[i].reset();
                self.refresh();
            }
            return true;
        }
        if !self.running && self.checked.elapsed() > Duration::from_secs(4) {
            self.refresh();
            return true;
        }
        changed
    }
    fn open_folder(&self) {
        let _ = Command::new("xdg-open").arg(expand(&self.fields[OUT])).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
    fn try_vm(&mut self) {
        let Some(iso) = self.iso() else {
            self.status = "Build the ISO first".into();
            self.status_ok = false;
            return;
        };
        let code = "/usr/share/edk2/x64/OVMF_CODE.4m.fd";
        let vars_src = "/usr/share/edk2/x64/OVMF_VARS.4m.fd";
        if !std::path::Path::new(code).exists() {
            self.status = "Install edk2-ovmf and qemu-desktop to try the ISO in a virtual machine".into();
            self.status_ok = false;
            return;
        }
        let dir = std::env::temp_dir().join(format!("glass-vm-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let (vars, disk) = (dir.join("vars.fd"), dir.join("disk.qcow2"));
        let _ = std::fs::copy(vars_src, &vars);
        let _ = Command::new("qemu-img").args(["create", "-f", "qcow2"]).arg(&disk).arg("24G").stdout(Stdio::null()).status();
        let mut args: Vec<String> = ["-machine", "q35", "-m", "4096", "-smp", "4", "-device", "virtio-vga", "-display", "gtk", "-nic", "user,model=virtio-net-pci", "-device", "qemu-xhci", "-device", "usb-kbd", "-device", "usb-tablet"].iter().map(|s| s.to_string()).collect();
        args.extend(["-drive".into(), format!("if=pflash,format=raw,readonly=on,file={code}"), "-drive".into(), format!("if=pflash,format=raw,file={}", vars.display()), "-drive".into(), format!("file={},if=virtio,format=qcow2", disk.display()), "-cdrom".into(), iso.to_string_lossy().to_string(), "-boot".into(), "d".into()]);
        if std::path::Path::new("/dev/kvm").exists() {
            args.extend(["-enable-kvm".into(), "-cpu".into(), "host".into()]);
        }
        match Command::new("qemu-system-x86_64").args(&args).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            Ok(_) => {
                self.status = "Virtual machine started with a blank 24 GB disk (internet through NAT)".into();
                self.status_ok = true;
            }
            Err(e) => {
                self.status = format!("Could not start QEMU: {e}");
                self.status_ok = false;
            }
        }
    }
    fn flag(&mut self, f: Flag) -> &mut bool {
        match f {
            Flag::Offline => &mut self.recipe.offline,
            Flag::Serial => &mut self.recipe.serial,
            Flag::Encrypt => &mut self.recipe.encrypt,
            Flag::Autologin => &mut self.recipe.autologin,
            Flag::LoginScreen => &mut self.recipe.login_screen,
            Flag::Firewall => &mut self.recipe.firewall,
            Flag::Drivers => &mut self.recipe.drivers,
            Flag::Gaming => &mut self.recipe.gaming,
            Flag::Dark => &mut self.recipe.dark,
            Flag::MySettings => &mut self.recipe.my_settings,
            Flag::Pkexec => &mut self.pkexec,
        }
    }
    fn goto(&mut self, t: Tab) {
        self.tab = t;
        self.focus = TABS.iter().position(|x| x.0 == t).unwrap_or(0);
        self.dropdown = None;
        self.refresh();
    }
    fn open_dropdown(&mut self, i: usize) {
        let Some((r, _)) = self.hits.iter().find(|(_, h)| *h == Hit::Field(i)).copied() else { return };
        let list = &self.choices[i - LOCALE];
        let at = list.iter().position(|(v, _)| *v == self.fields[i]).unwrap_or(0);
        self.dropdown = Some((i, glass_ui::dropdown::Dropdown::new(list.iter().map(|(_, l)| l.clone()).collect(), at, Rect::new(r.x, r.y + 18.0, r.w, 30.0))));
        self.dd_input = Default::default();
        self.dd_typed.clear();
    }
    fn activate(&mut self, h: Hit) {
        // choices are fixed while an image is being built
        if self.running && !matches!(h, Hit::Tab(_) | Hit::Cancel | Hit::Folder) {
            return;
        }
        match h {
            Hit::Tab(t) => return self.goto(t),
            Hit::Type(flash) => self.recipe.flash = flash,
            Hit::Included(i) => {
                let name = INCLUDED[i].0.to_string();
                if !self.recipe.removed.remove(&name) {
                    self.recipe.removed.insert(name);
                }
            }
            Hit::Optional(i) => {
                let name = OPTIONAL[i].0.to_string();
                if !self.recipe.apps.remove(&name) {
                    self.recipe.apps.insert(name);
                }
            }
            Hit::Flag(f) => {
                let v = self.flag(f);
                *v = !*v;
            }
            Hit::Build => return self.build(),
            Hit::Cancel => return self.cancel(),
            Hit::Vm => return self.try_vm(),
            Hit::Folder => return self.open_folder(),
            Hit::Field(i) if DROPDOWNS.contains(&i) => return self.open_dropdown(i),
            Hit::Field(_) => return,
            Hit::Browse(i) => {
                let r = picker::Request::folder(LABELS[i]).from_typed(&self.fields[i]);
                if let Err(e) = self.browse.ask(i, &r) {
                    (self.status, self.status_ok) = (e, false);
                }
                return;
            }
        }
        self.refresh();
    }
    fn key(&mut self, k: &Key, text: Option<&str>, mods: ModifiersState) {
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
        match k {
            Key::Named(NamedKey::Tab) => {
                self.focus = if mods.shift_key() { (self.focus + n - 1) % n } else { (self.focus + 1) % n };
                return;
            }
            Key::Named(NamedKey::Escape) => {
                if self.running {
                    self.cancel();
                }
                return;
            }
            Key::Named(NamedKey::Enter) => {
                match self.order.get(self.focus).copied() {
                    Some(Hit::Field(PASSWORD)) => self.build(),
                    Some(Hit::Field(i)) if !DROPDOWNS.contains(&i) => self.focus = (self.focus + 1) % n,
                    Some(h) => self.activate(h),
                    None => {}
                }
                return;
            }
            _ => {}
        }
        match self.order.get(self.focus).copied() {
            Some(Hit::Field(i)) if DROPDOWNS.contains(&i) => {
                if matches!(k, Key::Named(NamedKey::Space | NamedKey::ArrowDown)) {
                    self.open_dropdown(i);
                }
            }
            Some(Hit::Field(i)) if !self.running => {
                let m = Mods { ctrl: mods.control_key(), alt: mods.alt_key(), shift: mods.shift_key() };
                if let Some(key) = glass_app::translate(k, text, m) {
                    match self.carets[i].key(&mut self.fields[i], key, m, 400, i == PASSWORD) {
                        Outcome::Copy(t, _) => drop(glass_app::clipboard::copy(&t)),
                        Outcome::Paste => {
                            if let Some(t) = glass_app::clipboard::paste() {
                                self.carets[i].insert(&mut self.fields[i], t.lines().next().unwrap_or(""), 400);
                            }
                        }
                        _ => {}
                    }
                } else if let Some(t) = text {
                    self.carets[i].insert(&mut self.fields[i], t, 400);
                }
                if i != PASSWORD {
                    self.refresh();
                }
            }
            Some(h) if matches!(k, Key::Named(NamedKey::Space)) => self.activate(h),
            _ => {}
        }
    }
    fn click(&mut self, x: f32, y: f32) {
        if self.dropdown.is_some() {
            self.dd_input.clicked = true;
            return;
        }
        let (x, y) = (x / self.zoom, y / self.zoom);
        if let Some(h) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h) {
            if let Some(p) = self.order.iter().position(|o| *o == h) {
                self.focus = p;
            }
            if let Hit::Field(i) = h {
                if !DROPDOWNS.contains(&i) {
                    // the cursor goes where the box was clicked
                    self.carets[i].press(&self.fields[i], x, self.shift);
                    self.held = Some(i);
                }
            }
            self.activate(h);
        }
    }
    /// The pointer moved (in window units).
    fn moved(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if let Some(i) = self.held {
            self.carets[i].drag(&self.fields[i], x / self.zoom);
        }
    }
    fn release(&mut self) {
        if let Some(i) = self.held.take() {
            self.carets[i].release();
        }
    }

    // ------------------------------------------------------------------------------------------------ drawing
    fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        // designed for 860 x 640: scaled to whatever the window really has, so nothing is cut off
        c.set_scale(1.0);
        c.clear();
        self.zoom = (c.width() / 860.0).min(c.height() / 640.0).clamp(0.3, 4.0);
        c.set_scale(self.zoom);
        let (w, h) = c.logical_size();
        let key = glass_ui::tokens::GLASS_KEY;
        let bg = if t.opaque || t.high_contrast { t.opaque_surface } else { [key[0], key[1], key[2], 255] };
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, bg);
        self.hits.clear();
        self.order.clear();
        let mouse = self.mouse;
        self.mouse = if self.dropdown.is_some() { (-1.0e4, -1.0e4) } else { (mouse.0 / self.zoom, mouse.1 / self.zoom) };
        let left = ((w - 860.0) / 2.0).max(0.0);
        // the side bar
        glass_ui::brand::lockup(c, left + 18.0, 34.0, 28.0, "", t.text, t.text_dim);
        c.text(left + 20.0, 66.0, "ISO Creator", 12.5, false, t.text_dim);
        for (i, (tab, name)) in TABS.iter().enumerate() {
            let r = Rect::new(left + 14.0, 84.0 + i as f32 * 40.0, 150.0, 34.0);
            let on = self.tab == *tab;
            self.order.push(Hit::Tab(*tab));
            let focused = self.order.len() - 1 == self.focus;
            self.hits.push((r, Hit::Tab(*tab)));
            if on || r.contains(self.mouse.0, self.mouse.1) {
                c.fill_rrect(r, 10.0, if on { [t.accent[0], t.accent[1], t.accent[2], 80] } else { t.wash(20) });
            }
            if focused {
                c.stroke_rrect(r.inset(0.5), 10.0, 1.5, t.text);
            }
            c.text(r.x + 14.0, r.y + 22.0, name, 14.0, on, t.text);
        }
        c.fill_rrect(Rect::new(left + 178.0, 16.0, 1.0, h - 32.0), 0.0, t.wash(30));
        let x = left + 198.0;
        let cw = (w - x - 22.0).min(640.0);
        match self.tab {
            Tab::Image => self.tab_image(c, x, cw),
            Tab::Apps => self.tab_apps(c, x, cw),
            Tab::Defaults => self.tab_defaults(c, x, cw),
            Tab::Files => self.tab_files(c, x, cw),
            Tab::Build => self.tab_build(c, x, cw, h),
        }
        // a running build shows in the side bar wherever you are
        if self.running && self.tab != Tab::Build {
            c.text(left + 20.0, h - 34.0, &format!("Building  {}%", (self.progress.value * 100.0) as u32), 12.0, true, t.text);
            let bar = Rect::new(left + 20.0, h - 24.0, 140.0, 5.0);
            c.fill_rrect(bar, 2.5, t.wash(40));
            c.fill_rrect(Rect::new(bar.x, bar.y, (bar.w * self.progress.value).max(5.0), 5.0), 2.5, t.accent);
        }
        self.mouse = mouse;
        if let Some((i, d)) = self.dropdown.as_mut() {
            let i = *i;
            d.type_text(&std::mem::take(&mut self.dd_typed));
            let mut input = std::mem::take(&mut self.dd_input);
            (input.mx, input.my) = (mouse.0 / self.zoom, mouse.1 / self.zoom);
            match d.draw(c, &t, w, h, input) {
                glass_ui::dropdown::Outcome::Open => {}
                glass_ui::dropdown::Outcome::Pick(k) => {
                    self.fields[i] = self.choices[i - LOCALE][k].0.clone();
                    self.dropdown = None;
                    self.refresh();
                }
                glass_ui::dropdown::Outcome::Close => self.dropdown = None,
            }
        }
    }
    fn head(&self, c: &mut Canvas, x: f32, cw: f32, title: &str, sub: &str) {
        c.text(x, 42.0, title, 22.0, true, self.tokens.text);
        let sub = c.ellipsize(sub, 12.5, false, cw);
        c.text(x, 64.0, &sub, 12.5, false, self.tokens.text_dim);
    }
    fn note(&self, c: &mut Canvas, x: f32, y: f32, cw: f32, text: &str, bad: bool) {
        let text = c.ellipsize(text, 12.0, false, cw);
        c.text(x, y, &text, 12.0, false, if bad { self.tokens.danger } else { self.tokens.text_dim });
    }
    fn tab_image(&mut self, c: &mut Canvas, x: f32, cw: f32) {
        self.head(c, x, cw, "Image", "What kind of installation medium to make.");
        let half = (cw - 12.0) / 2.0;
        for (k, (flash, name, a, b)) in [(false, "Live installer", "Starts a Nacre desktop to try.", "Install from it, with full setup."), (true, "Flash writer", "Pick disks or partitions and write.", "Setup happens at the first start.")].into_iter().enumerate() {
            let r = Rect::new(x + k as f32 * (half + 12.0), 82.0, half, 84.0);
            self.card(c, r, self.recipe.flash == flash, Hit::Type(flash));
            let t = self.tokens.clone();
            c.text(r.x + 16.0, r.y + 28.0, name, 15.0, true, t.text);
            for (j, line) in [a, b].into_iter().enumerate() {
                let line = c.ellipsize(line, 12.0, false, r.w - 28.0);
                c.text(r.x + 16.0, r.y + 50.0 + j as f32 * 18.0, &line, 12.0, false, t.text_dim);
            }
        }
        self.field(c, Rect::new(x, 182.0, cw, 50.0), NAME, false);
        self.field(c, Rect::new(x, 240.0, cw, 50.0), OUT, false);
        self.field(c, Rect::new(x, 298.0, cw, 50.0), SRC, false);
        self.check(c, Rect::new(x, 362.0, cw, 30.0), "Carry every package, so installing needs no internet", self.recipe.offline, Hit::Flag(Flag::Offline));
        self.note(c, x + 32.0, 406.0, cw - 32.0, "Adds several gigabytes. Games setup still needs the internet.", false);
        self.check(c, Rect::new(x, 420.0, cw, 30.0), "Serial console in the boot menu (virtual machines, servers, tests)", self.recipe.serial, Hit::Flag(Flag::Serial));
        self.note(c, x, 480.0, cw, "Packages are fetched fresh from the Arch repositories at every build, so the image is up to date.", false);
    }
    fn tab_apps(&mut self, c: &mut Canvas, x: f32, cw: f32) {
        self.head(c, x, cw, "Apps and packages", "The Nacre apps are always included.");
        let third = cw / 3.0;
        self.note(c, x, 92.0, cw, "Comes with Nacre", false);
        for (i, (pkg, name)) in INCLUDED.iter().enumerate() {
            let on = !self.recipe.removed.contains(*pkg);
            self.check(c, Rect::new(x + i as f32 * third, 98.0, third - 8.0, 28.0), name, on, Hit::Included(i));
        }
        self.note(c, x, 146.0, cw, "Add", false);
        for (i, (pkg, name)) in OPTIONAL.iter().enumerate() {
            let on = self.recipe.apps.contains(*pkg);
            self.check(c, Rect::new(x + (i % 3) as f32 * third, 152.0 + (i / 3) as f32 * 28.0, third - 8.0, 28.0), name, on, Hit::Optional(i));
        }
        self.field(c, Rect::new(x, 330.0, cw, 50.0), PACKAGES, false);
        self.field(c, Rect::new(x, 388.0, cw, 50.0), FLATPAKS, false);
        self.field(c, Rect::new(x, 446.0, cw, 50.0), AUR, false);
        self.field(c, Rect::new(x, 504.0, cw, 50.0), PKGDIR, false);
        let note = self.folder_notes[0].clone();
        self.note(c, x, 574.0, cw, &note, note.starts_with("No ") || note.starts_with("This"));
        self.note(c, x, 594.0, cw, "Flatpak apps are installed at the first start, with internet.", false);
    }
    fn tab_defaults(&mut self, c: &mut Canvas, x: f32, cw: f32) {
        self.head(c, x, cw, "Install defaults", "What installs from this image start with. Whoever installs can still change them.");
        self.field(c, Rect::new(x, 80.0, cw, 50.0), HOST, false);
        self.field(c, Rect::new(x, 138.0, cw, 50.0), LOCALE, false);
        self.field(c, Rect::new(x, 196.0, cw, 50.0), KEYBOARD, false);
        self.field(c, Rect::new(x, 254.0, cw, 50.0), ZONE, false);
        let half = cw / 2.0;
        let list = [(Flag::Encrypt, "Encrypt the disk (asks for a passphrase)"), (Flag::Autologin, "Sign in automatically"), (Flag::LoginScreen, "Graphical login screen"), (Flag::Firewall, "Firewall and protections"), (Flag::Drivers, "Detect and add drivers"), (Flag::Gaming, "Set up for games"), (Flag::Dark, "Dark appearance")];
        for (i, (f, label)) in list.into_iter().enumerate() {
            let on = *self.flag(f);
            self.check(c, Rect::new(x + (i % 2) as f32 * half, 326.0 + (i / 2) as f32 * 34.0, half - 8.0, 30.0), label, on, Hit::Flag(f));
        }
    }
    fn tab_files(&mut self, c: &mut Canvas, x: f32, cw: f32) {
        self.head(c, x, cw, "Files", "Copy your own files into every system installed from this image.");
        self.field(c, Rect::new(x, 82.0, cw, 50.0), HOMEFILES, false);
        let note = self.folder_notes[1].clone();
        self.note(c, x, 152.0, cw, if note.is_empty() { "For example documents, wallpapers or app settings. Browse for it, or type a path such as ~/to-copy" } else { &note }, note.starts_with("This"));
        self.field(c, Rect::new(x, 180.0, cw, 50.0), SYSFILES, false);
        let note = self.folder_notes[2].clone();
        self.note(c, x, 250.0, cw, if note.is_empty() { "For example etc/hosts or usr/local/bin/tool inside the folder. These replace system files." } else { &note }, note.starts_with("This"));
        self.check(c, Rect::new(x, 282.0, cw, 30.0), "New users start with my desktop settings (appearance, taskbar, shortcuts, sound packs)", self.recipe.my_settings, Hit::Flag(Flag::MySettings));
        self.note(c, x, 344.0, cw, "Everything copied can be read by anyone who has the image. Leave out passwords and keys.", true);
    }
    fn tab_build(&mut self, c: &mut Canvas, x: f32, cw: f32, h: f32) {
        let t = self.tokens.clone();
        let what = format!("{} \u{201c}{}\u{201d}{}", if self.recipe.flash { "Flash writer" } else { "Live installer" }, self.recipe.name, if self.recipe.offline { ", installs without internet" } else { "" });
        self.head(c, x, cw, "Build", &what);
        let mut y = 78.0;
        let checks = self.checks.clone();
        for (i, ck) in checks.iter().enumerate() {
            let (cx, cy) = (x + (i % 2) as f32 * (cw / 2.0), y + (i / 2) as f32 * 20.0);
            let col = if ck.ok { [90, 200, 120, 255] } else { t.danger };
            if ck.ok {
                c.polyline(&[(cx + 1.0, cy + 8.5), (cx + 4.5, cy + 12.0), (cx + 11.0, cy + 4.0)], 1.8, col);
            } else {
                c.line(cx + 2.0, cy + 4.0, cx + 10.0, cy + 12.0, 1.8, col);
                c.line(cx + 10.0, cy + 4.0, cx + 2.0, cy + 12.0, 1.8, col);
            }
            let label = c.ellipsize(&ck.label, 12.0, false, cw / 2.0 - 24.0);
            c.text(cx + 18.0, cy + 14.0, &label, 12.0, false, if ck.ok { t.text_dim } else { t.text });
        }
        y += checks.len().div_ceil(2) as f32 * 20.0 + 4.0;
        if let Some(bad) = checks.iter().find(|c| !c.ok) {
            self.note(c, x, y + 12.0, cw, &bad.hint, true);
        }
        y += 22.0;
        if which("pkexec") && !uid_is_root() && !self.rootless {
            self.check(c, Rect::new(x, y, cw, 30.0), "Use the system password dialog", self.pkexec, Hit::Flag(Flag::Pkexec));
            y += 32.0;
        }
        if self.auth() == Auth::Password {
            self.field(c, Rect::new(x, y, cw, 50.0), PASSWORD, true);
            y += 58.0;
        }
        let can = self.can_build();
        if self.running {
            self.button(c, Rect::new(x, y, 150.0, 40.0), "Cancel", false, Hit::Cancel, true);
        } else {
            self.button(c, Rect::new(x, y, 150.0, 40.0), "Build image", true, Hit::Build, can);
        }
        let have = self.iso().is_some();
        self.button(c, Rect::new(x + 162.0, y, 150.0, 40.0), "Try in a VM", false, Hit::Vm, have && !self.running);
        self.button(c, Rect::new(x + 324.0, y, 150.0, 40.0), "Show folder", false, Hit::Folder, true);
        y += 54.0;
        let bar = Rect::new(x, y, cw, 8.0);
        c.fill_rrect(bar, 4.0, t.wash(40));
        if self.progress.value > 0.0 {
            c.fill_rrect(Rect::new(bar.x, bar.y, (bar.w * self.progress.value).max(8.0), 8.0), 4.0, t.accent);
        }
        let phase = if self.running { format!("{}  ·  {}%{}", self.progress.phase, (self.progress.value * 100.0) as u32, self.started.map(|s| format!("  ·  {}:{:02}", s.elapsed().as_secs() / 60, s.elapsed().as_secs() % 60)).unwrap_or_default()) } else { self.status.clone() };
        let phase = c.ellipsize(&phase, 13.0, true, cw);
        c.text(x, y + 28.0, &phase, 13.0, true, if self.running || self.status_ok { t.text } else { t.danger });
        y += 40.0;
        let lr = Rect::new(x, y, cw, (h - y - 18.0).max(40.0));
        c.fill_rrect(lr, 10.0, t.wash(14));
        let rows = ((lr.h - 12.0) / 16.0).max(0.0) as usize;
        let start = self.log.len().saturating_sub(rows);
        for (k, l) in self.log[start..].iter().enumerate() {
            let line = c.ellipsize(l, 11.0, false, lr.w - 20.0);
            c.text(lr.x + 10.0, lr.y + 17.0 + k as f32 * 16.0, &line, 11.0, false, t.text_dim);
        }
    }
    fn card(&mut self, c: &mut Canvas, r: Rect, on: bool, hit: Hit) {
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        let hov = r.contains(self.mouse.0, self.mouse.1);
        c.fill_rrect(r, 12.0, if on { [t.accent[0], t.accent[1], t.accent[2], 70] } else if hov { t.wash(26) } else { t.wash(14) });
        c.stroke_rrect(r.inset(0.5), 12.0, if on || focused { 2.0 } else { 1.0 }, if on { t.accent } else if focused { t.text } else { t.wash(30) });
    }
    fn field(&mut self, c: &mut Canvas, r: Rect, i: usize, mask: bool) {
        let t = self.tokens.clone();
        let hit = Hit::Field(i);
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        // a folder has its Browse button beside it
        let w = if PATHS.contains(&i) { r.w - 96.0 } else { r.w };
        self.hits.push((Rect::new(r.x, r.y, w, r.h), hit));
        c.text(r.x + 2.0, r.y + 13.0, LABELS[i], 12.0, false, t.text_dim);
        let b = Rect::new(r.x, r.y + 18.0, w, 30.0);
        if DROPDOWNS.contains(&i) {
            let label = self.choices[i - LOCALE].iter().find(|(v, _)| *v == self.fields[i]).map(|(_, l)| l.clone()).unwrap_or_else(|| self.fields[i].clone());
            let hov = b.contains(self.mouse.0, self.mouse.1);
            glass_ui::dropdown::button(c, &t, b, &label, hov, focused);
            return;
        }
        c.fill_rrect(b, 9.0, t.wash(if self.running { 10 } else { 20 }));
        c.stroke_rrect(b.inset(0.5), 9.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else { t.wash(34) });
        let area = Rect::new(b.x + 12.0, b.y, b.w - 24.0, b.h);
        self.carets[i].draw(c, area, &self.fields[i], &Style::new(&t, 13.5, "").secret(mask), focused);
        if PATHS.contains(&i) {
            let enabled = !self.running;
            self.button(c, Rect::new(r.x + r.w - 88.0, b.y, 88.0, 30.0), "Browse…", false, Hit::Browse(i), enabled);
        }
    }
    fn check(&mut self, c: &mut Canvas, r: Rect, label: &str, on: bool, hit: Hit) {
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        let b = Rect::new(r.x + 2.0, r.y + (r.h - 20.0) / 2.0, 20.0, 20.0);
        c.fill_rrect(b, 6.0, if on { t.accent } else { t.wash(20) });
        c.stroke_rrect(b.inset(0.5), 6.0, if focused { 2.0 } else { 1.0 }, if focused { t.text } else { t.wash(40) });
        if on {
            c.polyline(&[(b.x + 4.5, b.y + 10.5), (b.x + 8.5, b.y + 14.5), (b.x + 15.5, b.y + 6.0)], 2.0, [255, 255, 255, 255]);
        }
        let label = c.ellipsize(label, 12.5, false, r.w - 36.0);
        c.text(r.x + 32.0, r.y + r.h / 2.0 + 5.0, &label, 12.5, false, t.text);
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
        let wd = c.text_width(label, 14.5, true);
        c.text(r.x + (r.w - wd) / 2.0, r.y + r.h / 2.0 + 5.0, label, 14.5, true, col);
    }
}

fn uid_is_root() -> bool {
    uid_gid().0 == 0
}

struct App {
    b: Builder,
    canvas: Canvas,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    mods: ModifiersState,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Nacre ISO Creator").with_inner_size(LogicalSize::new(860.0, 640.0)).with_decorations(false).with_name("glass-iso-builder", "glass-iso-builder");
        let win = Arc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface"));
        win.request_redraw();
        self.window = Some(win);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => {
                self.b.keep();
                self.b.cancel();
                el.exit()
            }
            WindowEvent::RedrawRequested => {
                let Some(win) = self.window.clone() else { return };
                let size = win.inner_size();
                let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
                self.b.poll();
                self.canvas.resize(size.width, size.height);
                self.b.render(&mut self.canvas);
                if let Some(s) = self.surface.as_mut() {
                    s.resize(w, h).ok();
                    if let Ok(mut buf) = s.buffer_mut() {
                        for (dst, px) in buf.iter_mut().zip(self.canvas.pm.data().chunks_exact(4)) {
                            // the top byte carries alpha: Nacre shows its glass through the see-through parts
                            *dst = (px[3] as u32) << 24 | (px[0] as u32) << 16 | (px[1] as u32) << 8 | px[2] as u32;
                        }
                        buf.present().ok();
                    }
                }
                if self.b.running {
                    win.request_redraw();
                }
                return;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.b.dd_input.wheel += match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => -y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 40.0,
                };
            }
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                self.b.shift = self.mods.shift_key();
            }
            WindowEvent::CursorMoved { position, .. } => self.b.moved(position.x as f32, position.y as f32),
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => self.b.release(),
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let (x, y) = self.b.mouse;
                self.b.click(x, y);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let text = event.text.as_ref().map(|t| t.to_string());
                self.b.key(&event.logical_key, text.as_deref(), self.mods);
            }
            _ => {}
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // while the picker is open, look for its answer now and then
        if self.b.browse.busy() && !self.b.running {
            if self.b.poll() {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(80)));
        } else {
            el.set_control_flow(ControlFlow::Wait);
        }
        if self.b.running {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    if flag("--help") || flag("-h") {
        println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    if flag("--check") {
        let b = Builder::new(false);
        for c in &b.checks {
            println!("{} {}{}", if c.ok { "[ok]  " } else { "[FAIL]" }, c.label, if c.ok { String::new() } else { format!("  -> {}", c.hint) });
        }
        std::process::exit(if all_ok(&b.checks) { 0 } else { 1 });
    }
    if let Some(dir) = args.iter().position(|a| a == "--stage").map(|i| args.get(i + 1).cloned().unwrap_or_default()) {
        let mut b = Builder::new(true);
        if !dir.is_empty() {
            b.fields[OUT] = dir;
        }
        b.refresh();
        let opts = b.opts();
        let settings = glass_ui::settings::config_dir().join("settings.json");
        let done = opts.recipe.validate().and_then(|_| std::fs::create_dir_all(&opts.out_dir).map_err(|e| e.to_string())).and_then(|_| opts.recipe.stage(&opts.staging(), &settings));
        if let Err(e) = done {
            eprintln!("glass-iso-builder: {e}");
            std::process::exit(1);
        }
        let (uid, gid) = uid_gid();
        let launch = build_launch(&opts, Auth::Rootless, "", uid, gid);
        let quoted: Vec<String> = launch.args.iter().map(|a| format!("'{}'", a.replace('\'', "'\\''"))).collect();
        println!("{} {}", launch.prog, quoted.join(" "));
        return;
    }
    let el = EventLoop::new().expect("event loop (needs a Wayland or X11 display)");
    el.set_control_flow(ControlFlow::Wait);
    let mut b = Builder::new(flag("--dry-run"));
    if flag("--dry-run") && flag("--start") {
        b.build();
    }
    let mut app = App { b, canvas: Canvas::new(860, 640), window: None, surface: None, mods: ModifiersState::empty() };
    // the display going away (the session ending) is a normal way to finish, not a crash
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("glass-iso-builder: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shot(b: &mut Builder, c: &mut Canvas, name: &str) {
        b.render(c);
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            c.save_png(&std::path::Path::new(&dir).join(format!("iso-{name}.png"))).unwrap();
        }
    }
    fn press(b: &mut Builder, c: &mut Canvas, h: Hit) {
        b.render(c);
        let r = b.hits.iter().find(|(_, x)| *x == h).unwrap_or_else(|| panic!("{h:?} not on {:?}", b.tab)).0;
        b.click((r.x + r.w / 2.0) * b.zoom, (r.y + 12.0) * b.zoom);
        b.render(c);
    }
    fn typed(b: &mut Builder, c: &mut Canvas, field: usize, text: &str) {
        press(b, c, Hit::Field(field));
        for ch in text.chars() {
            b.key(&Key::Character(ch.to_string().into()), Some(&ch.to_string()), ModifiersState::empty());
        }
        b.render(c);
    }

    #[test]
    fn choices_on_every_tab_end_up_in_the_recipe() {
        let mut b = Builder::new(true);
        b.recipe = Recipe::default();
        for (i, f) in b.fields.iter_mut().enumerate() {
            if ![OUT, SRC, NAME].contains(&i) {
                f.clear();
            }
        }
        b.fields[NAME] = "nacre".into();
        let mut c = Canvas::new(860, 640);
        press(&mut b, &mut c, Hit::Type(true));
        press(&mut b, &mut c, Hit::Flag(Flag::Offline));
        shot(&mut b, &mut c, "1-image");
        press(&mut b, &mut c, Hit::Tab(Tab::Apps));
        press(&mut b, &mut c, Hit::Included(0));
        press(&mut b, &mut c, Hit::Optional(3));
        typed(&mut b, &mut c, PACKAGES, "htop");
        shot(&mut b, &mut c, "2-apps");
        press(&mut b, &mut c, Hit::Tab(Tab::Defaults));
        press(&mut b, &mut c, Hit::Field(ZONE));
        for ch in "tokyo".chars() {
            b.key(&Key::Character(ch.to_string().into()), Some(&ch.to_string()), ModifiersState::empty());
        }
        b.render(&mut c);
        b.key(&Key::Named(NamedKey::Enter), None, ModifiersState::empty());
        b.render(&mut c);
        press(&mut b, &mut c, Hit::Flag(Flag::Encrypt));
        shot(&mut b, &mut c, "3-defaults");
        press(&mut b, &mut c, Hit::Tab(Tab::Files));
        typed(&mut b, &mut c, HOMEFILES, "/tmp");
        press(&mut b, &mut c, Hit::Flag(Flag::MySettings));
        shot(&mut b, &mut c, "4-files");
        press(&mut b, &mut c, Hit::Tab(Tab::Build));
        shot(&mut b, &mut c, "5-build");
        let r = &b.recipe;
        assert!(r.flash && r.offline && r.removed.contains("firefox") && r.apps.contains(OPTIONAL[3].0) && r.packages == "htop" && r.encrypt && r.my_settings && r.home_files == "/tmp");
        assert_eq!(r.timezone, "Asia/Tokyo");
        press(&mut b, &mut c, Hit::Build);
        assert!(b.running);
        press(&mut b, &mut c, Hit::Tab(Tab::Image));
        press(&mut b, &mut c, Hit::Type(false));
        assert!(b.recipe.flash, "nothing changes during a build");
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            b.poll();
            std::thread::sleep(Duration::from_millis(50));
        }
        press(&mut b, &mut c, Hit::Tab(Tab::Build));
        shot(&mut b, &mut c, "6-building");
        b.cancel();
    }

    #[test]
    fn folders_are_browsed_for_and_a_click_moves_the_cursor() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("nacre-iso-boxes-{}", std::process::id()));
        std::fs::create_dir_all(d.join("to copy")).unwrap();
        let picker = d.join("picker");
        std::fs::write(&picker, format!("#!/bin/sh\necho '{{\"uris\":[\"{}\"],\"filter\":0}}'\n", glass_ui::mime::uri_of(&d.join("to copy")))).unwrap();
        std::fs::set_permissions(&picker, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut b = Builder::new(true);
        b.browse.program = picker;
        let mut c = Canvas::new(860, 640);
        for (tab, i) in [(Tab::Image, OUT), (Tab::Image, SRC), (Tab::Apps, PKGDIR), (Tab::Files, HOMEFILES), (Tab::Files, SYSFILES)] {
            b.goto(tab);
            b.fields[i].clear();
            press(&mut b, &mut c, Hit::Browse(i));
            let end = Instant::now() + Duration::from_secs(5);
            while b.browse.busy() && Instant::now() < end {
                b.poll();
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(b.fields[i], d.join("to copy").display().to_string(), "{}", LABELS[i]);
        }
        // typed, then clicked in the middle
        b.goto(Tab::Apps);
        b.fields[PACKAGES].clear();
        typed(&mut b, &mut c, PACKAGES, "htop vim");
        let r = b.hits.iter().find(|(_, h)| *h == Hit::Field(PACKAGES)).unwrap().0;
        let x = r.x + 12.0 + c.text_width("htop", 13.5, false);
        b.click(x * b.zoom, (r.y + 33.0) * b.zoom);
        b.release();
        for ch in " btop".chars() {
            b.key(&Key::Character(ch.to_string().into()), Some(&ch.to_string()), ModifiersState::empty());
        }
        assert_eq!(b.fields[PACKAGES], "htop btop vim");
        b.render(&mut c);
        b.moved(0.0, 0.0);
        b.key(&Key::Named(NamedKey::Delete), None, ModifiersState::empty());
        assert_eq!(b.fields[PACKAGES], "htop btopvim");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn every_tab_fits_its_window() {
        let mut b = Builder::new(true);
        for (w, h) in [(860u32, 640u32), (700, 520), (1600, 900), (640, 900)] {
            let mut c = Canvas::new(w, h);
            for (tab, _) in TABS {
                b.tab = tab;
                b.render(&mut c);
                let (lw, lh) = c.logical_size();
                for (r, hit) in &b.hits {
                    assert!(r.x >= -0.5 && r.y >= -0.5 && r.right() <= lw + 0.5 && r.bottom() <= lh + 0.5, "{w}x{h} {tab:?} {hit:?}: {r:?} outside {lw}x{lh}");
                }
                for (k, a) in b.hits.iter().enumerate() {
                    for o in &b.hits[k + 1..] {
                        let overlap = (a.0.right().min(o.0.right()) - a.0.x.max(o.0.x)).max(0.0) * (a.0.bottom().min(o.0.bottom()) - a.0.y.max(o.0.y)).max(0.0);
                        assert!(overlap < 8.0, "{tab:?}: {:?} and {:?} overlap", a.1, o.1);
                    }
                }
            }
        }
    }
}
