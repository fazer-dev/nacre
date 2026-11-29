//! glass-greeter: the Nacre login screen for greetd.
//!   glass-greeter                 run as the greetd greeter (needs $GREETD_SOCK; started by `glass-session --drm --spawn glass-greeter`)
//!   glass-greeter --demo          try the screen anywhere: fake users, no real sign-in
//!   glass-greeter --screenshot F  render the demo screen once to a PNG and exit (no window needed)
use glass_auth::accounts::{self, Account};
use glass_greeter::*;
use glass_ui::Canvas;
use std::sync::Arc;
use std::time::Instant;
use glass_ui::edit::{Key as Edit, Mods};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Fullscreen, Window, WindowId};

fn demo_users() -> Vec<Account> {
    let a = |n: &str, f: &str, admin: bool| Account { name: n.into(), uid: 1000, gid: 1000, full_name: f.into(), home: format!("/home/{n}").into(), shell: "/bin/bash".into(), admin, groups: vec![] };
    vec![a("ada", "Ada Lovelace", true), a("grace", "Grace Hopper", false), a("linus", "Linus T", false)]
}

fn build(demo: bool) -> Greeter {
    let mut sessions = accounts::sessions();
    if demo && sessions.is_empty() {
        sessions = vec![("Nacre".into(), "glass-start".into()), ("GNOME".into(), "gnome-session".into())];
    }
    let users = if demo { demo_users() } else { accounts::list() };
    let connect: Connector = if demo {
        Arc::new(|| Err(std::io::Error::other("this is the demo screen: no sign-in service")))
    } else {
        Arc::new(|| std::os::unix::net::UnixStream::connect(std::env::var("GREETD_SOCK").map_err(|_| std::io::Error::other("GREETD_SOCK is not set"))?))
    };
    Greeter::new(users, sessions, connect)
}

struct App {
    g: Greeter,
    canvas: Canvas,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    last: Instant,
    mods: Mods,
}
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Nacre login").with_decorations(false).with_fullscreen(Some(Fullscreen::Borderless(None))).with_name("glass-greeter", "glass-greeter");
        let win = Arc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface"));
        win.request_redraw();
        self.window = Some(win);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => return, // a login screen does not close
            WindowEvent::RedrawRequested => {
                let Some(win) = self.window.clone() else { return };
                let size = win.inner_size();
                let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
                let dt = self.last.elapsed().as_secs_f32() * 1000.0;
                self.last = Instant::now();
                let moving = self.g.tick(dt.min(100.0));
                self.canvas.resize(size.width, size.height);
                self.g.draw(&mut self.canvas);
                if let Some(s) = self.surface.as_mut() {
                    s.resize(w, h).ok();
                    if let Ok(mut buf) = s.buffer_mut() {
                        for (dst, px) in buf.iter_mut().zip(self.canvas.pm.data().chunks_exact(4)) {
                            *dst = (px[0] as u32) << 16 | (px[1] as u32) << 8 | px[2] as u32;
                        }
                        buf.present().ok();
                    }
                }
                if let Some(cmd) = self.g.power_request.take() {
                    let _ = std::process::Command::new("systemctl").arg(cmd).spawn();
                }
                if self.g.done {
                    el.exit(); // greetd takes over and starts the session
                    return;
                }
                let _ = moving;
                win.request_redraw(); // the clock and caret keep moving
                return;
            }
            WindowEvent::ModifiersChanged(m) => {
                self.mods = Mods { ctrl: m.state().control_key(), alt: m.state().alt_key(), shift: m.state().shift_key() };
                self.g.shift = self.mods.shift;
            }
            WindowEvent::CursorMoved { position, .. } => self.g.moved(position.x as f32, position.y as f32),
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => self.g.release(),
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let (x, y) = self.g.mouse;
                self.g.click(x, y);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => match &event.logical_key {
                Key::Named(NamedKey::Enter) => self.g.submit(),
                Key::Named(NamedKey::Backspace) => self.g.backspace(),
                Key::Named(NamedKey::Escape) => self.g.clear(),
                Key::Named(NamedKey::ArrowLeft) => self.g.edit(Edit::Left, self.mods),
                Key::Named(NamedKey::ArrowRight) => self.g.edit(Edit::Right, self.mods),
                Key::Named(NamedKey::Home) => self.g.edit(Edit::Home, self.mods),
                Key::Named(NamedKey::End) => self.g.edit(Edit::End, self.mods),
                Key::Named(NamedKey::Delete) => self.g.edit(Edit::Delete, self.mods),
                Key::Character(c) if self.mods.ctrl && c.as_str().eq_ignore_ascii_case("a") => self.g.edit(Edit::Char('a'), self.mods),
                Key::Named(NamedKey::Tab) => self.g.next_session(),
                _ => {
                    if let Some(t) = event.text.as_ref() {
                        self.g.type_text(t);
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    if flag("--help") || flag("-h") {
        println!("{}", include_str!("main.rs").lines().take(5).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--screenshot") {
        let Some(path) = args.get(i + 1) else { return eprintln!("--screenshot needs a file name") };
        let mut g = build(true);
        let mut c = Canvas::new(1280, 800);
        g.since_ms = 0.0;
        g.type_text("hunter2hunter");
        g.draw(&mut c);
        let _ = c.pm.save_png(path);
        println!("wrote {path}");
        return;
    }
    let demo = flag("--demo");
    if !demo && std::env::var("GREETD_SOCK").is_err() {
        eprintln!("glass-greeter: GREETD_SOCK is not set, so greetd did not start this program.\nTry the screen with:  glass-greeter --demo");
        std::process::exit(1);
    }
    let el = EventLoop::new().expect("event loop (needs a Wayland display)");
    el.set_control_flow(ControlFlow::Wait);
    let mut app = App { g: build(demo), canvas: Canvas::new(1280, 800), window: None, surface: None, last: Instant::now(), mods: Mods::default() };
    // the display going away (the session ending) is a normal way to finish, not a crash
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("glass-greeter: {e}");
        std::process::exit(1);
    }
}
