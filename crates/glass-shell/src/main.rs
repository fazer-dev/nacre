//! glass-shell entry point.
//!   glass-shell                      windowed nested session (a window on the host desktop)
//!   glass-shell --selftest N OUT.png windowed; after N frames save framebuffer PNG and exit
//!   glass-shell headless OUT_DIR     run the scripted scenario, write screenshots + checks
//!   glass-shell open FILE...         open files with their default applications
use glass_shell::desktop::{AppKind, Desktop};
use glass_ui::{Canvas, Settings};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{MouseScrollDelta, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use glass_shell::desktop::ShellEvent;
use glass_ui::edit::{Key as EditKey, Mods};
use winit::window::{Window, WindowId};

struct App {
    desktop: Desktop,
    canvas: Canvas,
    window: Option<Rc<Window>>,
    ctx: Option<softbuffer::Context<Rc<Window>>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    last: Instant,
    frames: u32,
    selftest: Option<(u32, PathBuf)>,
    shot_n: u32,
    ctrl: bool,
    alt: bool,
    shift: bool,
    frame_ms: Vec<f32>,
}

impl App {
    fn redraw(&mut self, el: &ActiveEventLoop) {
        let (Some(win), Some(surface)) = (self.window.clone(), self.surface.as_mut()) else { return };
        let size = win.inner_size();
        let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32() * 1000.0;
        self.last = now;
        self.canvas.resize(size.width, size.height);
        self.desktop.resize(size.width, size.height);
        let t = Instant::now();
        let animating = self.desktop.frame(dt.min(50.0), &mut self.canvas);
        self.frame_ms.push(t.elapsed().as_secs_f32() * 1000.0);
        surface.resize(w, h).ok();
        if let Ok(mut buf) = surface.buffer_mut() {
            for (dst, px) in buf.iter_mut().zip(self.canvas.pm.data().chunks_exact(4)) {
                *dst = (px[0] as u32) << 16 | (px[1] as u32) << 8 | px[2] as u32;
            }
            buf.present().ok();
        }
        self.frames += 1;
        if let Some((n, path)) = &self.selftest {
            // scripted: open Settings + Notes early so the capture shows real windows
            if self.frames == 3 {
                self.desktop.open_app(AppKind::Notes);
                self.desktop.open_app(AppKind::Settings);
            }
            if self.frames >= *n {
                let ok = self.canvas.save_png(path).is_ok();
                let avg = self.frame_ms.iter().sum::<f32>() / self.frame_ms.len() as f32;
                println!("selftest: {} frames, avg frame {:.2} ms, saved={} {}", self.frames, avg, ok, path.display());
                el.exit();
                return;
            }
            win.request_redraw();
        } else if animating {
            win.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Nacre Desktop (nested session)").with_inner_size(LogicalSize::new(1280.0, 800.0));
        let win = Rc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface"));
        self.ctx = Some(ctx);
        win.request_redraw();
        self.window = Some(win);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => self.redraw(el),
            WindowEvent::Resized(_) => {}
            WindowEvent::ModifiersChanged(m) => {
                self.ctrl = m.state().control_key();
                self.alt = m.state().alt_key();
                self.shift = m.state().shift_key();
                self.desktop.set_key_mods(Mods { ctrl: m.state().control_key(), shift: self.shift, alt: false });
            }
            WindowEvent::CursorMoved { position, .. } => self.desktop.pointer_move(position.x as f32, position.y as f32),
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => self.desktop.pointer_button(state == ElementState::Pressed),
            // typing into a sticky note (this window's own key events repeat by themselves)
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed && self.desktop.note_wants_keys() => {
                if let Some(key) = edit_key(&event.logical_key, event.text.as_deref(), self.ctrl) {
                    self.desktop.note_key(key, Mods { ctrl: self.ctrl, shift: self.shift, alt: self.alt });
                }
                // no host clipboard in this window: paste what was copied from a note
                if self.desktop.events.contains(&ShellEvent::Paste) {
                    self.desktop.events.retain(|e| !matches!(e, ShellEvent::Paste | ShellEvent::SetClipboard(_)));
                    self.desktop.paste_text(None);
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => self.desktop.pointer_button_right(true),
            WindowEvent::MouseInput { state: ElementState::Pressed, button: button @ (MouseButton::Back | MouseButton::Forward), .. } => {
                self.desktop.pointer_nav(button == MouseButton::Forward);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 30.0,
                };
                self.desktop.wheel(lines);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => match &event.logical_key {
                Key::Character(c) if self.ctrl && matches!(c.to_ascii_lowercase().as_str(), "a" | "c" | "x" | "v") => {
                    self.desktop.set_key_mods(Mods { ctrl: true, shift: self.shift, alt: false });
                    self.desktop.key_chord(c.chars().next().unwrap_or('a'));
                }
                Key::Named(NamedKey::Backspace) => self.desktop.key_backspace(),
                Key::Named(NamedKey::Tab) if !self.alt => self.desktop.key_tab(),
                Key::Named(NamedKey::Enter) => self.desktop.key_enter(),
                Key::Named(NamedKey::Escape) => self.desktop.key_escape(),
                Key::Named(NamedKey::F1) => self.desktop.toggle_launcher(),
                Key::Named(NamedKey::F10) if self.alt => self.desktop.key_toggle_maximize(),
                Key::Named(NamedKey::F9) if self.alt => self.desktop.key_minimize_window(),
                Key::Named(NamedKey::F2) => self.desktop.key_dock_focus(),
                Key::Named(NamedKey::F4) => self.desktop.key_quick_settings(),
                Key::Named(NamedKey::F3) => self.desktop.key_cycle_window(),
                Key::Named(NamedKey::Tab) if self.alt => self.desktop.key_cycle_window(),
                Key::Character(c) if self.ctrl && c.as_str().eq_ignore_ascii_case("w") => self.desktop.key_close_window(),
                Key::Named(NamedKey::ArrowLeft) if self.alt => if self.shift { self.desktop.key_resize_window(-24.0, 0.0) } else { self.desktop.key_move_window(-24.0, 0.0) },
                Key::Named(NamedKey::ArrowRight) if self.alt => if self.shift { self.desktop.key_resize_window(24.0, 0.0) } else { self.desktop.key_move_window(24.0, 0.0) },
                Key::Named(NamedKey::ArrowUp) if self.alt => if self.shift { self.desktop.key_resize_window(0.0, -24.0) } else { self.desktop.key_move_window(0.0, -24.0) },
                Key::Named(NamedKey::ArrowDown) if self.alt => if self.shift { self.desktop.key_resize_window(0.0, 24.0) } else { self.desktop.key_move_window(0.0, 24.0) },
                Key::Named(NamedKey::F12) => {
                    self.shot_n += 1;
                    let p = PathBuf::from(format!("glass-screenshot-{}.png", self.shot_n));
                    println!("screenshot: {} ({:?})", p.display(), self.canvas.save_png(&p));
                }
                Key::Named(NamedKey::ArrowUp) => self.desktop.key_up(),
                Key::Named(NamedKey::ArrowDown) => self.desktop.key_down(),
                Key::Named(NamedKey::ArrowLeft) => self.desktop.key_left(),
                Key::Named(NamedKey::ArrowRight) => self.desktop.key_right(),
                Key::Named(NamedKey::Delete) => self.desktop.key_delete(),
                Key::Named(NamedKey::Home) => self.desktop.key_home(),
                Key::Named(NamedKey::End) => self.desktop.key_end(),
                Key::Character(c) if self.ctrl && c.as_str().eq_ignore_ascii_case("s") => self.desktop.key_save(),
                Key::Named(NamedKey::Space) => self.desktop.key_text(" "),
                _ => {
                    if let Some(t) = &event.text {
                        if !t.chars().any(|c| c.is_control()) {
                            self.desktop.key_text(t);
                        }
                    }
                }
            },
            _ => {}
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

fn edit_key(key: &Key, text: Option<&str>, ctrl: bool) -> Option<EditKey> {
    Some(match key {
        Key::Named(NamedKey::ArrowUp) => EditKey::Up,
        Key::Named(NamedKey::ArrowDown) => EditKey::Down,
        Key::Named(NamedKey::ArrowLeft) => EditKey::Left,
        Key::Named(NamedKey::ArrowRight) => EditKey::Right,
        Key::Named(NamedKey::Home) => EditKey::Home,
        Key::Named(NamedKey::End) => EditKey::End,
        Key::Named(NamedKey::PageUp) => EditKey::PageUp,
        Key::Named(NamedKey::PageDown) => EditKey::PageDown,
        Key::Named(NamedKey::Enter) => EditKey::Enter,
        Key::Named(NamedKey::Backspace) => EditKey::Backspace,
        Key::Named(NamedKey::Delete) => EditKey::Delete,
        Key::Named(NamedKey::Insert) => EditKey::Insert,
        Key::Named(NamedKey::Escape) => EditKey::Escape,
        Key::Named(NamedKey::Tab) => EditKey::Tab,
        Key::Named(NamedKey::Space) => EditKey::Char(' '),
        Key::Character(c) => EditKey::Char(if ctrl { c.chars().next()? } else { text.and_then(|t| t.chars().next()).or_else(|| c.chars().next())? }),
        _ => return None,
    })
}

const USAGE: &str = "glass-shell: the Nacre desktop shell in one window (no external Wayland clients; see glass-session for those)
  glass-shell                      start the Nacre session (same as glass-session: compositor, your installed apps)
  glass-shell --demo               old single-window demo without external apps
  glass-shell --selftest N OUT.png run N frames windowed, save a PNG, exit
  glass-shell headless OUT_DIR     run the scripted scenario, write screenshots + checks
  glass-shell --reset-settings     back up the settings file and start from defaults
  glass-shell --help               this text";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return;
    }
    if args.first().map(String::as_str) == Some("open") {
        // open files with their default applications (the session's xdg-open helper uses this)
        let apps = glass_shell::apps::scan(&glass_shell::apps::app_dirs());
        let browser = Settings::load().default_browser;
        let mut failed = false;
        for a in &args[1..] {
            let path = glass_ui::mime::path_of(a);
            if let Err(e) = glass_ui::mime::open_file(&path, &apps, &browser) {
                eprintln!("glass-shell open: {}: {e}", path.display());
                failed = true;
            }
        }
        std::process::exit(i32::from(failed || args.len() < 2));
    }
    if let Some(bad) = args.first().filter(|a| a.starts_with('-') && !matches!(a.as_str(), "--selftest" | "--reset-settings" | "--demo")) {
        eprintln!("unknown option {bad}\n{USAGE}");
        std::process::exit(2);
    }
    if args.first().map(String::as_str) == Some("headless") {
        let out = PathBuf::from(args.get(1).expect("usage: glass-shell headless OUT_DIR"));
        std::fs::create_dir_all(&out).expect("create output dir");
        // keep the user's real settings untouched: use a throwaway config dir
        let cfg = out.join(".config-test");
        let _ = std::fs::remove_dir_all(&cfg);
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &cfg) };
        unsafe { std::env::set_var("GLASS_CACHE_DIR", cfg.join("cache")) };
        let mut s = glass_shell::scenario::run(1280, 800, Some(&out));
        // `headless OUT --quick`: only the scripted checks (no viewport sweep, no motion clip): for fast iteration
        let quick = args.iter().any(|a| a == "--quick");
        if quick {
            let _ = std::fs::remove_dir_all(&cfg);
            std::fs::write(out.join("scenario.log"), s.log.join("\n") + "\n").ok();
            println!("{} checks logged, {} failed (quick run)", s.log.iter().filter(|l| l.starts_with("[PASS]") || l.starts_with("[FAIL]")).count(), s.failures);
            std::process::exit(if s.failures == 0 { 0 } else { 1 });
        }
        for l in glass_shell::scenario::viewport_sweep(Some(&out.join("viewports"))) {
            println!("{l}");
            if l.contains("[FAIL]") {
                s.failures += 1;
            }
            s.log.push(l);
        }
        // motion clip from the shell's own framebuffer (fixed 60 Hz virtual clock)
        let frames = out.join("frames-tmp");
        let n = glass_shell::scenario::record_motion(1280, 800, &frames);
        let clip = out.join("motion-window-launcher-toast.mp4");
        let ff = std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-framerate", "60", "-i"])
            .arg(frames.join("%04d.png"))
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "20"])
            .arg(&clip)
            .status();
        match ff {
            Ok(st) if st.success() => println!("[CLIP] {} ({n} frames @ 60 fps virtual clock)", clip.display()),
            other => println!("[CLIP] ffmpeg unavailable or failed ({other:?}); no clip written"),
        }
        let _ = std::fs::remove_dir_all(&frames);
        let _ = std::fs::remove_dir_all(&cfg);
        std::fs::write(out.join("scenario.log"), s.log.join("\n") + "\n").ok();
        println!("{} checks logged, {} failed", s.log.iter().filter(|l| l.starts_with("[PASS]") || l.starts_with("[FAIL]")).count(), s.failures);
        std::process::exit(if s.failures == 0 { 0 } else { 1 });
    }
    // Default: run the real session (compositor + launcher with your installed apps). The old single-window demo
    // (no external apps) stays available as --demo for tests.
    if args.is_empty() || (args.len() == 1 && args[0] == "--reset-settings") {
        use std::os::unix::process::CommandExt;
        let mut candidates = vec![];
        if let Ok(exe) = std::env::current_exe() {
            candidates.push(exe.with_file_name("glass-session"));
            // `cargo run` puts us in target/debug; the session is usually built in target/release
            if let Some(t) = exe.parent().and_then(|d| d.parent()) {
                candidates.push(t.join("release/glass-session"));
                candidates.push(t.join("debug/glass-session"));
            }
        }
        candidates.extend(std::env::var("PATH").unwrap_or_default().split(':').map(|d| PathBuf::from(d).join("glass-session")));
        if let Some(sess) = candidates.into_iter().find(|p| p.is_file()) {
            let err = std::process::Command::new(sess).args(&args).exec();
            eprintln!("could not start glass-session: {err}");
            std::process::exit(1);
        }
        eprintln!("glass-shell: cannot find glass-session, so the launcher would have no installed apps.\nBuild it with:  cargo build --release -p glass-compositor\n(or run the old app-less demo explicitly with: glass-shell --demo)");
        std::process::exit(1);
    }
    let selftest = if args.first().map(String::as_str) == Some("--selftest") {
        // isolated config so a self-test never touches the user's settings
        let cfg = std::env::temp_dir().join(format!("glass-selftest-{}", std::process::id()));
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", cfg) };
        Some((args[1].parse().expect("frame count"), PathBuf::from(&args[2])))
    } else {
        None
    };
    if args.iter().any(|a| a == "--reset-settings") {
        match Settings::reset_with_backup() {
            Ok(Some(p)) => println!("settings reset; previous file kept as {}", p.display()),
            Ok(None) => println!("no settings file to reset"),
            Err(e) => eprintln!("could not reset settings: {e}"),
        }
    }
    let loaded = Settings::load_checked();
    let settings = loaded.settings;
    let el = EventLoop::new().expect("event loop (needs a Wayland/X11 display)");
    el.set_control_flow(ControlFlow::Wait);
    let mut desktop = Desktop::new(1280, 800, settings);
    if std::env::var("GLASS_NO_WIDGETS").is_err() {
        desktop.load_widgets();
        desktop.load_stickies();
    }
    let mut app = App {
        desktop,
        canvas: Canvas::new(1280, 800),
        window: None,
        ctx: None,
        surface: None,
        last: Instant::now(),
        frames: 0,
        selftest,
        shot_n: 0,
        ctrl: false,
        alt: false,
        shift: false,
        frame_ms: vec![],
    };
    if let Some(n) = loaded.notice {
        eprintln!("{n}");
        app.desktop.notify("Settings reset", "Your old settings file was kept as a backup.");
    }
    // the display going away (the session ending) is a normal way to finish, not a crash
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("glass-shell: {e}");
        std::process::exit(1);
    }
}
