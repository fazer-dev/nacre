//! glass-iso-builder: a graphical tool that builds the Glass OS live + installer ISO.
//!   glass-iso-builder                the app
//!   glass-iso-builder --check        print the preflight checklist and exit (exit code 1 if something is missing)
//!   glass-iso-builder --dry-run      the full interface with a simulated build (no root, nothing written)
//! Keys: Tab / Shift+Tab move, Space toggles, Enter activates, Esc cancels a running build.
use glass_iso_builder::*;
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
enum Hit {
    Field(usize),
    Serial,
    Pkexec,
    Build,
    Cancel,
    Vm,
    Folder,
}
const LABELS: [&str; 5] = ["ISO name", "Output folder", "Glass programs folder", "Extra packages (optional, space separated)", "Administrator password"];

enum Msg {
    Line(String),
    Exited(i32),
}

struct Builder {
    fields: [String; 5],
    serial: bool,
    pkexec: bool,
    focus: usize,
    checks: Vec<Check>,
    checked: Instant,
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
    tokens: Tokens,
    tools: PathBuf,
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
        let out = if root.join("Cargo.toml").exists() { root.join("build/iso/out") } else { PathBuf::from(&home).join("glass-os-iso") };
        let mut b = Builder {
            fields: ["glass-os".into(), out.to_string_lossy().to_string(), src.to_string_lossy().to_string(), String::new(), String::new()],
            serial: false,
            pkexec: false,
            focus: 0,
            checks: vec![],
            checked: Instant::now() - Duration::from_secs(60),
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
            mouse: (0.0, 0.0),
            tokens: Tokens::from_settings(&Settings::load()),
            tools,
        };
        b.refresh();
        b
    }
    fn opts(&self) -> Opts {
        Opts { tools_dir: self.tools.clone(), src_dir: PathBuf::from(&self.fields[2]), out_dir: PathBuf::from(&self.fields[1]), name: self.fields[0].clone(), extra_packages: self.fields[3].clone(), serial: self.serial }
    }
    fn auth(&self) -> Auth {
        if uid_is_root() {
            Auth::Root
        } else if self.pkexec && which("pkexec") {
            Auth::Pkexec
        } else {
            Auth::Password
        }
    }
    fn refresh(&mut self) {
        self.checks = preflight(&self.opts(), self.auth());
        self.checked = Instant::now();
    }
    fn can_build(&self) -> bool {
        !self.running && (self.dry || all_ok(&self.checks)) && (self.auth() != Auth::Password || !self.fields[4].is_empty() || self.dry)
    }
    fn iso(&self) -> Option<PathBuf> {
        iso_path(&self.opts())
    }

    fn build(&mut self) {
        if !self.can_build() {
            self.status = if self.auth() == Auth::Password && self.fields[4].is_empty() { "Enter the administrator password to start".into() } else { "Fix the items marked with a cross first".into() };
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
        let launch = build_launch(&self.opts(), self.auth(), &self.fields[4], uid, gid);
        self.log.push(format!("$ {}", describe(&launch)));
        let _ = std::fs::create_dir_all(&self.fields[1]);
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
                self.fields[4].clear(); // the password is gone from memory-visible state right after use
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
        if !self.running && self.checked.elapsed() > Duration::from_secs(4) {
            self.refresh();
            return true;
        }
        changed
    }
    fn open_folder(&self) {
        let _ = Command::new("xdg-open").arg(&self.fields[1]).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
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
    fn activate(&mut self, h: Hit) {
        match h {
            Hit::Serial => self.serial = !self.serial,
            Hit::Pkexec => {
                self.pkexec = !self.pkexec;
                self.refresh();
            }
            Hit::Build => self.build(),
            Hit::Cancel => self.cancel(),
            Hit::Vm => self.try_vm(),
            Hit::Folder => self.open_folder(),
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
            Key::Named(NamedKey::Escape) => {
                if self.running {
                    self.cancel();
                }
                return;
            }
            Key::Named(NamedKey::Enter) => {
                match self.order.get(self.focus).copied() {
                    Some(Hit::Field(i)) if i == 4 => self.build(),
                    Some(Hit::Field(_)) => self.focus = (self.focus + 1) % n,
                    Some(h) => self.activate(h),
                    None => {}
                }
                return;
            }
            _ => {}
        }
        match self.order.get(self.focus).copied() {
            Some(Hit::Field(i)) if !self.running || i == 4 => {
                match k {
                    Key::Named(NamedKey::Backspace) => {
                        self.fields[i].pop();
                    }
                    Key::Named(NamedKey::Space) => self.fields[i].push(' '),
                    _ => {
                        if let Some(t) = text {
                            if self.fields[i].len() < 200 {
                                self.fields[i].extend(t.chars().filter(|c| !c.is_control()));
                            }
                        }
                    }
                }
                if i < 4 {
                    self.refresh();
                }
            }
            Some(h @ (Hit::Serial | Hit::Pkexec)) if matches!(k, Key::Named(NamedKey::Space)) => self.activate(h),
            _ => {}
        }
    }
    fn click(&mut self, x: f32, y: f32) {
        if let Some(h) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h) {
            if let Some(p) = self.order.iter().position(|o| *o == h) {
                self.focus = p;
            }
            self.activate(h);
        }
    }

    // ------------------------------------------------------------------------------------------------ drawing
    fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let (w, h) = (c.width(), c.height());
        let key = glass_ui::tokens::GLASS_KEY;
        let bg = if t.opaque || t.high_contrast { t.opaque_surface } else { [key[0], key[1], key[2], 255] };
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, bg);
        self.hits.clear();
        self.order.clear();
        let cw = 660.0f32.min(w - 40.0);
        let x = (w - cw) / 2.0;
        let mut y = 22.0;
        c.text(x, y + 22.0, "Glass ISO Builder", 24.0, true, t.text);
        c.text(x, y + 44.0, "Build a bootable Glass OS live + installer image (Arch Linux, BIOS and UEFI).", 12.5, false, t.text_dim);
        y += 62.0;
        for i in 0..4 {
            self.field(c, Rect::new(x, y, cw, 50.0), i, false);
            y += 54.0;
        }
        let r1 = Rect::new(x, y, cw, 30.0);
        self.check(c, r1, "Add a serial console to the boot menu (virtual machines, servers, automated tests)", self.serial, Hit::Serial);
        y += 30.0;
        if which("pkexec") && !uid_is_root() {
            self.check(c, Rect::new(x, y, cw, 30.0), "Use the system password dialog instead of typing the password here", self.pkexec, Hit::Pkexec);
            y += 30.0;
        }
        if self.auth() == Auth::Password {
            self.field(c, Rect::new(x, y, cw, 50.0), 4, true);
            y += 54.0;
        }
        // checklist
        y += 4.0;
        let cols = 2;
        let checks = self.checks.clone();
        for (i, ck) in checks.iter().enumerate() {
            let (cx, cy) = (x + (i % cols) as f32 * (cw / cols as f32), y + (i / cols) as f32 * 20.0);
            let col = if ck.ok { [90, 200, 120, 255] } else { t.danger };
            if ck.ok {
                c.polyline(&[(cx + 1.0, cy + 8.5), (cx + 4.5, cy + 12.0), (cx + 11.0, cy + 4.0)], 1.8, col);
            } else {
                c.line(cx + 2.0, cy + 4.0, cx + 10.0, cy + 12.0, 1.8, col);
                c.line(cx + 10.0, cy + 4.0, cx + 2.0, cy + 12.0, 1.8, col);
            }
            let label = c.ellipsize(&ck.label, 12.0, false, cw / cols as f32 - 24.0);
            c.text(cx + 18.0, cy + 14.0, &label, 12.0, false, if ck.ok { t.text_dim } else { t.text });
        }
        y += ((checks.len() + 1) / cols) as f32 * 20.0 + 6.0;
        if let Some(bad) = checks.iter().find(|c| !c.ok) {
            let hint = c.ellipsize(&bad.hint, 12.0, false, cw);
            c.text(x, y + 12.0, &hint, 12.0, false, t.danger);
        }
        y += 22.0;
        // buttons
        let can = self.can_build();
        if self.running {
            self.button(c, Rect::new(x, y, 150.0, 40.0), "Cancel", false, Hit::Cancel, true);
        } else {
            self.button(c, Rect::new(x, y, 150.0, 40.0), "Build ISO", true, Hit::Build, can);
        }
        let have = self.iso().is_some();
        self.button(c, Rect::new(x + 162.0, y, 170.0, 40.0), "Try in a VM", false, Hit::Vm, have && !self.running);
        self.button(c, Rect::new(x + 344.0, y, 170.0, 40.0), "Show folder", false, Hit::Folder, true);
        y += 54.0;
        // progress
        let bar = Rect::new(x, y, cw, 10.0);
        c.fill_rrect(bar, 5.0, t.wash(40));
        if self.progress.value > 0.0 {
            c.fill_rrect(Rect::new(bar.x, bar.y, (bar.w * self.progress.value).max(10.0), 10.0), 5.0, t.accent);
        }
        let phase = if self.running { format!("{}  ·  {}%{}", self.progress.phase, (self.progress.value * 100.0) as u32, self.started.map(|s| format!("  ·  {}:{:02}", s.elapsed().as_secs() / 60, s.elapsed().as_secs() % 60)).unwrap_or_default()) } else { self.status.clone() };
        let phase = c.ellipsize(&phase, 13.0, true, cw);
        c.text(x, y + 30.0, &phase, 13.0, true, if self.running || self.status_ok { t.text } else { t.danger });
        y += 42.0;
        let lr = Rect::new(x, y, cw, (h - y - 16.0).max(60.0));
        c.fill_rrect(lr, 10.0, t.wash(14));
        let rows = ((lr.h - 14.0) / 16.0).max(1.0) as usize;
        let start = self.log.len().saturating_sub(rows);
        for (k, l) in self.log[start..].iter().enumerate() {
            let line = c.ellipsize(l, 11.0, false, lr.w - 20.0);
            c.text(lr.x + 10.0, lr.y + 18.0 + k as f32 * 16.0, &line, 11.0, false, t.text_dim);
        }
    }
    fn field(&mut self, c: &mut Canvas, r: Rect, i: usize, mask: bool) {
        let t = self.tokens.clone();
        let hit = Hit::Field(i);
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        c.text(r.x + 2.0, r.y + 13.0, LABELS[i], 12.0, false, t.text_dim);
        let b = Rect::new(r.x, r.y + 18.0, r.w, 30.0);
        c.fill_rrect(b, 9.0, t.wash(if self.running && i < 4 { 10 } else { 20 }));
        c.stroke_rrect(b.inset(0.5), 9.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else { t.wash(34) });
        let shown = if mask { "•".repeat(self.fields[i].chars().count()) } else { self.fields[i].clone() };
        let shown = c.ellipsize(&shown, 13.5, false, b.w - 28.0);
        let wd = c.text(b.x + 12.0, b.y + 20.0, &shown, 13.5, false, t.text);
        if focused {
            c.fill_rrect(Rect::new(b.x + 13.0 + wd, b.y + 6.0, 2.0, 18.0), 1.0, t.accent);
        }
    }
    fn check(&mut self, c: &mut Canvas, r: Rect, label: &str, on: bool, hit: Hit) {
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        let b = Rect::new(r.x + 2.0, r.y + 5.0, 20.0, 20.0);
        c.fill_rrect(b, 6.0, if on { t.accent } else { t.wash(20) });
        c.stroke_rrect(b.inset(0.5), 6.0, if focused { 2.0 } else { 1.0 }, if focused { t.text } else { t.wash(40) });
        if on {
            c.polyline(&[(b.x + 4.5, b.y + 10.5), (b.x + 8.5, b.y + 14.5), (b.x + 15.5, b.y + 6.0)], 2.0, [255, 255, 255, 255]);
        }
        let label = c.ellipsize(label, 12.5, false, r.w - 34.0);
        c.text(r.x + 32.0, r.y + 20.0, &label, 12.5, false, t.text);
    }
    fn button(&mut self, c: &mut Canvas, r: Rect, label: &str, primary: bool, hit: Hit, enabled: bool) {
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
        let attrs = Window::default_attributes().with_title("Glass ISO Builder").with_inner_size(LogicalSize::new(760.0, 700.0)).with_decorations(false).with_name("glass-iso-builder", "glass-iso-builder");
        let win = Arc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface"));
        win.request_redraw();
        self.window = Some(win);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => {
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
                            *dst = (px[0] as u32) << 16 | (px[1] as u32) << 8 | px[2] as u32;
                        }
                        buf.present().ok();
                    }
                }
                if self.b.running {
                    win.request_redraw();
                }
                return;
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => self.b.mouse = (position.x as f32, position.y as f32),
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
    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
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
        println!("{}", include_str!("main.rs").lines().take(5).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    if flag("--check") {
        let b = Builder::new(false);
        for c in &b.checks {
            println!("{} {}{}", if c.ok { "[ok]  " } else { "[FAIL]" }, c.label, if c.ok { String::new() } else { format!("  -> {}", c.hint) });
        }
        std::process::exit(if all_ok(&b.checks) { 0 } else { 1 });
    }
    let el = EventLoop::new().expect("event loop (needs a Wayland or X11 display)");
    el.set_control_flow(ControlFlow::Wait);
    let mut b = Builder::new(flag("--dry-run"));
    if flag("--dry-run") && flag("--start") {
        b.build();
    }
    let mut app = App { b, canvas: Canvas::new(760, 700), window: None, surface: None, mods: ModifiersState::empty() };
    // the display going away (the session ending) is a normal way to finish, not a crash
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("glass-iso-builder: {e}");
        std::process::exit(1);
    }
}
