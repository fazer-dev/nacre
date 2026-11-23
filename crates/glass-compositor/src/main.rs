//! glass-session: the Glass desktop as a Wayland compositor.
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
use winit::keyboard::{Key, NamedKey, PhysicalKey};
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
    spawn: Vec<String>,
}

fn parse() -> Opts {
    let mut o = Opts { gfx: GfxChoice::Auto, headless: false, socket: None, seconds: None, screenshot: None, spawn: vec![] };
    let mut a = std::env::args().skip(1);
    while let Some(x) = a.next() {
        match x.as_str() {
            "--headless" => o.headless = true,
            "--gpu" => o.gfx = GfxChoice::Gpu,
            "--cpu" => o.gfx = GfxChoice::Cpu,
            "--reset-settings" => {}
            "--socket" => o.socket = a.next(),
            "--seconds" => o.seconds = a.next().and_then(|s| s.parse().ok()),
            "--screenshot" => o.screenshot = a.next().map(PathBuf::from),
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
    Command::new(prog).args(args).env("WAYLAND_DISPLAY", &comp.socket_name).env_remove("DISPLAY").spawn().map_err(|e| eprintln!("spawn {prog}: {e}")).ok()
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
    let loaded = Settings::load_checked();
    let settings = loaded.settings;
    let mut comp = Compositor::new(1280, 800, settings, o.socket.as_deref()).unwrap_or_else(|e| {
        eprintln!("glass-session: {e}");
        std::process::exit(1);
    });
    println!("WAYLAND_DISPLAY={}", comp.socket_name);
    if let Some(n) = loaded.notice {
        eprintln!("{n}");
        comp.desktop.notify("Settings reset", "Your old settings file was kept as a backup.");
    }
    if o.headless {
        let mut child = spawn_client(&comp, &o.spawn);
        let mut gpu = if o.gfx == GfxChoice::Cpu { None } else { headless_gpu(o.gfx == GfxChoice::Gpu, (1280, 800)) };
        if gpu.is_none() {
            println!("renderer: CPU");
        }
        let end = Instant::now() + Duration::from_secs_f64(o.seconds.unwrap_or(10.0));
        while Instant::now() < end {
            comp.pump();
            match gpu.as_mut() {
                Some(r) => {
                    if comp.render_scene(1000.0 / 60.0).is_some() {
                        let layers = comp.take_layers();
                        r.render(comp.desktop.wallpaper_image(), &layers, None);
                    }
                }
                None => {
                    comp.render_frame(1000.0 / 60.0);
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        if let Some(p) = &o.screenshot {
            match gpu.as_ref() {
                Some(r) => println!("screenshot {} -> {:?}", p.display(), save_rgba(p, r.read_fb(), r.size())),
                None => println!("screenshot {} -> {:?}", p.display(), comp.canvas.save_png(p)),
            }
        }
        if let Some(c) = child.as_mut() {
            let _ = c.kill();
        }
        return;
    }
    let el = EventLoop::new().expect("event loop (needs a Wayland/X11 display; use --headless otherwise)");
    el.set_control_flow(ControlFlow::Poll);
    let child = spawn_client(&comp, &o.spawn);
    let mut app = App { comp, window: None, gfx: None, last: Instant::now(), ctrl: false, alt: false, logo: false, logo_used: false, shift: false, started: Instant::now(), opts: o, shot_n: 0, child };
    el.run_app(&mut app).expect("run");
}

fn save_rgba(p: &std::path::Path, data: Vec<u8>, (w, h): (u32, u32)) -> Result<(), String> {
    let mut pm = tiny_skia::Pixmap::new(w, h).ok_or("size")?;
    pm.data_mut().copy_from_slice(&data);
    pm.save_png(p).map_err(|e| e.to_string())
}

/// A GPU renderer without a window (headless sessions, tests, screenshots).
fn headless_gpu(software_ok: bool, size: (u32, u32)) -> Option<glass_gpu::Renderer> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let (attempts, chosen) = glass_gpu::open_gpu(&instance, None, software_ok);
    match chosen {
        Some((gpu, _)) => {
            println!("renderer: GPU {}", gpu.describe());
            Some(glass_gpu::Renderer::new(gpu, size))
        }
        None => {
            for a in &attempts {
                println!("  adapter {} [{} / {}]: {}", a.name, a.device_type, a.backend, a.result.as_ref().err().cloned().unwrap_or_default());
            }
            None
        }
    }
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
    ctrl: bool,
    alt: bool,
    logo: bool,
    /// Another key was pressed while Super was held (so releasing Super alone does not open the launcher).
    logo_used: bool,
    shift: bool,
    started: Instant,
    opts: Opts,
    shot_n: u32,
    child: Option<Child>,
}

impl App {
    fn redraw(&mut self, el: &ActiveEventLoop) {
        let Some(win) = self.window.clone() else { return };
        let size = win.inner_size();
        let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else { return };
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32() * 1000.0;
        self.last = now;
        self.comp.resize(size.width, size.height);
        self.comp.pump();
        match self.gfx.as_mut() {
            Some(Gfx::Cpu { surface, .. }) => {
                self.comp.render_frame(dt.min(50.0));
                surface.resize(w, h).ok();
                if let Ok(mut buf) = surface.buffer_mut() {
                    for (dst, px) in buf.iter_mut().zip(self.comp.canvas.pm.data().chunks_exact(4)) {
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
                            renderer.render(self.comp.desktop.wallpaper_image(), &layers, Some((&view, config.format)));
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
        if let Some(s) = self.opts.seconds {
            if self.started.elapsed().as_secs_f64() >= s {
                if let Some(p) = &self.opts.screenshot {
                    match &self.gfx {
                        Some(Gfx::Gpu { renderer, .. }) => println!("screenshot {} -> {:?}", p.display(), save_rgba(p, renderer.read_fb(), renderer.size())),
                        _ => println!("screenshot {} -> {:?}", p.display(), self.comp.canvas.save_png(p)),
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
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Glass Session (nested compositor)").with_inner_size(LogicalSize::new(1280.0, 800.0));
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
        win.request_redraw();
        self.window = Some(win);
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        // clients are polled every loop turn; redraw continuously (the CPU renderer is the pacing limit)
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        std::thread::sleep(Duration::from_millis(4));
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
            WindowEvent::ModifiersChanged(m) => {
                self.ctrl = m.state().control_key();
                let was_alt = self.alt;
                self.alt = m.state().alt_key();
                if was_alt && !self.alt {
                    self.comp.desktop.switcher_commit(); // Alt released: switch to the chosen window
                    self.comp.mark_dirty();
                }
                let was_logo = self.logo;
                self.logo = m.state().super_key();
                if was_logo && !self.logo && !self.logo_used {
                    self.comp.desktop.toggle_launcher(); // tap Super: launcher
                    self.comp.mark_dirty();
                }
                if self.logo && !was_logo {
                    self.logo_used = false;
                }
                self.shift = m.state().shift_key();
            }
            WindowEvent::CursorMoved { position, .. } => self.comp.pointer_move(position.x as f32, position.y as f32),
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => -y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 40.0,
                };
                self.comp.wheel(lines);
            }
            WindowEvent::MouseInput { state, button: MouseButton::Right, .. } => self.comp.pointer_button_right(state == ElementState::Pressed),
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => self.comp.pointer_button(state == ElementState::Pressed),
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                // shell-level keys are never forwarded
                if pressed {
                    if self.logo {
                        self.logo_used = true;
                        let d = &mut self.comp.desktop;
                        match &event.logical_key {
                            Key::Named(NamedKey::ArrowLeft) => return d.key_snap_arrow('l'),
                            Key::Named(NamedKey::ArrowRight) => return d.key_snap_arrow('r'),
                            Key::Named(NamedKey::ArrowUp) => return d.key_snap_arrow('u'),
                            Key::Named(NamedKey::ArrowDown) => return d.key_snap_arrow('d'),
                            Key::Named(NamedKey::Space) => return d.toggle_launcher(),
                            Key::Character(c) if d.super_shortcut(c.as_str()) => return,
                            _ => {}
                        }
                    }
                    match &event.logical_key {
                        Key::Named(NamedKey::AudioVolumeUp) => return self.comp.desktop.key_volume(5),
                        Key::Named(NamedKey::AudioVolumeDown) => return self.comp.desktop.key_volume(-5),
                        Key::Named(NamedKey::AudioVolumeMute) => return self.comp.desktop.key_mute(),
                        Key::Named(NamedKey::BrightnessUp) => return self.comp.desktop.key_brightness(1),
                        Key::Named(NamedKey::BrightnessDown) => return self.comp.desktop.key_brightness(-1),
                        Key::Named(NamedKey::F4) if self.alt => {
                            return self.comp.desktop.key_close_window();
                        }
                        Key::Named(NamedKey::F1) => return self.comp.desktop.toggle_launcher(),
                        Key::Named(NamedKey::F10) if self.alt => return self.comp.desktop.key_toggle_maximize(),
                        Key::Named(NamedKey::F9) if self.alt => return self.comp.desktop.key_minimize_window(),
                        Key::Named(NamedKey::F2) => return self.comp.desktop.key_dock_focus(),
                        Key::Named(NamedKey::F4) => return self.comp.desktop.key_quick_settings(),
                        Key::Named(NamedKey::F3) => return self.comp.desktop.key_cycle_window(),
                        Key::Named(NamedKey::Tab) if self.alt => return self.comp.desktop.key_switcher(!self.shift),
                        Key::Character(c) if self.ctrl && c.as_str().eq_ignore_ascii_case("w") => return self.comp.desktop.key_close_window(),
                        Key::Named(k @ (NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::ArrowUp | NamedKey::ArrowDown)) if self.alt => {
                            let (dx, dy) = match k {
                                NamedKey::ArrowLeft => (-24.0, 0.0),
                                NamedKey::ArrowRight => (24.0, 0.0),
                                NamedKey::ArrowUp => (0.0, -24.0),
                                _ => (0.0, 24.0),
                            };
                            return if self.shift { self.comp.desktop.key_resize_window(dx, dy) } else { self.comp.desktop.key_move_window(dx, dy) };
                        }
                        Key::Named(NamedKey::F12) => {
                            self.shot_n += 1;
                            let p = PathBuf::from(format!("glass-session-{}.png", self.shot_n));
                            match &self.gfx {
                                Some(Gfx::Gpu { renderer, .. }) => println!("screenshot: {} ({:?})", p.display(), save_rgba(&p, renderer.read_fb(), renderer.size())),
                                _ => println!("screenshot: {} ({:?})", p.display(), self.comp.canvas.save_png(&p)),
                            }
                            return;
                        }
                        _ => {}
                    }
                }
                if self.comp.keyboard_goes_to_client() && self.comp.desktop.dock_focus.is_none() {
                    if let (PhysicalKey::Code(_), Some(sc)) = (event.physical_key, event.physical_key.to_scancode()) {
                        self.comp.key(sc, pressed);
                    }
                } else if pressed {
                    let d = &mut self.comp.desktop;
                    match &event.logical_key {
                        Key::Named(NamedKey::Backspace) => d.key_backspace(),
                        Key::Named(NamedKey::Tab) => d.key_tab(),
                        Key::Named(NamedKey::Enter) => d.key_enter(),
                        Key::Named(NamedKey::Escape) => d.key_escape(),
                        Key::Named(NamedKey::ArrowUp) => d.key_up(),
                        Key::Named(NamedKey::ArrowDown) => d.key_down(),
                        Key::Named(NamedKey::ArrowLeft) => d.key_left(),
                        Key::Named(NamedKey::ArrowRight) => d.key_right(),
                        Key::Named(NamedKey::Home) => d.key_home(),
                        Key::Named(NamedKey::End) => d.key_end(),
                        Key::Character(c) if self.ctrl && c.as_str().eq_ignore_ascii_case("s") => d.key_save(),
                        Key::Named(NamedKey::Space) => d.key_text(" "),
                        _ => {
                            if let Some(t) = &event.text {
                                if !t.chars().any(|c| c.is_control()) {
                                    d.key_text(t);
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
