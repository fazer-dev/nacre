//! glass-session: the Nacre desktop as a Wayland compositor.
//!
//!   glass-session                         nested: a window on the host desktop; Wayland clients connect to the
//!                                         printed WAYLAND_DISPLAY socket and appear as glass windows
//!   glass-session --headless              no window (CI / testing); runs until --seconds elapse
//! Options: --gpu (require the GPU renderer, even software Vulkan)   --cpu (force the CPU renderer)   --reset-settings (back up and reset the settings file)   --socket NAME   --seconds N   --screenshot OUT.png (written on exit)   --spawn PROGRAM [ARGS...]
//!          (--spawn must be last; the program is started with WAYLAND_DISPLAY pointing at this compositor)
//! Keys (nested): F1 launcher, F2 dock, F4 quick settings (Wi-Fi, sound, Bluetooth, power), F3/Alt+Tab switch window, Ctrl+W close, Alt+arrows move, Alt+Shift+arrows resize,
//!                F12 screenshot; everything else goes to the focused window.
use glass_compositor::Compositor;
use glass_ui::Settings;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::platform::scancode::PhysicalKeyExtScancode;
use winit::window::{Window, WindowId};

#[derive(Clone, Copy, PartialEq)]
enum GfxChoice {
    /// Use a real GPU when one can be opened, otherwise the CPU renderer.
    Auto,
    /// Require the GPU renderer (software Vulkan allowed; for testing).
    Gpu,
    Cpu,
}

struct Opts {
    gfx: GfxChoice,
    headless: bool,
    socket: Option<String>,
    seconds: Option<f64>,
    screenshot: Option<PathBuf>,
    /// Scripted input for a headless session (see `glass_compositor::script`), and where its pictures go.
    script: Option<PathBuf>,
    shots: Option<PathBuf>,
    spawn: Vec<String>,
    /// Run on bare DRM/KMS (a real seat), no host compositor.
    drm: bool,
    /// List displays and exit.
    probe: bool,
    mode: Option<(u32, u32, Option<u32>)>,
    /// Kiosk session for a login screen: no shell UI or shortcuts, and the session ends when the spawned program exits.
    kiosk: bool,
}

fn parse() -> Opts {
    let mut o = Opts { gfx: GfxChoice::Auto, headless: false, socket: None, seconds: None, screenshot: None, script: None, shots: None, spawn: vec![], drm: false, probe: false, mode: None, kiosk: false };
    let mut a = std::env::args().skip(1);
    while let Some(x) = a.next() {
        match x.as_str() {
            "--headless" => o.headless = true,
            "--gpu" => o.gfx = GfxChoice::Gpu,
            "--cpu" => o.gfx = GfxChoice::Cpu,
            "--reset-settings" | "--no-xwayland" => {}
            "--drm" => o.drm = true,
            "--kiosk" => o.kiosk = true,
            "--probe" => o.probe = true,
            "--mode" => {
                // WxH or WxH@R
                o.mode = a.next().and_then(|m| {
                    let (wh, r) = m.split_once('@').map(|(a, b)| (a.to_string(), b.parse().ok())).unwrap_or((m.clone(), None));
                    let (w, h) = wh.split_once('x')?;
                    Some((w.parse().ok()?, h.parse().ok()?, r))
                });
            }
            "--socket" => o.socket = a.next(),
            "--seconds" => o.seconds = a.next().and_then(|s| s.parse().ok()),
            "--screenshot" => o.screenshot = a.next().map(PathBuf::from),
            "--script" => o.script = a.next().map(PathBuf::from),
            "--shots" => o.shots = a.next().map(PathBuf::from),
            "--spawn" => {
                o.spawn = a.by_ref().collect();
            }
            "-h" | "--help" => {
                println!("see the header of crates/glass-compositor/src/main.rs");
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown option {other}");
                std::process::exit(2);
            }
        }
    }
    o
}

fn spawn_client(comp: &Compositor, argv: &[String]) -> Option<Child> {
    let (prog, args) = argv.split_first()?;
    let mut cmd = Command::new(prog);
    glass_shell::links::apply_env(&mut cmd);
    cmd.args(args).env("WAYLAND_DISPLAY", &comp.socket_name).env_remove("DISPLAY").envs(comp.x_display().map(|n| ("DISPLAY", format!(":{n}")))).spawn().map_err(|e| eprintln!("spawn {prog}: {e}")).ok()
}

/// Services still being started (the login apps wait for them, so that they find the tray and the notification service).
static PENDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Start a service that talks to another program on a thread of its own, and attach it to the desktop when it is ready:
/// the first picture does not wait for the other program. 
fn later<T: Send + 'static>(comp: &mut Compositor, what: &'static str, work: impl FnOnce() -> Result<T, String> + Send + 'static, attach: impl FnOnce(&mut glass_shell::desktop::Desktop, T) + 'static) {
    use std::sync::atomic::Ordering::SeqCst;
    let (tx, rx) = std::sync::mpsc::channel();
    PENDING.fetch_add(1, SeqCst);
    std::thread::spawn(move || {
        let t = Instant::now();
        let r = work();
        println!("startup: {what} took {} ms", t.elapsed().as_millis());
        let _ = tx.send(r);
    });
    let mut attach = Some(attach);
    comp.start_later(Box::new(move |d| match rx.try_recv() {
        Ok(Ok(v)) => {
            if let Some(a) = attach.take() {
                a(d, v);
            }
            PENDING.fetch_sub(1, SeqCst);
            true
        }
        Ok(Err(e)) => {
            eprintln!("{what}: {e}");
            PENDING.fetch_sub(1, SeqCst);
            true
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => false,
        Err(_) => {
            PENDING.fetch_sub(1, SeqCst);
            true
        }
    }));
}

/// X11 applications run through Xwayland (when installed).
fn start_xwayland(comp: &mut Compositor) {
    if std::env::var("GLASS_XWAYLAND").map(|v| v != "0").unwrap_or(true) && !std::env::args().any(|a| a == "--no-xwayland") {
        match comp.enable_xwayland() {
            Ok(n) => println!("Xwayland: X11 apps use DISPLAY=:{n}"),
            Err(e) => eprintln!("Xwayland unavailable ({e}); X11 apps will not run"),
        }
    }
}

/// The first time someone uses an installed computer, Welcome opens (not on the live medium or in a one-program
/// session).
fn first_run_welcome(socket: &str, kiosk: bool) {
    let welcome = std::env::current_exe().ok().map(|p| p.with_file_name("glass-welcome")).filter(|p| p.is_file());
    let done = glass_ui::settings::config_dir().join("welcome-done");
    let live = std::path::Path::new("/run/archiso").exists();
    let Some(welcome) = welcome.filter(|_| !done.exists() && !live && !kiosk) else { return };
    let mut c = Command::new(welcome);
    glass_shell::links::apply_env(&mut c);
    c.env("WAYLAND_DISPLAY", socket).stdin(std::process::Stdio::null());
    match c.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => eprintln!("session: Welcome did not start: {e}"),
    }
}

/// What a real Nacre session provides to other programs, once its displays exist:
/// - the activation environment, so services started on demand (portals, file choosers) appear on this desktop;
/// - Files as the file manager: "Show in folder" in browsers and chat apps (`org.freedesktop.FileManager1`), and the
///   application that opens folders. Both apply to Nacre only; other desktops keep their own file manager.
fn session_services(comp: &Compositor) {
    // this session answers file questions through the portal, so programs are told to ask that way
    glass_shell::links::use_portal_dialogs();
    let mut vars = vec![("WAYLAND_DISPLAY".to_string(), comp.socket_name.clone()), ("XDG_CURRENT_DESKTOP".into(), "Glass".into()), ("XDG_SESSION_TYPE".into(), "wayland".into())];
    vars.extend(glass_shell::links::PORTAL_DIALOGS.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    if let Some(n) = comp.x_display() {
        vars.push(("DISPLAY".into(), format!(":{n}")));
    }
    // (on a thread: it asks the user's systemd, which may be busy starting the session's other services)
    let args: Vec<String> = vars.iter().map(|(k, v)| format!("{k}={v}")).collect();
    PENDING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    std::thread::spawn(move || {
        let update = glass_compositor::startup::timed("activation environment", || Command::new("dbus-update-activation-environment").arg("--systemd").args(args).stdin(std::process::Stdio::null()).status());
        if let Err(e) = update {
            eprintln!("session: cannot update the activation environment: {e}");
        }
        PENDING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    });
    let apps = glass_ui::apps::app_dirs();
    if apps.iter().any(|d| d.join("glass-files.desktop").is_file()) && glass_ui::mime::Associations::load().chosen("inode/directory").is_none() {
        if let Err(e) = glass_ui::mime::set_default(&["inode/directory"], "glass-files.desktop") {
            eprintln!("session: cannot make Files the folder application: {e}");
        }
    }
    // the keyring answers programs that ask for passwords (libsecret); it is started first so that they find it
    if std::env::var_os("GLASS_NO_KEYRING").is_none() {
        let keyring = std::env::current_exe().ok().map(|p| p.with_file_name("glass-keyring")).filter(|p| p.is_file());
        if let Some(keyring) = keyring {
            let mut c = Command::new(keyring);
            glass_shell::links::apply_env(&mut c);
            match c.arg("--daemon").envs(vars.clone()).stdin(std::process::Stdio::null()).spawn() {
                Ok(mut child) => {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                }
                Err(e) => eprintln!("session: the keyring was not started: {e}"),
            }
        }
    }
    let beside = std::env::current_exe().ok().map(|p| p.with_file_name("glass-files")).filter(|p| p.is_file());
    let files = beside.unwrap_or_else(|| "glass-files".into());
    for (service, what) in [("--dbus-service", "file manager"), ("--portal", "file chooser")] {
        let mut c = Command::new(&files);
        glass_shell::links::apply_env(&mut c);
        match c.arg(service).envs(vars.clone()).env("GLASS_FILES_DBUS_PERSIST", "1").stdin(std::process::Stdio::null()).spawn() {
            // reaped when it ends; it ends with this process
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(e) => eprintln!("session: {what} service not started: {e}"),
        }
    }
}

/// The display session's second stage: X11 support, then the services that need both displays.
fn start_session(comp: &mut Compositor) {
    start_xwayland(comp);
    if !comp.desktop.kiosk {
        session_services(comp);
        // the login apps start only in a real session: a nested window or a test must not start second copies of the
        // host desktop's background programs
        let autostart = std::env::var_os("GLASS_NO_AUTOSTART").is_none();
        let socket = comp.socket_name.clone();
        // (they wait, for a few seconds at most, for the services above to be ready)
        let since = Instant::now();
        comp.start_later(Box::new(move |d| {
            if PENDING.load(std::sync::atomic::Ordering::SeqCst) > 0 && since.elapsed() < Duration::from_secs(4) {
                return false;
            }
            glass_compositor::startup::mark("services ready, starting the login apps");
            if autostart {
                d.run_autostart();
                // the first time on a new computer
                first_run_welcome(&socket, false);
            }
            true
        }));
    }
}

fn main() {
    let o = parse();
    if std::env::args().any(|a| a == "--reset-settings") {
        match Settings::reset_with_backup() {
            Ok(Some(p)) => println!("settings reset; previous file kept as {}", p.display()),
            Ok(None) => println!("no settings file to reset"),
            Err(e) => eprintln!("could not reset settings: {e}"),
        }
    }
    glass_compositor::startup::mark("program started");
    let loaded = Settings::load_checked();
    let settings = loaded.settings;
    if o.probe {
        for l in glass_compositor::kms::probe() {
            println!("{l}");
        }
        return;
    }
    let mut comp = Compositor::new(1280, 800, settings, o.socket.as_deref()).unwrap_or_else(|e| {
        eprintln!("glass-session: {e}");
        std::process::exit(1);
    });
    println!("WAYLAND_DISPLAY={}", comp.socket_name);
    if let Some(n) = loaded.notice {
        eprintln!("{n}");
        comp.desktop.notify("Settings reset", "Your old settings file was kept as a backup.");
    }
    // headless sessions compose on the GPU (a render node) so GPU clients work; enabled before any client connects
    if o.headless && o.gfx != GfxChoice::Cpu {
        let software_ok = o.gfx == GfxChoice::Gpu || std::env::var("GLASS_GPU").is_ok_and(|v| v == "force");
        match glass_compositor::gl::GpuState::open_any(software_ok) {
            Ok(g) => {
                println!("renderer: GPU {}", g.description);
                comp.desktop.renderer_info = format!("GPU ({})", g.description);
                comp.enable_gpu(g);
            }
            Err(e) if o.gfx == GfxChoice::Gpu => {
                eprintln!("glass-session: no GPU renderer: {e}");
                std::process::exit(1);
            }
            Err(e) => println!("renderer: CPU ({e})"),
        }
    }
    // the display session starts Xwayland once its GPU is ready (Xwayland connects at once and needs the GPU formats)
    if !o.drm {
        start_xwayland(&mut comp);
    }
    if o.drm {
        comp.desktop.kiosk = o.kiosk;
        if !o.kiosk && std::env::var("GLASS_NO_POLKIT").is_err() {
            // administrator prompts (pkexec, installers, disk mounting): this session is its own polkit agent
            match std::env::var("XDG_SESSION_ID") {
                Ok(sid) => later(&mut comp, "polkit", move || glass_shell::polkit::start(None, &sid).map(|a| (sid, a)), |d, (sid, a)| {
                    println!("polkit: authentication agent registered for session {sid}");
                    d.polkit = Some(a);
                }),
                Err(_) => eprintln!("polkit: no XDG_SESSION_ID (not started by a login manager), so no authentication agent"),
            }
        }
        if !o.kiosk && std::env::var("GLASS_NO_SCREENCAST").is_err() {
            // screen sharing for browsers, calls and recorders: this session is its own xdg-desktop-portal ScreenCast backend
            match glass_compositor::startup::timed("screen sharing service", || glass_shell::screencast::start(None)) {
                Ok(p) => {
                    println!("screen sharing: ScreenCast portal backend ready");
                    comp.desktop.screencast = Some(p);
                }
                Err(e) => eprintln!("screen sharing: {e}"),
            }
        }
        if !o.kiosk && std::env::var("GLASS_NO_TRAY").is_err() {
            // other apps' tray icons: owned early, because programs look for the tray as they start
            match glass_compositor::startup::timed("tray service", || glass_shell::tray::start(None)) {
                Ok(t) => {
                    println!("tray: serving org.kde.StatusNotifierWatcher");
                    comp.desktop.attach_tray(t);
                }
                Err(e) => eprintln!("tray: {e}"),
            }
        }
        if !o.kiosk && std::env::var("GLASS_NO_BLUETOOTH").is_err() {
            // devices, pairing questions and received files: this session is BlueZ's pairing agent
            let downloads = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Downloads");
            let options = glass_shell::bluez::Options { system: None, agent: true, receive: Some((None, downloads)) };
            later(&mut comp, "bluetooth", move || glass_shell::bluez::start(options), |d, b| {
                println!("bluetooth: following BlueZ");
                d.attach_bluetooth(b);
            });
        }
        if !o.kiosk && std::env::var("GLASS_NO_NOTIFYD").is_err() {
            // other apps' notifications (notify-send, browsers, chat apps): this session owns the notification service
            match glass_compositor::startup::timed("notification service", || glass_shell::notifyd::start(None)) {
                Ok(d) => {
                    println!("notifications: serving org.freedesktop.Notifications");
                    comp.desktop.notifyd = Some(d);
                }
                Err(e) => eprintln!("notifications: {e}"),
            }
        }
        // this session runs the screen: it may dim it, turn it off and put the computer to sleep
        comp.desktop.power.managed = !o.kiosk;
        // external drives: asked about, mounted and watched by this session (never during installation or setup)
        if !o.kiosk && comp.desktop.media_enabled && std::env::var_os("GLASS_FOLLOW_SETTINGS").is_none() {
            comp.desktop.start_drives(std::sync::Arc::new(glass_shell::desktop::drives_ui::Udisks));
        }
        let opts = glass_compositor::kms::KmsOpts { seconds: o.seconds, screenshot: o.screenshot.clone(), spawn: o.spawn.clone(), mode: o.mode, exit_with_child: o.kiosk };
        // the GPU display session; the CPU one (software rendering into dumb buffers) when the GPU cannot be used
        let prepared = if o.gfx == GfxChoice::Cpu {
            None
        } else {
            let software_ok = o.gfx == GfxChoice::Gpu || std::env::var("GLASS_GPU").is_ok_and(|v| v == "force");
            glass_compositor::kms_gl::prepare(software_ok).map_err(|e| println!("renderer: the GPU session is not available ({e}); using the CPU")).ok()
        };
        glass_compositor::startup::mark("graphics ready");
        let result = match prepared {
            Some(p) => glass_compositor::kms_gl::run(p, opts, comp, start_session),
            None => {
                println!("renderer: CPU");
                comp.desktop.renderer_info = "CPU (software rasterizer), KMS scanout".into();
                comp.desktop.notify("Graphics are drawn by the processor", "No working graphics driver was found, so everything will be slow. Open Welcome to install the driver for your graphics card.");
                start_session(&mut comp);
                glass_compositor::kms::run(opts, comp, None)
            }
        };
        if !o.kiosk {
            // nothing started later should be pointed at displays that are gone
            let _ = Command::new("systemctl").args(["--user", "unset-environment", "WAYLAND_DISPLAY", "DISPLAY", "XDG_CURRENT_DESKTOP"]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
        }
        if let Err(e) = result {
            eprintln!("glass-session: {e}");
            std::process::exit(1);
        }
        return;
    }
    if o.headless {
        comp.desktop.kiosk = o.kiosk;
        // the tray in a test session (only ever on a private session bus)
        if std::env::var_os("GLASS_SESSION_SERVICES").is_some() {
            match glass_shell::tray::start(None) {
                Ok(t) => comp.desktop.attach_tray(t),
                Err(e) => eprintln!("tray: {e}"),
            }
        }
        // testing the session services without a real display (only ever on a private session bus)
        if std::env::var_os("GLASS_SESSION_SERVICES").is_some() {
            session_services(&comp);
            first_run_welcome(&comp.socket_name, comp.desktop.kiosk);
            std::thread::sleep(Duration::from_millis(400));
        }
        // a screen of another size for a test session: GLASS_HEADLESS_SIZE=3840x2160
        if let Some((w, h)) = std::env::var("GLASS_HEADLESS_SIZE").ok().and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))) {
            comp.resize(w, h);
        }
        let mut child = spawn_client(&comp, &o.spawn);
        let gpu = comp.gpu_description().is_some();
        if o.gfx == GfxChoice::Cpu {
            println!("renderer: CPU");
        }
        let (mut frames, started) = (0u64, Instant::now());
        let end = Instant::now() + Duration::from_secs_f64(o.seconds.unwrap_or(10.0));
        let mut script = o.script.as_ref().map(|p| {
            let text = std::fs::read_to_string(p).unwrap_or_else(|e| {
                eprintln!("glass-session: {}: {e}", p.display());
                std::process::exit(2);
            });
            let steps = glass_compositor::script::parse(&text).unwrap_or_else(|e| {
                eprintln!("glass-session: {}: {e}", p.display());
                std::process::exit(2);
            });
            glass_compositor::script::Script::new(steps, o.shots.clone().unwrap_or_else(|| PathBuf::from("shots")))
        });
        let mut leave = false;
        while Instant::now() < end && !leave {
            if let Some(s) = script.as_mut() {
                leave = s.step(&mut comp, &mut |comp, p| {
                    if gpu {
                        comp.invalidate();
                        comp.render_gpu(16.0);
                        let size = (comp.canvas.width() as u32, comp.canvas.height() as u32);
                        println!("shot {} -> {:?}", p.display(), comp.read_gpu_frame().and_then(|d| save_rgba(p, d, size)));
                    } else {
                        comp.render_frame(16.0);
                        println!("shot {} -> {:?}", p.display(), comp.save_screen_png(p));
                    }
                });
            }
            if o.kiosk && child.as_mut().is_some_and(|c| c.try_wait().ok().flatten().is_some()) {
                break; // the greeter has finished: the session ends
            }
            comp.pump();
            if gpu {
                if comp.render_gpu(1000.0 / 60.0).is_some() {
                    frames += 1;
                    comp.presented(frames);
                    comp.pointer_shown();
                }
                comp.roll_times();
            } else {
                comp.render_frame(1000.0 / 60.0);
            }
            std::thread::sleep(Duration::from_millis(if gpu { 4 } else { 8 }));
        }
        if let Some(p) = &o.screenshot {
            if gpu {
                let size = (comp.canvas.width() as u32, comp.canvas.height() as u32);
                println!("screenshot {} -> {:?}", p.display(), comp.read_gpu_frame().and_then(|d| save_rgba(p, d, size)));
            } else {
                println!("screenshot {} -> {:?}", p.display(), comp.save_screen_png(p));
            }
        }
        if gpu {
            println!("gpu: {frames} frames composed in {:.1} s", started.elapsed().as_secs_f32());
        }
        if std::env::var("GLASS_LOG").is_ok() {
            for l in &comp.state.log {
                println!("log: {l}");
            }
            for w in &comp.desktop.windows {
                println!("window {:?} rect {:?} fullscreen={}", w.app, w.rect, w.fs_restore.is_some());
                if let glass_shell::desktop::AppKind::External(id) = w.app {
                    println!("  buffer: {:?}", comp.desktop.externals.get(&id).and_then(|e| e.pm.as_ref()).map(|p| (p.width(), p.height(), p.pixmap().map(|p| p.data().iter().step_by(4099).map(|v| *v as u32).sum::<u32>()))));
                }
            }
        }
        if let Some(c) = child.as_mut() {
            let _ = c.kill();
        }
        return;
    }
    let el = EventLoop::new().expect("event loop (needs a Wayland/X11 display; use --headless otherwise)");
    el.set_control_flow(ControlFlow::Poll);
    comp.be_heard();
    // inside another desktop that one looks after drives; GLASS_DRIVES=1 lets this window do it as well
    if std::env::var("GLASS_DRIVES").is_ok_and(|v| v == "1") {
        comp.desktop.start_drives(std::sync::Arc::new(glass_shell::desktop::drives_ui::Udisks));
    }
    let child = spawn_client(&comp, &o.spawn);
    let saved = comp.desktop.settings.monitors.iter().find(|m| m.name == glass_ui::display::WINDOW).and_then(|m| m.mode);
    let mut app = App { comp, window: None, gfx: None, last: Instant::now(), held: Default::default(), started: Instant::now(), opts: o, shot_n: 0, child, locked: false, cursor_applied: glass_compositor::CursorView::Default(None), saved, rate: saved.map(|m| m.2), shown: None };
    // the display going away (the session ending) is a normal way to finish, not a crash
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("glass-session: {e}");
        std::process::exit(1);
    }
}

fn save_rgba(p: &std::path::Path, data: Vec<u8>, (w, h): (u32, u32)) -> Result<(), String> {
    let mut pm = tiny_skia::Pixmap::new(w, h).ok_or("size")?;
    pm.data_mut().copy_from_slice(&data);
    pm.save_png(p).map_err(|e| e.to_string())
}

enum Gfx {
    Cpu { _ctx: softbuffer::Context<Arc<Window>>, surface: softbuffer::Surface<Arc<Window>, Arc<Window>> },
    Gpu { surface: wgpu::Surface<'static>, renderer: glass_gpu::Renderer, config: wgpu::SurfaceConfiguration },
}

fn init_gpu(el: &ActiveEventLoop, win: &Arc<Window>, software_ok: bool) -> Result<(Gfx, String), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(Box::new(el.owned_display_handle())));
    let surface = instance.create_surface(win.clone()).map_err(|e| format!("cannot create a GPU surface: {e}"))?;
    let (attempts, chosen) = glass_gpu::open_gpu(&instance, Some(&surface), software_ok);
    let Some((gpu, adapter)) = chosen else {
        let why: Vec<String> = attempts.iter().map(|a| format!("{} [{}/{}]: {}", a.name, a.device_type, a.backend, a.result.as_ref().err().cloned().unwrap_or_default())).collect();
        return Err(format!("no usable GPU adapter ({})", why.join("; ")));
    };
    let size = win.inner_size();
    let mut config = surface.get_default_config(&adapter, size.width.max(1), size.height.max(1)).ok_or("the window surface is not compatible with this GPU")?;
    // our maths is done in sRGB-encoded space (like the CPU renderer), so present to a non-sRGB format
    let caps = surface.get_capabilities(&adapter);
    if let Some(f) = caps.formats.iter().copied().find(|f| !f.is_srgb()) {
        config.format = f;
    }
    config.present_mode = wgpu::PresentMode::AutoNoVsync;
    surface.configure(&gpu.device, &config);
    println!("renderer: GPU {}", gpu.describe());
    let name = format!("{} ({:?})", gpu.info.name, gpu.info.backend);
    let renderer = glass_gpu::Renderer::new(gpu, (config.width, config.height));
    Ok((Gfx::Gpu { surface, renderer, config }, name))
}

struct App {
    comp: Compositor,
    window: Option<Arc<Window>>,
    gfx: Option<Gfx>,
    last: Instant,
    /// Keys held in the window (released if the host takes the keyboard away).
    held: std::collections::HashSet<u32>,
    started: Instant,
    opts: Opts,
    shot_n: u32,
    child: Option<Child>,
    locked: bool,
    cursor_applied: glass_compositor::CursorView,
    /// The size and rate chosen in Settings before, applied when the window opens.
    saved: Option<(u32, u32, u32)>,
    /// Frames a second chosen in Settings (else the monitor's own rate).
    rate: Option<u32>,
    /// What the shell was last told: (window, monitor, rate, host scale in hundredths).
    shown: Option<((u32, u32), (u32, u32), u32, u32)>,
}

/// The host monitor the window is on: its pixels and whole frames a second.
fn host_monitor(win: &Window) -> Option<((u32, u32), u32)> {
    let m = win.current_monitor().or_else(|| win.primary_monitor()).or_else(|| win.available_monitors().next())?;
    let size = (m.size().width, m.size().height);
    (size.0 > 0 && size.1 > 0).then(|| (size, m.refresh_rate_millihertz().map_or(60, |r| (r + 500) / 1000)))
}

impl App {
    /// Make the window the size asked for in Settings (the monitor's own size fills the screen).
    fn set_window_size(&self, win: &Window, w: u32, h: u32) {
        if host_monitor(win).is_some_and(|m| m.0 == (w, h)) {
            win.set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        } else {
            win.set_fullscreen(None);
            win.set_maximized(false);
            let _ = win.request_inner_size(winit::dpi::PhysicalSize::new(w, h));
        }
    }
    /// The time one frame may take at the chosen rate.
    fn frame_time(&self) -> Duration {
        let most = self.shown.map_or(60, |s| s.2);
        Duration::from_secs_f64(1.0 / f64::from(self.rate.unwrap_or(most).clamp(24, most.max(24))))
    }
    /// Host cursor follows what the focused client asked for; a pointer lock grabs and hides it.
    fn sync_cursor(&mut self, win: &Window, el: &ActiveEventLoop) {
        use winit::window::{CursorGrabMode, CursorIcon};
        let locked = self.comp.pointer_locked();
        if locked != self.locked {
            self.locked = locked;
            let _ = win.set_cursor_grab(if locked { CursorGrabMode::Locked } else { CursorGrabMode::None }).or_else(|_| win.set_cursor_grab(if locked { CursorGrabMode::Confined } else { CursorGrabMode::None }));
        }
        let view = if locked { glass_compositor::CursorView::Hidden } else { self.comp.cursor_view() };
        if view == self.cursor_applied {
            return;
        }
        match &view {
            glass_compositor::CursorView::Hidden => win.set_cursor_visible(false),
            glass_compositor::CursorView::Default(name) => {
                win.set_cursor_visible(true);
                let icon = match name.as_deref() {
                    Some("text") => CursorIcon::Text,
                    Some("pointer") => CursorIcon::Pointer,
                    Some("grab") => CursorIcon::Grab,
                    Some("grabbing") => CursorIcon::Grabbing,
                    Some("crosshair") => CursorIcon::Crosshair,
                    Some("wait") => CursorIcon::Wait,
                    Some("progress") => CursorIcon::Progress,
                    Some("move") => CursorIcon::Move,
                    Some("not-allowed") => CursorIcon::NotAllowed,
                    Some("ew-resize") | Some("e-resize") | Some("w-resize") => CursorIcon::EwResize,
                    Some("ns-resize") | Some("n-resize") | Some("s-resize") => CursorIcon::NsResize,
                    Some("nwse-resize") | Some("nw-resize") | Some("se-resize") => CursorIcon::NwseResize,
                    Some("nesw-resize") | Some("ne-resize") | Some("sw-resize") => CursorIcon::NeswResize,
                    _ => CursorIcon::Default,
                };
                win.set_cursor(icon);
            }
            glass_compositor::CursorView::Image { w, h, rgba, hot, scale } => {
                win.set_cursor_visible(true);
                if *w <= 256 && *h <= 256 {
                    // winit wants straight alpha
                    let mut px = rgba.clone();
                    for p in px.chunks_exact_mut(4) {
                        let a = p[3] as u32;
                        if a > 0 && a < 255 {
                            for c in p.iter_mut().take(3) {
                                *c = ((*c as u32 * 255) / a).min(255) as u8;
                            }
                        }
                    }
                    if let Ok(src) = winit::window::CustomCursor::from_rgba(px, *w as u16, *h as u16, ((hot.0 as f32 * scale) as i32).clamp(0, *w as i32 - 1) as u16, ((hot.1 as f32 * scale) as i32).clamp(0, *h as i32 - 1) as u16) {
                        win.set_cursor(el.create_custom_cursor(src));
                    }
                }
            }
        }
        self.cursor_applied = view;
    }
    fn redraw(&mut self, el: &ActiveEventLoop) {
        let Some(win) = self.window.clone() else { return };
        let size = win.inner_size();
        let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32() * 1000.0;
        self.last = now;
        self.comp.resize(size.width, size.height);
        // a size or rate chosen in Settings
        if let Some((mw, mh, hz)) = self.comp.take_mode_request() {
            self.rate = Some(hz);
            self.shown = None;
            if (mw, mh) != (size.width, size.height) {
                self.set_window_size(&win, mw, mh);
            }
        }
        // inside another desktop: use its scale factor as the automatic UI scale, and offer the sizes and rates that
        // fit its monitor
        let host = win.scale_factor() as f32;
        let (monitor, most) = host_monitor(&win).unwrap_or(((size.width.max(1920), size.height.max(1080)), 60));
        let now_shown = ((size.width, size.height), monitor, most, (host * 100.0) as u32);
        if self.shown != Some(now_shown) {
            self.shown = Some(now_shown);
            let hz = self.rate.unwrap_or(most).min(most);
            let modes = glass_ui::display::window_modes(monitor, most, (size.width, size.height));
            self.comp.set_display(glass_ui::display::DisplayInfo { name: glass_ui::display::WINDOW.into(), refresh_mhz: hz * 1000, host_scale: Some(host), modes, ..Default::default() });
        }
        self.comp.pump();
        match self.gfx.as_mut() {
            Some(Gfx::Cpu { surface, .. }) => {
                self.comp.render_frame(dt.min(50.0));
                surface.resize(w, h).ok();
                if let Ok(mut buf) = surface.buffer_mut() {
                    // fullscreen fast path: present the client's own pixels, skip the composed canvas
                    let src = match self.comp.desktop.fullscreen_direct() {
                        Some(pm) => pm.data(),
                        None => self.comp.canvas.pm.data(),
                    };
                    for (dst, px) in buf.iter_mut().zip(src.chunks_exact(4)) {
                        *dst = (px[0] as u32) << 16 | (px[1] as u32) << 8 | px[2] as u32;
                    }
                    buf.present().ok();
                }
            }
            Some(Gfx::Gpu { surface, renderer, config }) => {
                if (config.width, config.height) != (size.width, size.height) {
                    config.width = size.width;
                    config.height = size.height;
                    surface.configure(&renderer.gpu.device, config);
                    renderer.resize((size.width, size.height));
                    self.comp.invalidate();
                }
                if self.comp.render_scene(dt.min(50.0)).is_some() {
                    let layers = self.comp.take_layers();
                    match surface.get_current_texture() {
                        wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                            let view = frame.texture.create_view(&Default::default());
                            if let Some(pm) = self.comp.desktop.fullscreen_direct() {
                                renderer.render_direct(pm, Some((&view, config.format)));
                            } else {
                                if self.comp.desktop.take_wallpaper_dirty() {
                                    renderer.wallpaper_changed();
                                }
                                renderer.render(self.comp.desktop.wallpaper_image(), &layers, Some((&view, config.format)));
                            }
                            self.comp.canvas.recycle(layers);
                            renderer.gpu.queue.present(frame);
                        }
                        wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                            surface.configure(&renderer.gpu.device, config);
                            self.comp.invalidate();
                        }
                        _ => self.comp.invalidate(), // timeout/occluded: try again next turn
                    }
                }
            }
            None => {}
        }
        self.sync_cursor(&win, el);
        if let Some(s) = self.opts.seconds {
            if self.started.elapsed().as_secs_f64() >= s {
                if let Some(p) = &self.opts.screenshot {
                    match &self.gfx {
                        Some(Gfx::Gpu { renderer, .. }) => println!("screenshot {} -> {:?}", p.display(), save_rgba(p, renderer.read_fb(), renderer.size())),
                        _ => println!("screenshot {} -> {:?}", p.display(), self.comp.save_screen_png(p)),
                    }
                }
                if let Some(c) = self.child.as_mut() {
                    let _ = c.kill();
                }
                el.exit();
            }
        }
    }
}

impl ApplicationHandler for App {
    /// Raw mouse motion (relative pointer for games and 3D viewports while a client holds a pointer lock).
    fn device_event(&mut self, _el: &ActiveEventLoop, _id: winit::event::DeviceId, event: winit::event::DeviceEvent) {
        if let winit::event::DeviceEvent::MouseMotion { delta } = event {
            if self.comp.pointer_locked() {
                self.comp.pointer_motion_relative(delta.0, delta.1);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
        }
    }
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Nacre Session (nested compositor)").with_inner_size(LogicalSize::new(1280.0, 800.0));
        let win = Arc::new(el.create_window(attrs).expect("create window"));
        let software_ok = self.opts.gfx == GfxChoice::Gpu || std::env::var("GLASS_GPU").map(|v| v == "force").unwrap_or(false);
        let mut gfx = None;
        if self.opts.gfx != GfxChoice::Cpu {
            match init_gpu(el, &win, software_ok) {
                Ok((g, name)) => {
                    self.comp.desktop.renderer_info = format!("GPU: {name}");
                    gfx = Some(g)
                }
                Err(e) if self.opts.gfx == GfxChoice::Gpu => {
                    eprintln!("glass-session: --gpu requested but {e}");
                    std::process::exit(1);
                }
                Err(e) => println!("renderer: CPU fallback ({e})\n  hint: if this machine has an NVIDIA GPU and `nvidia-smi` reports a driver/library mismatch, reboot to load the new driver"),
            }
        }
        let gfx = gfx.unwrap_or_else(|| {
            println!("renderer: CPU (software rasterizer)");
            self.comp.desktop.renderer_info = "CPU (software rasterizer)".into();
            let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
            let surface = softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface");
            Gfx::Cpu { _ctx: ctx, surface }
        });
        self.gfx = Some(gfx);
        if let Some((w, h, _)) = self.saved.take() {
            self.set_window_size(&win, w, h);
        }
        win.request_redraw();
        self.window = Some(win);
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        // clients are polled every loop turn; frames are drawn at the chosen rate
        let left = self.frame_time().saturating_sub(self.last.elapsed());
        if left > Duration::from_millis(1) {
            self.comp.pump();
            std::thread::sleep(left.min(Duration::from_millis(4)));
            return;
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        std::thread::sleep(Duration::from_millis(1));
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        if !matches!(ev, WindowEvent::RedrawRequested) {
            self.comp.invalidate(); // keyboard shortcuts act on the desktop directly
        }
        match ev {
            WindowEvent::CloseRequested => {
                if let Some(c) = self.child.as_mut() {
                    let _ = c.kill();
                }
                el.exit()
            }
            WindowEvent::RedrawRequested => self.redraw(el),
            WindowEvent::CursorMoved { position, .. } => self.comp.pointer_move(position.x as f32, position.y as f32),
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => -y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 40.0,
                };
                self.comp.wheel(lines);
            }
            WindowEvent::MouseInput { state, button: MouseButton::Middle, .. } => self.comp.pointer_button_code(0x112, state == ElementState::Pressed),
            WindowEvent::MouseInput { state, button: MouseButton::Back, .. } => self.comp.pointer_button_code(0x113, state == ElementState::Pressed),
            WindowEvent::MouseInput { state, button: MouseButton::Forward, .. } => self.comp.pointer_button_code(0x114, state == ElementState::Pressed),
            WindowEvent::MouseInput { state, button: MouseButton::Right, .. } => self.comp.pointer_button_right(state == ElementState::Pressed),
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => self.comp.pointer_button(state == ElementState::Pressed),
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if pressed && matches!(event.logical_key, Key::Named(NamedKey::F12)) && !self.comp.desktop.input_captured() {
                    self.shot_n += 1;
                    let p = PathBuf::from(format!("glass-session-{}.png", self.shot_n));
                    match &self.gfx {
                        Some(Gfx::Gpu { renderer, .. }) => println!("screenshot: {} ({:?})", p.display(), save_rgba(&p, renderer.read_fb(), renderer.size())),
                        _ => println!("screenshot: {} ({:?})", p.display(), self.comp.save_screen_png(&p)),
                    }
                    return;
                }
                // everything else goes the same way as in the display session
                if let Some(code) = event.physical_key.to_scancode() {
                    if pressed {
                        self.held.insert(code);
                    } else {
                        self.held.remove(&code);
                    }
                    self.comp.key_input(code, pressed, Some(glass_compositor::HostKey { text: event.text.as_deref(), repeat: event.repeat }));
                }
            }
            // the host took the keyboard: nothing stays pressed
            WindowEvent::Focused(false) => {
                let held = std::mem::take(&mut self.held);
                self.comp.release_keys(held);
            }
            _ => {}
        }
    }
}
