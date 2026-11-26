//! glass-files: the Glass desktop's file browser. Runs as a normal Wayland (or X11) application.
//!   glass-files [DIR]      browse DIR (default: your home folder)
//! Keys: arrows/PageUp/PageDown/Home/End move, Enter opens, Backspace (or Alt+Up) goes up, Alt+Left/Right back/forward,
//!       just type to filter, Esc clears the filter, Ctrl+H toggles hidden files, F5 reloads.
//! Right-click (or the Menu key) a file for "Open with". Files never changes your files. Opening uses the default
//! application (Settings > General > Default Apps), else xdg-open; $GLASS_FILES_OPENER overrides both.
use glass_files::model::home_dir;
use glass_files::{Files, Key, Mods};
use glass_ui::{Canvas, Settings, Tokens};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Window, WindowId};

struct App {
    files: Files,
    canvas: Canvas,
    window: Option<Arc<Window>>,
    ctx: Option<softbuffer::Context<Arc<Window>>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    mods: Mods,
    started: Instant,
    title: String,
    last_theme: Instant,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        // app id "glass-files" lets the desktop match this window to its dock entry; the desktop draws the frame
        // (title bar, buttons), so the app asks for no decorations of its own
        let attrs = Window::default_attributes().with_title(self.files.title()).with_inner_size(LogicalSize::new(960.0, 620.0)).with_decorations(false).with_name("glass-files", "glass-files");
        let win = Arc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface"));
        self.ctx = Some(ctx);
        win.request_redraw();
        self.window = Some(win);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => {
                let Some(win) = self.window.clone() else { return };
                let size = win.inner_size();
                let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
                // follow Settings (mode, palette, glass on/off) within a second of the user changing them
                if self.last_theme.elapsed().as_millis() > 800 {
                    self.last_theme = Instant::now();
                    let s = Settings::load();
                    self.files.tokens = Tokens::from_settings(&s);
                    self.files.browser = s.default_browser;
                }
                self.canvas.resize(size.width, size.height);
                self.files.resize(size.width as f32, size.height as f32);
                self.files.render(&mut self.canvas);
                if std::mem::take(&mut self.files.redraw) {
                    win.request_redraw();
                }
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
                let t = self.files.title();
                if t != self.title {
                    win.set_title(&t);
                    self.title = t;
                }
                return;
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                self.mods = Mods { ctrl: s.control_key(), alt: s.alt_key(), shift: s.shift_key() };
            }
            WindowEvent::CursorMoved { position, .. } => self.files.mouse_move(position.x as f32, position.y as f32),
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let (x, y) = (self.files.mx, self.files.my);
                self.files.click(x, y, self.started.elapsed().as_secs_f64() * 1000.0);
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => {
                let (x, y) = (self.files.mx, self.files.my);
                self.files.right_click(x, y);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 30.0,
                };
                self.files.wheel(lines);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let key = match &event.logical_key {
                    WKey::Named(NamedKey::ArrowUp) => Some(Key::Up),
                    WKey::Named(NamedKey::ArrowDown) => Some(Key::Down),
                    WKey::Named(NamedKey::ArrowLeft) => Some(Key::Left),
                    WKey::Named(NamedKey::ArrowRight) => Some(Key::Right),
                    WKey::Named(NamedKey::Home) => Some(Key::Home),
                    WKey::Named(NamedKey::End) => Some(Key::End),
                    WKey::Named(NamedKey::PageUp) => Some(Key::PageUp),
                    WKey::Named(NamedKey::PageDown) => Some(Key::PageDown),
                    WKey::Named(NamedKey::Enter) => Some(Key::Enter),
                    WKey::Named(NamedKey::Backspace) => Some(Key::Backspace),
                    WKey::Named(NamedKey::Escape) => Some(Key::Escape),
                    WKey::Named(NamedKey::F5) => Some(Key::F5),
                    WKey::Named(NamedKey::ContextMenu) => Some(Key::Menu),
                    WKey::Named(NamedKey::F10) if self.mods.shift => Some(Key::Menu),
                    WKey::Named(NamedKey::Space) => Some(Key::Char(" ".into())),
                    WKey::Character(c) => Some(Key::Char(if self.mods.ctrl { c.to_string() } else { event.text.as_ref().map(|t| t.to_string()).unwrap_or_else(|| c.to_string()) })),
                    _ => None,
                };
                if let Some(k) = key {
                    self.files.key(k, self.mods);
                }
            }
            _ => {}
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", include_str!("main.rs").lines().take(6).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    let dir = args.iter().find(|a| !a.starts_with('-')).map(PathBuf::from).unwrap_or_else(home_dir);
    let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
    let tokens = Tokens::from_settings(&Settings::load());
    let opener: Box<dyn FnMut(&std::path::Path) -> Result<(), String>> = Box::new(|p| {
        let prog = std::env::var("GLASS_FILES_OPENER").unwrap_or_else(|_| "xdg-open".into());
        let mut child = std::process::Command::new(&prog)
            .arg(p)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("{prog}: {e}"))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    });
    let mut files = Files::new(dir, tokens, (960.0, 620.0), opener);
    files.apps = glass_ui::apps::scan(&glass_ui::apps::app_dirs());
    files.browser = Settings::load().default_browser;
    // tests and scripts can send every open to one program instead
    if std::env::var_os("GLASS_FILES_OPENER").is_some() {
        files.apps.clear();
    }
    let el = EventLoop::new().expect("event loop (needs a Wayland or X11 display)");
    el.set_control_flow(ControlFlow::Wait);
    let mut app = App { files, canvas: Canvas::new(960, 620), window: None, ctx: None, surface: None, mods: Mods::default(), started: Instant::now(), title: String::new(), last_theme: Instant::now() };
    el.run_app(&mut app).expect("run");
}
