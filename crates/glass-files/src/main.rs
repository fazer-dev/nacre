//! glass-files: the Nacre desktop's file manager. Runs as a normal Wayland (or X11) application.
//!   glass-files [DIR...]            open folders (each in a tab; default: your home folder)
//!   glass-files FILE...             show files in their folder, selected
//!   glass-files --properties PATH   show a file's or folder's properties
//!   glass-files trash:              open the Trash
//!   glass-files --dbus-service      serve org.freedesktop.FileManager1 (used by other programs; see docs/FILES.md)
//!   glass-files --portal            serve the desktop portal's file chooser (used by browsers and other programs)
//!   glass-files --pick MODE ...     be the file picker (open, save or folder) and print the answer
//! Keys: arrows/PageUp/PageDown/Home/End select (Shift extends), Space toggles, Enter opens, Backspace/Alt+Up goes up,
//!       Alt+Left/Right back/forward, type to filter, Ctrl+F searches, Ctrl+L edits the path, Ctrl+C/X/V, Ctrl+Z undo,
//!       Del to Trash (Shift+Del for good), F2 rename, Ctrl+Shift+N new folder, Ctrl+T/W tabs, Ctrl+N window,
//!       F4 terminal, Alt+Enter properties, Ctrl+1/2 details/icons, Ctrl+H hidden files, F5 reload, Menu right-clicks.
//! Opening uses the default application (Settings > General > Default Apps), else xdg-open; $GLASS_FILES_OPENER
//! overrides both.
use glass_files::model::{home_dir, Kind};
use glass_files::{clip, Cmd, Files, Key, Mods};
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
    dnd: Option<glass_app::dnd::Dnd>,
}

impl App {
    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
    /// What the view asked of the window.
    fn requests(&mut self, el: &ActiveEventLoop) {
        for dir in std::mem::take(&mut self.files.new_windows) {
            if let Ok(exe) = std::env::current_exe() {
                let argv = vec![exe.display().to_string(), dir.display().to_string()];
                if let Err(e) = glass_ui::mime::spawn(&argv) {
                    self.files.status = Some(format!("Could not open a window: {e}"));
                }
            }
        }
        if self.files.quit {
            el.exit();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        // app id "glass-files" lets the desktop match this window to its dock entry; the desktop draws the frame
        // (title bar, buttons), so the app asks for no decorations of its own
        let size = if self.files.choosing.is_some() { LogicalSize::new(860.0, 560.0) } else { LogicalSize::new(1000.0, 640.0) };
        let attrs = Window::default_attributes().with_title(self.files.title()).with_inner_size(size).with_decorations(false).with_name("glass-files", "glass-files");
        let win = Arc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface"));
        self.ctx = Some(ctx);
        win.request_redraw();
        self.dnd = glass_app::dnd::Dnd::new(&win);
        win.set_ime_allowed(true);
        self.window = Some(win);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => {
                self.files.cancel_choosing();
                return el.exit();
            }
            WindowEvent::Focused(true) => {
                self.files.refresh_clipboard();
            }
            WindowEvent::RedrawRequested => {
                let Some(win) = self.window.clone() else { return };
                let size = win.inner_size();
                let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
                // follow Settings (mode, palette, glass on/off) within a second of the user changing them
                if self.last_theme.elapsed().as_millis() > 800 {
                    self.last_theme = Instant::now();
                    let s = Settings::load();
                    self.files.tokens = Tokens::from_settings(&s);
                    glass_ui::sound::configure(glass_ui::sound::Wanted::from(&s));
                    self.files.browser = s.default_browser;
                }
                self.canvas.resize(size.width, size.height);
                self.files.resize(size.width as f32, size.height as f32);
                self.files.render(&mut self.canvas);
                glass_ui::sound::flush();
                if std::mem::take(&mut self.files.redraw) {
                    win.request_redraw();
                }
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
            WindowEvent::CursorMoved { position, .. } => {
                self.files.mouse_move(position.x as f32, position.y as f32);
                // dragged out of the window: other windows and applications can take the files
                if let (Some(paths), Some(dnd)) = (self.files.dragged_out(), self.dnd.as_mut()) {
                    if dnd.start(paths) {
                        self.files.drag_handed_over();
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = (self.files.mx, self.files.my);
                match (button, state) {
                    (MouseButton::Left, ElementState::Pressed) => {
                        glass_ui::sound::cue(glass_ui::sound::Sfx::Tap);
                        self.files.press(x, y, self.started.elapsed().as_secs_f64() * 1000.0, self.mods)
                    }
                    (MouseButton::Left, ElementState::Released) => self.files.release(x, y, self.mods),
                    (MouseButton::Right, ElementState::Pressed) => self.files.right_click(x, y),
                    // middle click: open a folder in a new tab, close a tab
                    (MouseButton::Middle, ElementState::Pressed) => self.files.middle_click(x, y),
                    (MouseButton::Back, ElementState::Pressed) => self.files.side_button(false),
                    (MouseButton::Forward, ElementState::Pressed) => self.files.side_button(true),
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 30.0,
                };
                self.files.wheel(lines);
            }
            // text from an input method
            WindowEvent::Ime(winit::event::Ime::Commit(text)) => self.files.key(Key::Char(text), Mods::default()),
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
                    WKey::Named(NamedKey::Delete) => Some(Key::Delete),
                    WKey::Named(NamedKey::Escape) => Some(Key::Escape),
                    WKey::Named(NamedKey::Tab) => Some(Key::Tab),
                    WKey::Named(NamedKey::F2) => Some(Key::F2),
                    WKey::Named(NamedKey::F4) => Some(Key::F4),
                    WKey::Named(NamedKey::F5) => Some(Key::F5),
                    WKey::Named(NamedKey::ContextMenu) => Some(Key::Menu),
                    WKey::Named(NamedKey::F10) if self.mods.shift => Some(Key::Menu),
                    // the clipboard keys on some keyboards
                    WKey::Named(NamedKey::Copy) => {
                        self.files.run(Cmd::Copy);
                        None
                    }
                    WKey::Named(NamedKey::Paste) => {
                        self.files.run(Cmd::Paste);
                        None
                    }
                    WKey::Named(NamedKey::Space) => Some(Key::Char(" ".into())),
                    WKey::Character(c) => Some(Key::Char(if self.mods.ctrl || self.mods.alt { c.to_string() } else { event.text.as_ref().map(|t| t.to_string()).unwrap_or_else(|| c.to_string()) })),
                    _ => None,
                };
                if let Some(k) = key {
                    self.files.key(k, self.mods);
                }
            }
            _ => {}
        }
        self.requests(el);
        self.redraw();
    }
    /// Background work: operations, searches, drives and changes on disk.
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.files.now_ms = self.started.elapsed().as_secs_f64() * 1000.0;
        let scale = self.window.as_ref().map_or(1.0, |w| w.scale_factor()) as f32;
        for e in self.dnd.as_mut().map(|d| d.poll()).unwrap_or_default() {
            use glass_app::dnd::Event;
            match e {
                Event::Over { x, y } => self.files.incoming = Some((x * scale, y * scale)),
                Event::Left | Event::Ended => self.files.incoming = None,
                Event::Dropped { paths, x, y, copy } => self.files.dropped(paths, x * scale, y * scale, copy || self.mods.ctrl),
            }
            self.redraw();
        }
        let (changed, next) = self.files.tick();
        glass_ui::sound::flush();
        if changed {
            self.redraw();
        }
        self.requests(el);
        let next = if self.dnd.as_ref().is_some_and(|d| d.busy()) { next.min(30) } else { next };
        el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(next)));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//! ").trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
        return;
    }
    if args.iter().any(|a| a == "--portal") {
        if let Err(e) = glass_files::portal::serve() {
            eprintln!("glass-files: {e}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--dbus-service") {
        if let Err(e) = glass_files::dbus::serve() {
            eprintln!("glass-files: {e}");
            std::process::exit(1);
        }
        return;
    }
    // as the file picker: what follows --pick says what to ask for
    let asked = match args.iter().position(|a| a == "--pick") {
        Some(at) => match glass_ui::picker::Request::parse(std::env::args_os().skip(at + 2)) {
            Ok(r) => Some(r),
            Err(e) => {
                eprintln!("glass-files: {e}");
                std::process::exit(2);
            }
        },
        None => None,
    };
    let args: Vec<String> = if asked.is_some() { vec![] } else { args };
    let paths: Vec<PathBuf> = args.iter().filter(|a| !a.starts_with("--") && !a.starts_with("trash:")).map(|a| glass_ui::mime::path_of(a)).map(|p| std::fs::canonicalize(&p).unwrap_or(p)).collect();
    let dirs: Vec<PathBuf> = paths.iter().filter(|p| p.is_dir()).cloned().collect();
    let files_named: Vec<PathBuf> = paths.iter().filter(|p| !p.is_dir() && p.symlink_metadata().is_ok()).cloned().collect();
    // with --select the named folders are items to show, not places to open
    let dirs = if args.iter().any(|a| a == "--select") { vec![] } else { dirs };
    let first = dirs.first().cloned().or_else(|| files_named.first().and_then(|f| f.parent().map(|p| p.to_path_buf()))).unwrap_or_else(home_dir);
    glass_ui::sound::enable_output();
    glass_ui::sound::configure(glass_ui::sound::Wanted::from(&Settings::load()));
    let tokens = Tokens::from_settings(&Settings::load());
    let opener: Box<dyn FnMut(&std::path::Path) -> Result<(), String>> = Box::new(|p| {
        let prog = std::env::var("GLASS_FILES_OPENER").unwrap_or_else(|_| "xdg-open".into());
        glass_ui::mime::spawn(&[prog, p.display().to_string()])
    });
    let mut files = Files::new(first, tokens, (1000.0, 640.0), opener);
    files.apps = glass_ui::apps::scan(&glass_ui::apps::app_dirs());
    files.browser = Settings::load().default_browser;
    // tests and scripts can send every open to one program instead
    if std::env::var_os("GLASS_FILES_OPENER").is_some() {
        files.apps.clear();
    }
    files.clipboard = Box::new(clip::System);
    files.refresh_clipboard();
    files.watch_drives();
    files.bluetooth = std::fs::read_dir("/sys/class/bluetooth").is_ok_and(|mut d| d.next().is_some());
    for d in dirs.iter().skip(1) {
        files.new_tab(d.clone());
    }
    files.tab = 0;
    if args.iter().any(|a| a == "--properties") {
        if let Some(p) = paths.first() {
            files.reveal(std::slice::from_ref(p));
            files.run(Cmd::Properties);
        }
    } else if args.iter().any(|a| a == "--select") && !paths.is_empty() {
        // show these items (folders too) selected in their folder
        files.reveal(&paths);
    } else if !files_named.is_empty() {
        files.reveal(&files_named);
    }
    if args.iter().any(|a| a.starts_with("trash:")) {
        let home = files.home.clone();
        files.open_location(home, Kind::Trash);
    }
    let picking = asked.is_some();
    if let Some(r) = asked {
        files.choose(r);
    }
    let el = EventLoop::new().expect("event loop (needs a Wayland or X11 display)");
    let mut app = App { files, canvas: Canvas::new(1000, 640), window: None, ctx: None, surface: None, mods: Mods::default(), started: Instant::now(), title: String::new(), last_theme: Instant::now(), dnd: None };
    // the display going away (the session ending) is a normal way to finish, not a crash
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("glass-files: {e}");
        std::process::exit(1);
    }
    if picking {
        // one line on the output answers; leaving without choosing is a "no"
        match app.files.choosing.and_then(|c| c.done).flatten().and_then(|a| serde_json::to_string(&a).ok()) {
            Some(line) => println!("{line}"),
            None => std::process::exit(1),
        }
    }
}
