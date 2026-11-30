//! glass-installer: Nacre's welcome, installer, flasher and first-start setup. One program, three jobs:
//!   glass-installer                 install from the live Nacre session (try it first, then install)
//!   glass-installer --flash         write Nacre onto a disk without setting it up (setup happens at its first start)
//!   glass-installer --setup         the first start of a flashed or reset computer
//!   glass-installer --plan [--disk /dev/vda] [--bios] [--encrypt] [--setup-later]   print what an install would do
//!   glass-installer --list-disks    list the disks it would offer
//!   glass-installer --offline-packages   list what an offline medium must carry
//!   glass-installer --auto FILE     unattended install from a JSON config (used by automated tests)
//!   glass-installer --dry-run       the full interface, but nothing is changed
//! The kernel option nacre.mode=flash starts the flasher. Keys: Tab moves, Enter continues, Space toggles, Esc goes back.
mod ui;

use glass_installer::*;
use glass_ui::Canvas;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ui::{Installer, Mode, Page};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::ModifiersState;
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Fullscreen, Window, WindowId};

struct App {
    inst: Installer,
    canvas: Canvas,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    mods: ModifiersState,
    fullscreen: bool,
    /// When an animated page is next drawn.
    next_frame: Instant,
}

impl App {
    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
    /// The welcome (and everything in a session of its own) fills the screen. On the live desktop the installer then
    /// becomes an ordinary window: a new one, so that it gets its own size and place.
    fn follow_page(&mut self, el: &ActiveEventLoop) {
        let want = self.inst.own_screen() || self.inst.page == Page::Hello;
        if self.window.is_some() && want != self.fullscreen {
            (self.surface, self.window) = (None, None);
        }
        if self.window.is_none() {
            self.open(el, want);
        }
    }
    fn open(&mut self, el: &ActiveEventLoop, fullscreen: bool) {
        let attrs = Window::default_attributes().with_title("Install Nacre").with_inner_size(LogicalSize::new(940.0, 660.0)).with_decorations(false).with_name("glass-installer", "glass-installer").with_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
        let win = Arc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface"));
        win.request_redraw();
        self.window = Some(win);
        self.fullscreen = fullscreen;
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        self.follow_page(el);
        self.inst.note("installer window opened");
    }
    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        // what still arrives for a window that was replaced is not for us
        if self.window.as_ref().is_some_and(|w| w.id() != id) {
            return;
        }
        match ev {
            // a first start cannot be closed away
            WindowEvent::CloseRequested if self.inst.mode == Mode::Live => el.exit(),
            WindowEvent::RedrawRequested => {
                let Some(win) = self.window.clone() else { return };
                let size = win.inner_size();
                let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
                self.inst.poll();
                self.canvas.resize(size.width, size.height);
                self.inst.render(&mut self.canvas);
                if let Some(s) = self.surface.as_mut() {
                    s.resize(w, h).ok();
                    if let Ok(mut buf) = s.buffer_mut() {
                        for (dst, px) in buf.iter_mut().zip(self.canvas.pm.data().chunks_exact(4)) {
                            // the top byte carries alpha: Nacre shows its glass through the see-through parts
                            *dst = (px[3] as u32) << 24 | (px[0] as u32) << 16 | (px[1] as u32) << 8 | px[2] as u32;
                        }
                        // one picture per screen refresh: the next one is asked for when this one has been shown
                        win.pre_present_notify();
                        buf.present().ok();
                    }
                }
                return;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.inst.wheel(match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 40.0,
                });
            }
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                self.inst.shift = self.mods.shift_key();
            }
            // a mouse can report a thousand times a second: only what changes the picture draws it again
            WindowEvent::CursorMoved { position, .. } => {
                if !self.inst.moved(position.x as f32, position.y as f32) {
                    return;
                }
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => self.inst.release(),
            // the mouse's back button is the Back button (it does nothing while installing)
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Back, .. } => self.inst.back(),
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
        self.follow_page(el);
        self.redraw();
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // the welcome is animated; installing shows progress
        let next = if self.inst.page == Page::Hello { Some(33) } else if self.inst.working() { Some(150) } else { None };
        match next {
            Some(ms) => {
                // (this runs after every batch of events: drawing here each time would never rest)
                let now = Instant::now();
                if now >= self.next_frame {
                    self.redraw();
                    self.next_frame = now + Duration::from_millis(ms);
                }
                el.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
            }
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

/// Start again as the administrator, keeping what is needed to reach the screen, if that works without asking.
fn elevate(args: &[String]) {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let quiet = |c: &mut Command| c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    let Ok(exe) = std::env::current_exe() else { return };
    if !quiet(Command::new("sudo").args(["-n", "true"])) {
        return;
    }
    let keep = "--preserve-env=WAYLAND_DISPLAY,XDG_RUNTIME_DIR,DISPLAY,HOME,NACRE_PRESET,LANG,GLASS_RENDERER";
    let e = Command::new("sudo").args(["-n", keep, "--"]).arg(exe).args(args).exec();
    eprintln!("glass-installer: could not become the administrator: {e}");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    if flag("--help") || flag("-h") {
        println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    if flag("--list-disks") {
        for d in list_disks() {
            println!("{}\t{}\t{}{}", d.path, d.size_text(), d.model, if d.mounts.is_empty() { "" } else { "\t(in use)" });
        }
        return;
    }
    if flag("--offline-packages") {
        let preset = Preset::load(std::path::Path::new(&std::env::var("NACRE_PRESET").unwrap_or_else(|_| PRESET_FILE.into())));
        let mut base = target_packages();
        base.extend(preset.extra_packages.into_iter().filter(|p| valid_package(p)));
        println!("{}", offline_packages(&base).join("\n"));
        return;
    }
    if flag("--plan") {
        let graphics = match value("--graphics").as_deref() {
            Some("nvidia") => glass_installer::Graphics::Nvidia,
            Some("nouveau") => glass_installer::Graphics::Nouveau,
            Some("amd") => glass_installer::Graphics::Amd,
            Some("intel") => glass_installer::Graphics::Intel,
            Some("hybrid") => glass_installer::Graphics::Hybrid,
            Some("basic") => glass_installer::Graphics::Basic,
            _ => glass_installer::Graphics::Auto.resolve(&glass_installer::Graphics::cards(std::path::Path::new("/sys"))),
        };
        let cfg = Config { disk: value("--disk").unwrap_or_else(|| "/dev/vda".into()), username: "user".into(), password: "********".into(), autologin: true, firmware: if flag("--bios") { Firmware::Bios } else { Firmware::Uefi }, serial_console: flag("--serial"), login_screen: !flag("--no-login-screen"), graphics, gaming: flag("--gaming"), encrypt: flag("--encrypt"), passphrase: "********".into(), setup_later: flag("--setup-later"), hardware: glass_installer::hardware::Hardware::detect(std::path::Path::new("/sys")), ..Default::default() };
        print!("{}", describe(&plan(&cfg, &target_packages(), "/mnt")));
        return;
    }
    if let Some(path) = value("--auto") {
        let mut cfg: Config = serde_json::from_str(&std::fs::read_to_string(&path).expect("read config")).expect("parse config");
        // a passphrase is never kept in a printed configuration; tests give it apart
        if let Ok(p) = std::env::var("NACRE_PASSPHRASE") {
            cfg.passphrase = p;
        }
        if let Err(e) = cfg.validate() {
            eprintln!("invalid config: {e}");
            std::process::exit(2);
        }
        let steps = plan(&cfg, &target_packages(), "/mnt");
        let res = execute(&steps, "/mnt", |e| match e {
            Event::Step { index, total, title } => println!("GLASS-INSTALL: step {index}/{total} {title}"),
            Event::Line(l) => println!("{l}"),
            Event::Failed(m) => println!("GLASS-INSTALL: FAILED {m}"),
            Event::Finished => println!("GLASS-INSTALL: DONE"),
        });
        std::process::exit(if res.is_ok() { 0 } else { 1 });
    }
    let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let mode = if flag("--setup") { Mode::Setup } else if flag("--flash") || cmdline.contains("nacre.mode=flash") { Mode::Flash } else { Mode::Live };
    // changing disks needs the administrator: the live medium lets its user become that without a password
    if !flag("--dry-run") && !is_root() {
        elevate(&args);
    }
    let preset = Preset::load(std::path::Path::new(&std::env::var("NACRE_PRESET").unwrap_or_else(|_| PRESET_FILE.into())));
    glass_ui::sound::enable_output();
    let el = EventLoop::new().expect("event loop (needs a Wayland or X11 display)");
    el.set_control_flow(ControlFlow::Wait);
    let mut app = App { inst: Installer::new(mode, preset, flag("--dry-run")), canvas: Canvas::new(940, 660), window: None, surface: None, mods: ModifiersState::empty(), fullscreen: false, next_frame: Instant::now() };
    // the display session says so when it could not use the graphics card
    if std::env::var("GLASS_RENDERER").is_ok_and(|r| r == "cpu") {
        app.inst.without_graphics();
        app.inst.note("no graphics driver in use: the desktop is drawn by the processor");
    }
    // the display going away (the session ending) is a normal way to finish, not a crash
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("glass-installer: {e}");
        std::process::exit(1);
    }
}
