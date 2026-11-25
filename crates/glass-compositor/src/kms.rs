//! Bare-metal session: the glass compositor on DRM/KMS with libseat (logind/seatd) and libinput. No host
//! compositor is needed. Frames are composed by the shell (CPU, or the GPU renderer reading back its framebuffer),
//! written into dumb buffers and flipped on vblank, so presentation is vsynced and the compositor is paced by the
//! display. Fullscreen windows take the direct path (the client's own pixels, nothing composed).
//!
//! This backend needs a real seat: start it from a text console / the display manager, not from inside another
//! graphical session (the other compositor owns the display). `probe` lists connectors without taking the display.
use crate::Compositor;
use smithay::{
    backend::{
        input::{AbsolutePositionEvent, Axis, ButtonState, InputEvent, KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent},
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        session::{libseat::LibSeatSession, Event as SessionEvent, Session},
        udev::{all_gpus, primary_gpu},
    },
    reexports::{
        calloop::{generic::Generic, EventLoop, Interest, Mode as PollMode, PostAction},
        drm::{
            self,
            buffer::DrmFourcc,
            control::{self, connector, crtc, dumbbuffer::DumbMapping, framebuffer, Device as ControlDevice, Mode, ModeTypeFlags, PageFlipFlags},
            Device as DrmDevice,
        },
        input::{AccelProfile, ClickMethod, Device, DeviceCapability, Libinput, ScrollMethod},
        rustix::fs::OFlags,
    },
};
use std::{
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

struct Card(OwnedFd);
impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
impl DrmDevice for Card {}
impl ControlDevice for Card {}

pub struct KmsOpts {
    /// Stop after this many seconds (testing); None = run until logout.
    pub seconds: Option<f64>,
    /// Save the last frame here on exit.
    pub screenshot: Option<PathBuf>,
    /// A program to start (with the compositor's environment) once the display is up.
    pub spawn: Vec<String>,
    /// End the session when the spawned program exits (a login screen handing over to greetd).
    pub exit_with_child: bool,
    /// Preferred mode, e.g. (1920, 1080, Some(60)).
    pub mode: Option<(u32, u32, Option<u32>)>,
}

/// Optional GPU frame source: renders the compositor's scene and returns the finished RGBA frame (or None when idle).
pub type GpuFrame = Box<dyn FnMut(&mut Compositor, f32) -> Option<Vec<u8>>>;

struct Buf {
    fb: framebuffer::Handle,
    map: DumbMapping<'static>,
    pitch: usize,
}

struct Runner {
    comp: Compositor,
    card: Card,
    crtc: crtc::Handle,
    conn: connector::Handle,
    mode: Mode,
    bufs: [Buf; 2],
    front: usize,
    flip_pending: bool,
    active: bool,
    modeset_done: bool,
    session: LibSeatSession,
    libinput: Libinput,
    /// Pointer devices seen so far, so changed settings can be applied to all of them.
    pointers: Vec<Device>,
    applied_input: String,
    ctrl: bool,
    alt: bool,
    quit: bool,
    last_frame: Vec<u8>,
    size: (u32, u32),
}

const ARROW: [&str; 19] = [
    "X           ", "XX          ", "X.X         ", "X..X        ", "X...X       ", "X....X      ", "X.....X     ", "X......X    ", "X.......X   ", "X........X  ", "X.........X ", "X......XXXXX", "X...X..X    ", "X..X X..X   ", "X.X  X..X   ", "XX    X..X  ", "X     X..X  ", "       X..X ", "       XXX  ",
];

/// Apply the mouse / touchpad settings to one libinput device (only the options the device actually has).
fn apply_pointer_settings(d: &mut Device, st: &glass_ui::Settings) {
    let touchpad = d.config_tap_finger_count() > 0;
    let cfg = if touchpad { glass_ui::input::touchpad_cfg(st) } else { glass_ui::input::mouse_cfg(st) };
    if d.config_accel_is_available() {
        let _ = d.config_accel_set_speed(cfg.speed);
        let _ = d.config_accel_set_profile(if cfg.flat { AccelProfile::Flat } else { AccelProfile::Adaptive });
    }
    if d.config_scroll_has_natural_scroll() {
        let _ = d.config_scroll_set_natural_scroll_enabled(cfg.natural_scroll);
    }
    if d.config_left_handed_is_available() {
        let _ = d.config_left_handed_set(cfg.left_handed);
    }
    if touchpad {
        if let Some(t) = cfg.tap {
            let _ = d.config_tap_set_enabled(t);
        }
        if d.config_dwt_is_available() {
            if let Some(w) = cfg.dwt {
                let _ = d.config_dwt_set_enabled(w);
            }
        }
        if let Some(two) = cfg.two_finger {
            let _ = d.config_scroll_set_method(if two { ScrollMethod::TwoFinger } else { ScrollMethod::Edge });
        }
        if let Some(f) = cfg.finger_click {
            let _ = d.config_click_set_method(if f { ClickMethod::Clickfinger } else { ClickMethod::ButtonAreas });
        }
    }
}

impl Runner {
    /// Changed mouse / touchpad settings reach every pointer device straight away.
    fn apply_input_settings(&mut self) {
        let st = &self.comp.desktop.settings;
        let key = format!("{:?}{:?}", glass_ui::input::mouse_cfg(st), glass_ui::input::touchpad_cfg(st));
        if key != self.applied_input {
            let st = self.comp.desktop.settings.clone();
            for d in self.pointers.iter_mut() {
                apply_pointer_settings(d, &st);
            }
            self.applied_input = key;
        }
    }
    /// Switch to another mode of the connected display (asked for in Settings > Displays).
    fn switch_mode(&mut self, w: u32, h: u32, hz: u32) {
        let modes = match self.card.get_connector(self.conn, false) {
            Ok(i) => i.modes().to_vec(),
            Err(e) => {
                self.comp.desktop.notify("Display", &format!("Could not read the display modes: {e}"));
                return;
            }
        };
        let Some(m) = modes.iter().filter(|m| m.size() == (w as u16, h as u16)).min_by_key(|m| (m.vrefresh() as i64 - hz as i64).abs()).copied() else {
            self.comp.desktop.notify("Display", &format!("{w}x{h} is not supported by this display"));
            return;
        };
        let (b0, b1) = match (make_buf(&self.card, w, h), make_buf(&self.card, w, h)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => {
                self.comp.desktop.notify("Display", &format!("Could not switch mode: {e}"));
                return;
            }
        };
        for old in [&self.bufs[0], &self.bufs[1]] {
            let _ = self.card.destroy_framebuffer(old.fb);
        }
        self.bufs = [b0, b1];
        self.mode = m;
        self.size = (w, h);
        self.front = 0;
        self.modeset_done = false; // the next present performs the mode set
        self.flip_pending = false;
        self.last_frame.clear();
        let info = display_info(&self.card, self.conn, &m);
        self.comp.resize(w, h);
        self.comp.set_display(info);
        self.comp.mark_dirty();
        println!("kms: switched to {w}x{h}@{}Hz", m.vrefresh());
    }
    /// Compose into the back buffer and queue a page flip.
    fn present(&mut self, dt: f32, gpu: &mut Option<GpuFrame>) {
        if !self.active || self.flip_pending {
            return;
        }
        let drawn_before = self.comp.frames_drawn;
        let rgba: Option<Vec<u8>> = match gpu {
            Some(g) => g(&mut self.comp, dt),
            None => {
                self.comp.render_frame(dt);
                (self.comp.frames_drawn != drawn_before).then(|| match self.comp.desktop.fullscreen_direct() {
                    Some(pm) => pm.data().to_vec(),
                    None => self.comp.canvas.pm.data().to_vec(),
                })
            }
        };
        let Some(frame) = rgba else {
            if self.modeset_done {
                return;
            }
            // the very first frame must always be shown
            self.last_frame = vec![0; (self.size.0 * self.size.1 * 4) as usize];
            self.flip_frame(None);
            return;
        };
        if self.comp.desktop.screen_wanted() || self.comp.desktop.screencast.is_some() {
            self.comp.desktop.offer_screen_frame(self.size.0 as u32, self.size.1 as u32, &frame);
        }
        self.last_frame = frame;
        let f = std::mem::take(&mut self.last_frame);
        self.flip_frame(Some(&f));
        self.last_frame = f;
    }
    fn flip_frame(&mut self, frame: Option<&[u8]>) {
        let back = 1 - self.front;
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let sc = self.comp.scale();
        let lp = self.comp.pointer_position();
        let pos = (lp.0 * sc, lp.1 * sc);
        let view = self.comp.cursor_view();
        {
            let b = &mut self.bufs[back];
            let pitch = b.pitch;
            let dst: &mut [u8] = b.map.as_mut();
            if let Some(src) = frame {
                for y in 0..h {
                    let (srow, drow) = (&src[y * w * 4..(y + 1) * w * 4], &mut dst[y * pitch..y * pitch + w * 4]);
                    for (d, s) in drow.chunks_exact_mut(4).zip(srow.chunks_exact(4)) {
                        d.copy_from_slice(&[s[2], s[1], s[0], 255]); // RGBA -> XRGB8888 (B, G, R, X)
                    }
                }
            }
            draw_cursor(dst, pitch, w, h, pos, &view, sc);
        }
        let fb = self.bufs[back].fb;
        let res = if !self.modeset_done { self.card.set_crtc(self.crtc, Some(fb), (0, 0), &[self.conn], Some(self.mode)).map(|_| false) } else { self.card.page_flip(self.crtc, fb, PageFlipFlags::EVENT, None).map(|_| true) };
        match res {
            Ok(pending) => {
                self.modeset_done = true;
                self.flip_pending = pending;
                self.front = back;
            }
            Err(e) => eprintln!("kms: presenting failed: {e}"),
        }
    }
    fn input(&mut self, ev: InputEvent<LibinputInputBackend>) {
        let (w, h) = (self.size.0 as f64, self.size.1 as f64);
        match ev {
            InputEvent::DeviceAdded { mut device } => {
                if device.has_capability(DeviceCapability::Pointer) {
                    apply_pointer_settings(&mut device, &self.comp.desktop.settings);
                    self.pointers.push(device);
                }
            }
            InputEvent::DeviceRemoved { device } => {
                self.pointers.retain(|d| d.sysname() != device.sysname());
            }
            InputEvent::Keyboard { event } => {
                let code = event.key_code().raw() - 8; // xkb keycode -> evdev
                let down = event.state() == KeyState::Pressed;
                match code {
                    29 | 97 => self.ctrl = down,
                    56 | 100 => self.alt = down,
                    _ => {}
                }
                // Ctrl+Alt+F1..F12 switch virtual terminals, Ctrl+Alt+Backspace logs out
                if down && self.ctrl && self.alt {
                    let vt = match code {
                        59..=68 => Some(code as i32 - 58),
                        87 => Some(11),
                        88 => Some(12),
                        _ => None,
                    };
                    if let Some(vt) = vt {
                        let _ = self.session.change_vt(vt);
                        return;
                    }
                    if code == 14 {
                        self.quit = true;
                        return;
                    }
                }
                self.comp.key_event(code, down);
            }
            InputEvent::PointerMotion { event } => self.comp.pointer_motion_relative(event.delta_x(), event.delta_y()),
            InputEvent::PointerMotionAbsolute { event } => self.comp.pointer_move(event.x_transformed(w as i32) as f32, event.y_transformed(h as i32) as f32),
            InputEvent::PointerButton { event } => {
                let down = event.state() == ButtonState::Pressed;
                match event.button_code() {
                    0x110 => self.comp.pointer_button(down),
                    0x111 => self.comp.pointer_button_right(down),
                    c => self.comp.pointer_button_code(c, down),
                }
            }
            InputEvent::PointerAxis { event } => {
                let lines = match event.amount_v120(Axis::Vertical) {
                    Some(v) => v / 120.0,
                    None => event.amount(Axis::Vertical).unwrap_or(0.0) / 15.0,
                };
                if lines != 0.0 {
                    self.comp.wheel(lines as f32);
                }
            }
            _ => {}
        }
    }
}

fn draw_cursor(dst: &mut [u8], pitch: usize, w: usize, h: usize, pos: (f32, f32), view: &crate::CursorView, ui_scale: f32) {
    let (px, py) = (pos.0 as i32, pos.1 as i32);
    let mut put = |x: i32, y: i32, r: u8, g: u8, b: u8, a: u8| {
        if x < 0 || y < 0 || x as usize >= w || y as usize >= h || a == 0 {
            return;
        }
        let i = y as usize * pitch + x as usize * 4;
        let inv = 255 - a as u32;
        // premultiplied source over destination
        dst[i] = (b as u32 + dst[i] as u32 * inv / 255).min(255) as u8;
        dst[i + 1] = (g as u32 + dst[i + 1] as u32 * inv / 255).min(255) as u8;
        dst[i + 2] = (r as u32 + dst[i + 2] as u32 * inv / 255).min(255) as u8;
    };
    match view {
        crate::CursorView::Hidden => {}
        crate::CursorView::Image { w: iw, h: ih, rgba, hot, scale } => {
            let (hx, hy) = ((hot.0 as f32 * scale) as i32, (hot.1 as f32 * scale) as i32);
            for y in 0..*ih as i32 {
                for x in 0..*iw as i32 {
                    let s = ((y as u32 * iw + x as u32) * 4) as usize;
                    put(px - hx + x, py - hy + y, rgba[s], rgba[s + 1], rgba[s + 2], rgba[s + 3]);
                }
            }
        }
        crate::CursorView::Default(_) => {
            // the arrow is drawn at the UI scale (whole pixels per sprite pixel)
            let k = ui_scale.round().max(1.0) as i32;
            for (y, row) in ARROW.iter().enumerate() {
                for (x, ch) in row.chars().enumerate() {
                    let c = match ch {
                        'X' => (0, 0, 0),
                        '.' => (255, 255, 255),
                        _ => continue,
                    };
                    for dy in 0..k {
                        for dx in 0..k {
                            put(px + x as i32 * k + dx, py + y as i32 * k + dy, c.0, c.1, c.2, 255);
                        }
                    }
                }
            }
        }
    }
}

/// Pick the connected connector (first), its preferred (or requested) mode and a free CRTC.
fn pick_output(card: &Card, want: Option<(u32, u32, Option<u32>)>) -> Result<(connector::Handle, Mode, crtc::Handle), String> {
    let res = card.resource_handles().map_err(|e| format!("drm resources: {e}"))?;
    for &ch in res.connectors() {
        let Ok(info) = card.get_connector(ch, true) else { continue };
        if info.state() != connector::State::Connected || info.modes().is_empty() {
            continue;
        }
        let mode = want
            .and_then(|(w, h, r)| info.modes().iter().filter(|m| m.size() == (w as u16, h as u16) && r.map(|r| m.vrefresh() == r).unwrap_or(true)).max_by_key(|m| m.vrefresh()).copied())
            .or_else(|| info.modes().iter().find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED)).copied())
            .unwrap_or(info.modes()[0]);
        // the CRTC currently driving it, else any CRTC one of its encoders can use
        let current = info.current_encoder().and_then(|e| card.get_encoder(e).ok()).and_then(|e| e.crtc());
        let crtc = current.or_else(|| {
            info.encoders().iter().filter_map(|&e| card.get_encoder(e).ok()).flat_map(|e| res.filter_crtcs(e.possible_crtcs())).next()
        });
        if let Some(crtc) = crtc {
            return Ok((ch, mode, crtc));
        }
    }
    Err("no connected display with a usable CRTC was found".into())
}

/// Describe the connected display for the shell (name, refresh, physical size from the panel's EDID, all modes).
fn display_info(card: &Card, conn: connector::Handle, mode: &Mode) -> glass_ui::display::DisplayInfo {
    let info = card.get_connector(conn, false).ok();
    let (name, mm, modes) = match &info {
        Some(i) => (format!("{:?}-{}", i.interface(), i.interface_id()), i.size().filter(|(w, h)| *w > 0 && *h > 0), i.modes().iter().map(|m| glass_ui::display::Mode { w: m.size().0 as u32, h: m.size().1 as u32, hz: m.vrefresh() }).collect()),
        None => ("display".into(), None, vec![]),
    };
    glass_ui::display::DisplayInfo { name, width: mode.size().0 as u32, height: mode.size().1 as u32, refresh_mhz: mode.vrefresh() * 1000, mm, modes, host_scale: None }
}

fn make_buf(card: &Card, w: u32, h: u32) -> Result<Buf, String> {
    let db = card.create_dumb_buffer((w, h), DrmFourcc::Xrgb8888, 32).map_err(|e| format!("dumb buffer: {e}"))?;
    let fb = card.add_framebuffer(&db, 24, 32).map_err(|e| format!("framebuffer: {e}"))?;
    let pitch = drm::buffer::Buffer::pitch(&db) as usize;
    let db: &'static mut drm::control::dumbbuffer::DumbBuffer = Box::leak(Box::new(db)); // lives as long as the session
    let map = card.map_dumb_buffer(db).map_err(|e| format!("map: {e}"))?;
    Ok(Buf { fb, map, pitch })
}

/// Read-only look at the display hardware (does not take the display, works from inside another session).
pub fn probe() -> Vec<String> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir("/dev/dri") else {
        return vec!["no /dev/dri: no graphics device".into()];
    };
    let mut cards: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.file_name().map(|n| n.to_string_lossy().starts_with("card")).unwrap_or(false)).collect();
    cards.sort();
    for path in cards {
        match std::fs::OpenOptions::new().read(true).write(true).open(&path) {
            Err(e) => out.push(format!("{}: cannot open ({e})", path.display())),
            Ok(f) => {
                let card = Card(f.into());
                let drv = card.get_driver().map(|d| d.name().to_string_lossy().to_string()).unwrap_or_else(|_| "?".into());
                out.push(format!("{}: driver {drv}", path.display()));
                if let Ok(res) = card.resource_handles() {
                    for &ch in res.connectors() {
                        if let Ok(info) = card.get_connector(ch, false) {
                            let name = format!("{:?}-{}", info.interface(), info.interface_id());
                            let st = format!("{:?}", info.state());
                            let modes = info.modes();
                            let pref = modes.iter().find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED)).or(modes.first());
                            let pm = pref.map(|m| format!("{}x{}@{}Hz", m.size().0, m.size().1, m.vrefresh())).unwrap_or_else(|| "no modes".into());
                            out.push(format!("  {name}: {st}, {} mode(s), preferred {pm}", modes.len()));
                        }
                    }
                    out.push(format!("  {} CRTC(s)", res.crtcs().len()));
                }
            }
        }
    }
    out
}

/// Run the desktop on the display. Returns when the session ends (logout, Ctrl+Alt+Backspace or `seconds`).
pub fn run(opts: KmsOpts, mut comp: Compositor, mut gpu: Option<GpuFrame>) -> Result<(), String> {
    let (mut session, notifier) = LibSeatSession::new().map_err(|e| format!("cannot open a seat session ({e:?}). Start Glass from a text console or the display manager, not inside another desktop; logind or seatd must be running"))?;
    let seat = session.seat();
    let path: PathBuf = primary_gpu(&seat).ok().flatten().or_else(|| all_gpus(&seat).ok().and_then(|v| v.into_iter().next())).ok_or("no GPU found for this seat")?;
    println!("kms: seat {seat}, GPU {}", path.display());
    let fd = session.open(Path::new(&path), OFlags::RDWR | OFlags::CLOEXEC).map_err(|e| format!("cannot open {}: {e:?}", path.display()))?;
    let card = Card(fd);
    let (conn, mode, crtc) = pick_output(&card, opts.mode)?;
    let (mw, mh) = (mode.size().0 as u32, mode.size().1 as u32);
    println!("kms: {mw}x{mh}@{}Hz", mode.vrefresh());
    let info = display_info(&card, conn, &mode);
    println!("kms: display {} {:?} mm, {} modes", info.name, info.mm, info.modes.len());
    let bufs = [make_buf(&card, mw, mh)?, make_buf(&card, mw, mh)?];
    comp.resize(mw, mh);
    comp.set_display(info);
    let mut libinput = Libinput::new_with_udev(LibinputSessionInterface::from(session.clone()));
    libinput.udev_assign_seat(&seat).map_err(|_| "libinput: cannot assign the seat")?;
    let backend = LibinputInputBackend::new(libinput.clone());
    let drm_fd = card.0.try_clone().map_err(|e| format!("dup drm fd: {e}"))?;
    let mut runner = Runner { comp, card, crtc, conn, mode, bufs, front: 0, flip_pending: false, active: session.is_active(), modeset_done: false, session, libinput, pointers: vec![], applied_input: String::new(), ctrl: false, alt: false, quit: false, last_frame: vec![], size: (mw, mh) };
    let mut el: EventLoop<Runner> = EventLoop::try_new().map_err(|e| format!("event loop: {e}"))?;
    let h = el.handle();
    h.insert_source(backend, |ev, _, r: &mut Runner| r.input(ev)).map_err(|e| format!("input source: {e}"))?;
    h.insert_source(notifier, |ev, _, r: &mut Runner| match ev {
        SessionEvent::PauseSession => {
            r.libinput.suspend();
            r.active = false;
        }
        SessionEvent::ActivateSession => {
            let _ = r.libinput.resume();
            r.active = true;
            r.modeset_done = false; // the display must be set up again after a VT switch
            r.flip_pending = false;
            r.comp.mark_dirty();
        }
    })
    .map_err(|e| format!("session source: {e}"))?;
    h.insert_source(Generic::new(drm_fd, Interest::READ, PollMode::Level), |_, fd, r: &mut Runner| {
        let _ = fd;
        if let Ok(events) = r.card.receive_events() {
            for ev in events {
                if let control::Event::PageFlip(_) = ev {
                    r.flip_pending = false;
                }
            }
        }
        Ok(PostAction::Continue)
    })
    .map_err(|e| format!("drm source: {e}"))?;
    // children inherit the compositor's environment; the helper program (if any) starts once the display is up
    let mut child = None;
    let end = opts.seconds.map(|s| Instant::now() + Duration::from_secs_f64(s));
    let mut last = Instant::now();
    let mut spawned = false;
    while !runner.quit && end.map(|e| Instant::now() < e).unwrap_or(true) {
        // wake up on input / vblank; the short timeout also services Wayland clients and Xwayland
        el.dispatch(Some(Duration::from_millis(3)), &mut runner).map_err(|e| format!("loop: {e}"))?;
        runner.comp.pump();
        if runner.comp.quit_requested() {
            break;
        }
        let now = Instant::now();
        let dt = (now - last).as_secs_f32() * 1000.0;
        last = now;
        if let Some((w, h, hz)) = runner.comp.take_mode_request() {
            runner.switch_mode(w, h, hz);
        }
        runner.apply_input_settings();
        runner.present(dt.min(50.0), &mut gpu);
        if !spawned && runner.modeset_done && !opts.spawn.is_empty() {
            spawned = true;
            let mut cmd = std::process::Command::new(&opts.spawn[0]);
            glass_shell::links::apply_env(&mut cmd);
            cmd.args(&opts.spawn[1..]).env("WAYLAND_DISPLAY", &runner.comp.socket_name).env_remove("DISPLAY").envs(runner.comp.x_display().map(|n| ("DISPLAY", format!(":{n}"))));
            child = cmd.spawn().ok();
        }
        if opts.exit_with_child && child.as_mut().is_some_and(|c| c.try_wait().ok().flatten().is_some()) {
            break;
        }
        if runner.comp.take_screenshot_request() {
            let dir = glass_shell::desktop::pictures_dir();
            let _ = std::fs::create_dir_all(&dir);
            let p = dir.join(format!("Glass-{}.png", chrono_stamp()));
            if let Some(mut pm) = tiny_skia::Pixmap::new(runner.size.0, runner.size.1) {
                if runner.last_frame.len() == pm.data().len() {
                    pm.data_mut().copy_from_slice(&runner.last_frame);
                    if pm.save_png(&p).is_ok() {
                        runner.comp.desktop.notify("Screenshot saved", &p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                        println!("kms: screenshot {}", p.display());
                    }
                }
            }
        }
    }
    if let Some(p) = &opts.screenshot {
        if let Some(mut pm) = tiny_skia::Pixmap::new(runner.size.0, runner.size.1) {
            if runner.last_frame.len() == pm.data().len() {
                pm.data_mut().copy_from_slice(&runner.last_frame);
                println!("kms: screenshot {} -> {:?}", p.display(), pm.save_png(p));
            }
        }
    }
    if let Some(mut c) = child {
        let _ = c.kill();
    }
    Ok(())
}

fn chrono_stamp() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{t}")
}
