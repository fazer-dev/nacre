//! glass-photos: Photos and the Image Viewer.
//!   glass-photos                 browse your pictures
//!   glass-photos --view FILE     view one picture or animation (arrows move through its folder)
//! Viewer keys: Left/Right previous/next, +/- zoom, 0 fit, 1 actual size, R rotate, I details, F full screen,
//! Space play/pause an animation, , and . step frames, Esc back. The wheel zooms, dragging moves, double-click toggles size.
//! Nothing on disk is ever changed.
use glass_photos::{default_places, Key, Photos, Request};
use glass_ui::{Canvas, Settings, Tokens};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Fullscreen, Window, WindowId};

struct App {
    photos: Photos,
    viewer_only: bool,
    canvas: Canvas,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    started: Instant,
    last: Instant,
    title: String,
    wake: Option<Instant>,
    last_theme: Instant,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let id = if self.viewer_only { "glass-viewer" } else { "glass-photos" };
        let attrs = Window::default_attributes().with_title(self.photos.title()).with_inner_size(LogicalSize::new(980.0, 660.0)).with_decorations(false).with_name(id, id);
        let win = Arc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface"));
        win.request_redraw();
        self.window = Some(win);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => return el.exit(),
            WindowEvent::RedrawRequested => {
                let Some(win) = self.window.clone() else { return };
                let size = win.inner_size();
                let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
                if self.last_theme.elapsed().as_millis() > 800 {
                    self.last_theme = Instant::now();
                    let s = Settings::load();
                    glass_ui::sound::configure(glass_ui::sound::Wanted::from(&s));
                    self.photos.tokens = Tokens::from_settings(&s);
                }
                let now = Instant::now();
                let dt = (now - self.last).as_secs_f32() * 1000.0;
                self.last = now;
                let next = self.photos.tick(dt.min(1000.0));
                self.canvas.resize(size.width, size.height);
                self.photos.resize(size.width as f32, size.height as f32);
                let waiting = self.photos.render(&mut self.canvas);
                if let Some(s) = self.surface.as_mut() {
                    s.resize(w, h).ok();
                    if let Ok(mut buf) = s.buffer_mut() {
                        for (dst, px) in buf.iter_mut().zip(self.canvas.pm.data().chunks_exact(4)) {
                            // the top byte carries alpha: Glass shows its glass through the see-through parts
                            *dst = (px[3] as u32) << 24 | (px[0] as u32) << 16 | (px[1] as u32) << 8 | px[2] as u32;
                        }
                        buf.present().ok();
                    }
                }
                let t = self.photos.title();
                if t != self.title {
                    win.set_title(&t);
                    self.title = t;
                }
                self.wake = next.or(waiting.then_some(15.0)).map(|ms| Instant::now() + Duration::from_secs_f32(ms / 1000.0));
                return;
            }
            WindowEvent::CursorMoved { position, .. } => self.photos.mouse_move(position.x as f32, position.y as f32),
            WindowEvent::MouseInput { state: ElementState::Pressed, button: button @ (MouseButton::Back | MouseButton::Forward), .. } => self.photos.side_button(button == MouseButton::Forward),
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                if state == ElementState::Pressed {
                    glass_ui::sound::cue(glass_ui::sound::Sfx::Tap);
                    let (x, y) = (self.photos.mx, self.photos.my);
                    self.photos.click(x, y, self.started.elapsed().as_secs_f64() * 1000.0);
                } else {
                    self.photos.mouse_up();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => self.photos.wheel(match delta {
                MouseScrollDelta::LineDelta(_, y) => -y,
                MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 30.0,
            }),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let key = match &event.logical_key {
                    WKey::Named(NamedKey::ArrowLeft) => Some(Key::Left),
                    WKey::Named(NamedKey::ArrowRight) => Some(Key::Right),
                    WKey::Named(NamedKey::ArrowUp) => Some(Key::Up),
                    WKey::Named(NamedKey::ArrowDown) => Some(Key::Down),
                    WKey::Named(NamedKey::Home) => Some(Key::Home),
                    WKey::Named(NamedKey::End) => Some(Key::End),
                    WKey::Named(NamedKey::Enter) => Some(Key::Enter),
                    WKey::Named(NamedKey::Escape) => Some(Key::Escape),
                    WKey::Named(NamedKey::Backspace) => Some(Key::Backspace),
                    WKey::Named(NamedKey::Space) => Some(Key::Space),
                    WKey::Named(NamedKey::F5) => Some(Key::F5),
                    WKey::Named(NamedKey::F11) => Some(Key::Char('f')),
                    WKey::Character(c) => c.chars().next().map(Key::Char),
                    _ => None,
                };
                if let Some(k) = key {
                    self.photos.key(k);
                }
            }
            _ => {}
        }
        glass_ui::sound::flush();
        for r in std::mem::take(&mut self.photos.requests) {
            match r {
                Request::Close => el.exit(),
                Request::Print(file) => {
                    if let Err(e) = std::process::Command::new(glass_ui::beside_program("glass-print")).arg(file).spawn() {
                        eprintln!("glass-photos: the print window could not be opened: {e}");
                    }
                }
                Request::Fullscreen(on) => {
                    if let Some(w) = &self.window {
                        w.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
                    }
                }
            }
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
    /// Sleep until the next animation frame or finished decode is due.
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        match self.wake {
            Some(t) if Instant::now() >= t => {
                self.wake = None;
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
                el.set_control_flow(ControlFlow::Wait);
            }
            Some(t) => el.set_control_flow(ControlFlow::WaitUntil(t)),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", include_str!("main.rs").lines().take(7).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    glass_ui::sound::enable_output();
    glass_ui::sound::configure(glass_ui::sound::Wanted::from(&Settings::load()));
    let tokens = Tokens::from_settings(&Settings::load());
    let file = args.iter().find(|a| !a.starts_with("--")).map(|a| glass_ui::mime::path_of(a));
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into()));
    let (photos, viewer_only) = match file {
        Some(f) if f.is_dir() => (Photos::library(tokens, vec![(f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Folder".into()), f.clone())]), false),
        Some(f) => (Photos::viewer(tokens, &std::fs::canonicalize(&f).unwrap_or(f), false), true),
        None => (Photos::library(tokens, default_places(&home)), false),
    };
    let el = EventLoop::new().expect("event loop (needs a Wayland or X11 display)");
    let now = Instant::now();
    let mut app = App { photos, viewer_only, canvas: Canvas::new(980, 660), window: None, surface: None, started: now, last: now, title: String::new(), wake: None, last_theme: now };
    // the display going away (the session ending) is a normal way to finish, not a crash
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("glass-photos: {e}");
        std::process::exit(1);
    }
}
