//! The window around a Nacre application. An application implements [`Program`] with plain data (so it can be tested
//! without a display); [`run`] gives it a window, draws it, turns input into its calls and does what it asks for.
pub mod dnd;

use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Settings};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Window, WindowId};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

/// What an application wants from its window (returned by `Program::requests`).
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Quit,
    /// Start a program (argv).
    Spawn(Vec<String>),
    /// Put text on the clipboard.
    Copy(String),
    /// Fetch the clipboard and hand it to `Program::paste`.
    Paste,
}

pub trait Program {
    /// Wayland app id (matches the desktop entry).
    fn app_id(&self) -> &'static str;
    fn title(&self) -> String;
    /// First window size in logical units.
    fn initial_size(&self) -> (f32, f32) {
        (1000.0, 680.0)
    }
    /// Settings changed (theme, glass, palette...); also called once at the start.
    fn theme(&mut self, settings: &Settings);
    /// Draw at the canvas's logical size.
    fn render(&mut self, c: &mut Canvas);
    fn pointer_move(&mut self, x: f32, y: f32);
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods);
    fn release(&mut self, button: Button, x: f32, y: f32);
    /// Scroll by lines (positive: down); `sideways` likewise.
    fn wheel(&mut self, lines: f32, sideways: f32, mods: Mods);
    fn key(&mut self, key: Key, mods: Mods);
    /// Text pasted after a `Request::Paste` (empty clipboard: `None`).
    fn paste(&mut self, _text: Option<String>) {}
    /// Background work; returns whether to redraw and how long until the next call.
    fn tick(&mut self) -> (bool, Duration) {
        (false, Duration::from_millis(800))
    }
    /// Files dragged from another window were let go on this one.
    fn dropped(&mut self, _paths: Vec<std::path::PathBuf>) {}
    fn focus(&mut self, _focused: bool) {}
    /// The window was asked to close: true to close now.
    fn close(&mut self) -> bool {
        true
    }
    fn requests(&mut self) -> Vec<Request>;
}

/// The session clipboard as text.
pub mod clipboard {
    use std::io::Read;
    pub fn copy(text: &str) -> Result<(), String> {
        use wl_clipboard_rs::copy::{MimeType, Options, Source};
        Options::new().copy(Source::Bytes(text.as_bytes().into()), MimeType::Text).map_err(|e| format!("Clipboard: {e}"))
    }
    pub fn paste() -> Option<String> {
        use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents};
        let (pipe, _) = get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Text).ok()?;
        // bounded in size and time: a stuck or enormous offer must not hang the window
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = vec![];
            let ok = pipe.take(8 << 20).read_to_end(&mut bytes).is_ok();
            let _ = tx.send(ok.then(|| String::from_utf8_lossy(&bytes).into_owned()));
        });
        rx.recv_timeout(Duration::from_millis(700)).ok().flatten()
    }
    use std::time::Duration;
}

/// A key as winit reports it, as the Nacre text editor knows it.
pub fn translate(logical: &WKey, text: Option<&str>, mods: Mods) -> Option<Key> {
    Some(match logical {
        WKey::Named(n) => match n {
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::Enter => Key::Enter,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::Insert => Key::Insert,
            NamedKey::Escape => Key::Escape,
            NamedKey::Tab => Key::Tab,
            NamedKey::Space => Key::Char(' '),
            NamedKey::F1 => Key::F(1),
            NamedKey::F2 => Key::F(2),
            NamedKey::F3 => Key::F(3),
            NamedKey::F4 => Key::F(4),
            NamedKey::F5 => Key::F(5),
            NamedKey::F6 => Key::F(6),
            NamedKey::F7 => Key::F(7),
            NamedKey::F8 => Key::F(8),
            NamedKey::F9 => Key::F(9),
            NamedKey::F10 => Key::F(10),
            NamedKey::F11 => Key::F(11),
            NamedKey::F12 => Key::F(12),
            _ => return None,
        },
        // with Ctrl or Alt held, the key's own character; otherwise what it types
        WKey::Character(c) => Key::Char(if mods.ctrl || mods.alt { c.chars().next()? } else { text.and_then(|t| t.chars().next()).or_else(|| c.chars().next())? }),
        _ => return None,
    })
}

struct Host<P: Program> {
    dnd: Option<dnd::Dnd>,
    program: P,
    canvas: Canvas,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    mods: Mods,
    pointer: (f32, f32),
    /// A mouse button is held.
    down: u32,
    /// Pointer movement not yet drawn: when it began and when it last went on.
    stale: Option<(Instant, Instant)>,
    /// The pointer shape last asked for.
    shape: &'static str,
    title: String,
    themed: Instant,
    settings: Settings,
}

impl<P: Program> Host<P> {
    fn scale(&self) -> f32 {
        self.window.as_ref().map_or(1.0, |w| w.scale_factor() as f32)
    }
    /// Show the pointer the thing under it asks for (a hand over buttons, a bar over text).
    fn point(&mut self) {
        let shape = self.canvas.cursor_at(self.pointer.0, self.pointer.1);
        if shape != self.shape {
            if let Some(w) = &self.window {
                self.shape = shape;
                w.set_cursor(shape.parse::<winit::window::CursorIcon>().unwrap_or_default());
            }
        }
    }
    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
    fn serve(&mut self, el: &ActiveEventLoop) {
        // a paste may ask for more, so go round until quiet (bounded)
        for _ in 0..4 {
            let requests = self.program.requests();
            if requests.is_empty() {
                break;
            }
            for r in requests {
                match r {
                    Request::Quit => el.exit(),
                    Request::Spawn(argv) => {
                        if let Err(e) = glass_ui::mime::spawn(&argv) {
                            eprintln!("{}: {e}", self.program.app_id());
                        }
                    }
                    Request::Copy(text) => {
                        glass_ui::sound::cue(glass_ui::sound::Sfx::Copy);
                        if let Err(e) = clipboard::copy(&text) {
                            eprintln!("{}: {e}", self.program.app_id());
                        }
                    }
                    Request::Paste => self.program.paste(clipboard::paste()),
                }
            }
            self.redraw();
        }
    }
    /// Follow Settings within a second of the user changing them.
    fn follow_settings(&mut self, force: bool) {
        if force || self.themed.elapsed() > Duration::from_millis(900) {
            self.themed = Instant::now();
            let s = Settings::load();
            if force || s != self.settings {
                self.settings = s;
                glass_ui::sound::configure(glass_ui::sound::Wanted::from(&self.settings));
                self.program.theme(&self.settings);
                self.redraw();
            }
        }
    }
    fn draw(&mut self) {
        let Some(win) = self.window.clone() else { return };
        let size = win.inner_size();
        let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
        self.stale = None;
        self.canvas.resize(size.width, size.height);
        self.canvas.set_scale(self.scale());
        self.program.render(&mut self.canvas);
        self.point();
        glass_ui::sound::flush();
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
        let t = self.program.title();
        if t != self.title {
            win.set_title(&t);
            self.title = t;
        }
    }
}

impl<P: Program> ApplicationHandler for Host<P> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let id = self.program.app_id();
        let (w, h) = self.program.initial_size();
        // the desktop draws the frame (title bar, buttons), so the app asks for no decorations of its own
        let attrs = Window::default_attributes().with_title(self.program.title()).with_inner_size(LogicalSize::new(w as f64, h as f64)).with_decorations(false).with_name(id, id);
        let win = Arc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface"));
        win.request_redraw();
        self.dnd = dnd::Dnd::new(&win);
        // input methods (typing Chinese, Japanese, Korean...) send their text separately
        win.set_ime_allowed(true);
        self.window = Some(win);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => {
                if self.program.close() {
                    return el.exit();
                }
            }
            WindowEvent::RedrawRequested => return self.draw(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {}
            WindowEvent::Focused(f) => {
                self.program.focus(f);
                if f {
                    self.follow_settings(false);
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                self.mods = Mods { ctrl: s.control_key(), alt: s.alt_key(), shift: s.shift_key() };
                return;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let k = self.scale();
                let before = self.pointer;
                self.pointer = (position.x as f32 / k, position.y as f32 / k);
                self.program.pointer_move(self.pointer.0, self.pointer.1);
                self.point();
                // inside the same controls the picture hardly changes: it is drawn when the pointer rests, or now and
                // then while it goes on (the desktop would otherwise redraw everything for each of a mouse's thousand
                // movements a second)
                if self.down == 0 && self.canvas.areas_at(before.0, before.1) == self.canvas.areas_at(self.pointer.0, self.pointer.1) {
                    let now = Instant::now();
                    self.stale = Some((self.stale.map_or(now, |s| s.0), now));
                    return;
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    MouseButton::Middle => Button::Middle,
                    MouseButton::Back => Button::Back,
                    MouseButton::Forward => Button::Forward,
                    MouseButton::Other(_) => return,
                };
                let (x, y) = self.pointer;
                match state {
                    ElementState::Pressed => {
                        self.down += 1;
                        if button == Button::Left {
                            glass_ui::sound::cue(glass_ui::sound::Sfx::Tap);
                        }
                        self.program.press(button, x, y, self.mods)
                    }
                    ElementState::Released => {
                        self.down = self.down.saturating_sub(1);
                        self.program.release(button, x, y)
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (-x, -y),
                    MouseScrollDelta::PixelDelta(p) => (-(p.x as f32) / 30.0, -(p.y as f32) / 30.0),
                };
                // with Shift a vertical wheel scrolls sideways
                let (x, y) = if self.mods.shift && x == 0.0 { (y, 0.0) } else { (x, y) };
                self.program.wheel(y, x, self.mods);
            }
            WindowEvent::Ime(winit::event::Ime::Commit(text)) => {
                for c in text.chars().filter(|c| !c.is_control()) {
                    self.program.key(Key::Char(c), Mods::default());
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let Some(k) = translate(&event.logical_key, event.text.as_deref(), self.mods) {
                    self.program.key(k, self.mods);
                }
            }
            _ => return,
        }
        self.serve(el);
        glass_ui::sound::flush();
        self.redraw();
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.follow_settings(false);
        for e in self.dnd.as_mut().map(|d| d.poll()).unwrap_or_default() {
            if let dnd::Event::Dropped { paths, .. } = e {
                self.program.dropped(paths);
                self.redraw();
            }
        }
        let (changed, mut next) = self.program.tick();
        if self.dnd.as_ref().is_some_and(|d| d.busy()) {
            next = next.min(Duration::from_millis(30));
        }
        if changed {
            self.redraw();
        }
        if let Some((since, last)) = self.stale {
            let (rest, cap) = (Duration::from_millis(50), Duration::from_millis(250));
            if last.elapsed() >= rest || since.elapsed() >= cap {
                self.redraw();
            } else {
                next = next.min((rest - last.elapsed()).min(cap - since.elapsed()));
            }
        }
        self.serve(el);
        glass_ui::sound::flush();
        el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + next.min(Duration::from_millis(1000))));
    }
}

/// Open a window for the program and run until it closes.
pub fn run(mut program: impl Program) -> Result<(), String> {
    let settings = Settings::load();
    glass_ui::sound::enable_output();
    program.theme(&settings);
    let el = EventLoop::new().map_err(|e| format!("cannot open a window (needs a Wayland or X11 display): {e}"))?;
    let (w, h) = program.initial_size();
    let mut host = Host { dnd: None, program, canvas: Canvas::new(w as u32, h as u32), window: None, surface: None, mods: Mods::default(), pointer: (-1.0, -1.0), down: 0, stale: None, shape: "default", title: String::new(), themed: Instant::now(), settings };
    host.follow_settings(true);
    // the display going away (the session ending) is a normal way to finish, not a crash
    el.run_app(&mut host).map_err(|e| e.to_string())
}
