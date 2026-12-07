//! Bare-metal session: the glass compositor on DRM/KMS with libseat (logind/seatd) and libinput. No host
//! compositor is needed. Frames are composed by the shell (CPU, or the GPU renderer reading back its framebuffer),
//! written into dumb buffers and flipped on vblank, so presentation is vsynced and the compositor is paced by the
//! display. Fullscreen windows take the direct path (the client's own pixels, nothing composed).
//!
//! This backend needs a real seat: start it from a text console / the display manager, not from inside another
//! graphical session (the other compositor owns the display). `probe` lists connectors without taking the display.
use crate::pointer::Ev;
use crate::Compositor;
use glass_ui::input::PointerCfg;
use smithay::{
    backend::{
        input::{AbsolutePositionEvent, Axis, ButtonState, GestureBeginEvent, GestureEndEvent, GestureSwipeUpdateEvent, InputEvent, KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent, Switch, SwitchState, SwitchToggleEvent},
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        session::{libseat::LibSeatSession, Event as SessionEvent, Session},
        udev::{all_gpus, primary_gpu, UdevBackend, UdevEvent},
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

/// Optional frame source: renders the compositor's scene and returns the finished RGBA frame (or None when idle).
pub type GpuFrame = Box<dyn FnMut(&mut Compositor, f32) -> Option<Vec<u8>>>;

struct Buf {
    fb: framebuffer::Handle,
    map: DumbMapping<'static>,
    pitch: usize,
    /// The dumb buffer `map` points into; freed by `free_buf`.
    db: *mut drm::control::dumbbuffer::DumbBuffer,
}

/// Keyboard and pointer events from libinput, shared by both display backends.
#[derive(Default)]
pub(crate) struct Input {
    /// Pointer devices seen so far, so changed settings can be applied to all of them.
    pointers: Vec<Device>,
    applied: String,
    ctrl: bool,
    alt: bool,
    /// A swipe in progress: fingers, and how far it has gone.
    swipe: Option<(u32, f64, f64)>,
}

impl Input {
    /// Changed mouse / touchpad settings reach every pointer device straight away.
    pub(crate) fn apply_settings(&mut self, comp: &Compositor) {
        let st = &comp.desktop.settings;
        let (mouse, pad) = (glass_ui::input::mouse_cfg(st), glass_ui::input::touchpad_cfg(st));
        let key = format!("{mouse:?}{pad:?}");
        if key != self.applied {
            for d in self.pointers.iter_mut() {
                apply_pointer_settings(d, &mouse, &pad);
            }
            self.applied = key;
        }
    }
    /// Pass one event on. `size`: the whole picture in pixels (absolute devices cover it). True: log out.
    pub(crate) fn handle(&mut self, comp: &mut Compositor, session: &mut LibSeatSession, ev: InputEvent<LibinputInputBackend>, size: (u32, u32)) -> bool {
        match ev {
            InputEvent::DeviceAdded { mut device } => {
                if device.has_capability(DeviceCapability::Pointer) {
                    let st = &comp.desktop.settings;
                    apply_pointer_settings(&mut device, &glass_ui::input::mouse_cfg(st), &glass_ui::input::touchpad_cfg(st));
                    self.pointers.push(device);
                }
                false
            }
            InputEvent::DeviceRemoved { device } => {
                self.pointers.retain(|d| d.sysname() != device.sysname());
                false
            }
            ev => convert(&ev).is_some_and(|ev| self.apply(comp, session, ev, size)),
        }
    }
    /// Do what one event says. True: log out.
    pub(crate) fn apply(&mut self, comp: &mut Compositor, session: &mut LibSeatSession, ev: Ev, size: (u32, u32)) -> bool {
        match ev {
            Ev::Key { code, down } => {
                match code {
                    29 | 97 => self.ctrl = down,
                    56 | 100 => self.alt = down,
                    _ => {}
                }
                // Ctrl+Alt+F1..F12 switch virtual terminals (logging out is an ordinary shortcut)
                if down && self.ctrl && self.alt {
                    let vt = match code {
                        59..=68 => Some(code as i32 - 58),
                        87 => Some(11),
                        88 => Some(12),
                        _ => None,
                    };
                    if let Some(vt) = vt {
                        let _ = session.change_vt(vt);
                        return false;
                    }
                }
                comp.key_event(code, down);
            }
            Ev::Motion { dx, dy } => comp.pointer_motion_relative(dx, dy),
            Ev::Position { x, y } => comp.pointer_move((x * size.0 as f64) as f32, (y * size.1 as f64) as f32),
            Ev::Lid(closed) => {
                comp.desktop.set_lid(closed);
                comp.mark_dirty();
            }
            Ev::Button { code, down } => {
                if std::env::var("GLASS_DEBUG_INPUT").is_ok() {
                    let p = comp.pointer_position();
                    println!("kms: button {code:#x} {} at {:.0},{:.0}", if down { "down" } else { "up" }, p.0, p.1);
                }
                match code {
                    0x110 => comp.pointer_button(down),
                    0x111 => comp.pointer_button_right(down),
                    c => comp.pointer_button_code(c, down),
                }
            }
            Ev::Scroll(lines) => comp.wheel(lines as f32),
            Ev::SwipeBegin(fingers) => self.swipe = Some((fingers, 0.0, 0.0)),
            Ev::SwipeBy { dx, dy } => {
                if let Some(s) = self.swipe.as_mut() {
                    (s.1, s.2) = (s.1 + dx, s.2 + dy);
                }
            }
            Ev::SwipeEnd(cancelled) => {
                if let Some((fingers, dx, dy)) = self.swipe.take().filter(|_| !cancelled) {
                    comp.swipe(fingers, dx, dy);
                }
            }
        }
        false
    }
}

/// What a libinput event means (None: nothing the desktop acts on).
pub(crate) fn convert(ev: &InputEvent<LibinputInputBackend>) -> Option<Ev> {
    Some(match ev {
        InputEvent::Keyboard { event } => Ev::Key { code: event.key_code().raw() - 8, down: event.state() == KeyState::Pressed }, // xkb keycode -> evdev
        InputEvent::PointerMotion { event } => Ev::Motion { dx: event.delta_x(), dy: event.delta_y() },
        InputEvent::PointerMotionAbsolute { event } => Ev::Position { x: event.x_transformed(1 << 16) / 65536.0, y: event.y_transformed(1 << 16) / 65536.0 },
        InputEvent::SwitchToggle { event } => {
            if SwitchToggleEvent::switch(event) != Some(Switch::Lid) {
                return None;
            }
            Ev::Lid(SwitchToggleEvent::state(event) == SwitchState::On)
        }
        InputEvent::PointerButton { event } => Ev::Button { code: event.button_code(), down: event.state() == ButtonState::Pressed },
        InputEvent::PointerAxis { event } => {
            let lines = match event.amount_v120(Axis::Vertical) {
                Some(v) => v / 120.0,
                None => event.amount(Axis::Vertical).unwrap_or(0.0) / 15.0,
            };
            if lines == 0.0 {
                return None;
            }
            Ev::Scroll(lines)
        }
        InputEvent::GestureSwipeBegin { event } => Ev::SwipeBegin(event.fingers()),
        InputEvent::GestureSwipeUpdate { event } => Ev::SwipeBy { dx: event.delta_x(), dy: event.delta_y() },
        InputEvent::GestureSwipeEnd { event } => Ev::SwipeEnd(event.cancelled()),
        _ => return None,
    })
}

struct Runner {
    comp: Compositor,
    card: Card,
    crtc: crtc::Handle,
    conn: connector::Handle,
    /// The screen is powered off.
    dark: bool,
    mode: Mode,
    bufs: [Buf; 2],
    front: usize,
    flip_pending: bool,
    active: bool,
    modeset_done: bool,
    session: LibSeatSession,
    libinput: Libinput,
    keys: Input,
    quit: bool,
    last_frame: Vec<u8>,
    size: (u32, u32),
    /// The display's preferred size when last looked at: a change means the screen itself changed (a resized VM window,
    /// another monitor), and the desktop follows it.
    preferred: (u16, u16),
    hotplug: Option<Instant>,
    cursor: Option<HwCursor>,
    stats: Stats,
    /// A frame drawn while the previous one was still waiting for the display; shown as soon as it is free.
    queued: Option<Vec<u8>>,
}

/// Frame timing, written to the session log every few seconds while frames are being drawn.
#[derive(Default)]
struct Stats {
    since: Option<Instant>,
    frames: u32,
    render: Duration,
    present: Duration,
    worst: Duration,
}
impl Stats {
    fn add(&mut self, render: Duration, present: Duration) {
        let since = *self.since.get_or_insert_with(Instant::now);
        self.frames += 1;
        self.render += render;
        self.present += present;
        self.worst = self.worst.max(render + present);
        if since.elapsed() >= Duration::from_secs(5) {
            let n = self.frames as f32;
            println!("kms: {} frames in {:.1}s: draw {:.1} ms, show {:.1} ms on average, worst {:.1} ms", self.frames, since.elapsed().as_secs_f32(), self.render.as_secs_f32() * 1000.0 / n, self.present.as_secs_f32() * 1000.0 / n, self.worst.as_secs_f32() * 1000.0);
            *self = Stats::default();
        }
    }
}

/// The display's own cursor plane: the pointer moves without redrawing the desktop (in a VM it follows the host's mouse).
const CURSOR_SIZE: u32 = 64;
struct HwCursor {
    buf: drm::control::dumbbuffer::DumbBuffer,
    /// What the plane currently shows, and where its hotspot is.
    key: Option<u64>,
    hot: (i32, i32),
    at: (i32, i32),
    /// False while the current image cannot go on the plane (too large): it is drawn into the frame instead.
    active: bool,
}

const ARROW: [&str; 19] = [
    "X           ", "XX          ", "X.X         ", "X..X        ", "X...X       ", "X....X      ", "X.....X     ", "X......X    ", "X.......X   ", "X........X  ", "X.........X ", "X......XXXXX", "X...X..X    ", "X..X X..X   ", "X.X  X..X   ", "XX    X..X  ", "X     X..X  ", "       X..X ", "       XXX  ",
];

/// Apply the mouse / touchpad settings to one libinput device (only the options the device actually has).
pub(crate) fn apply_pointer_settings(d: &mut Device, mouse: &PointerCfg, pad: &PointerCfg) {
    let touchpad = d.config_tap_finger_count() > 0;
    let cfg = if touchpad { pad } else { mouse };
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
        self.set_mode(m);
    }
    /// The display reported a change: follow its new preferred size.
    fn follow_display(&mut self) {
        let Ok(info) = self.card.get_connector(self.conn, true) else { return };
        if info.state() != connector::State::Connected {
            return;
        }
        let Some(m) = preferred_mode(info.modes()) else { return };
        println!("kms: display changed, preferred mode {}x{}", m.size().0, m.size().1);
        if m.size() != self.preferred {
            self.preferred = m.size();
            if m.size() != self.mode.size() {
                self.set_mode(m);
            }
        }
    }
    fn set_mode(&mut self, m: Mode) {
        let (w, h) = (m.size().0 as u32, m.size().1 as u32);
        let (b0, b1) = match (make_buf(&self.card, w, h), make_buf(&self.card, w, h)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => {
                self.comp.desktop.notify("Display", &format!("Could not switch mode: {e}"));
                return;
            }
        };
        for old in std::mem::replace(&mut self.bufs, [b0, b1]) {
            free_buf(&self.card, old);
        }
        self.mode = m;
        self.size = (w, h);
        self.front = 0;
        self.modeset_done = false; // the next present performs the mode set
        if let Some(c) = self.cursor.as_mut() {
            c.key = None;
        }
        self.flip_pending = false;
        self.queued = None;
        self.last_frame.clear();
        let info = display_info(&self.card, self.conn, &m);
        self.comp.resize(w, h);
        self.comp.set_display(info);
        self.comp.mark_dirty();
        println!("kms: switched to {w}x{h}@{}Hz", m.vrefresh());
    }
    /// Show the waiting frame, then draw the next one. Drawing may run while a page flip is pending (one frame ahead), so a
    /// frame that takes a little longer than a refresh does not halve the frame rate.
    fn present(&mut self, dt: &mut f32, gpu: &mut Option<GpuFrame>) {
        if !self.active {
            return;
        }
        let off = self.comp.desktop.screen_off();
        if off != self.dark && !self.flip_pending {
            set_dpms(&self.card, self.conn, !off);
            self.dark = off;
            self.comp.mark_dirty();
        }
        if self.dark {
            // the desktop's clocks go on (sleep is timed from here); nothing is sent to the screen
            self.comp.render_frame(std::mem::take(dt).min(50.0));
            return;
        }
        if !self.flip_pending {
            if let Some(f) = self.queued.take() {
                self.show(f);
            }
        }
        if self.queued.is_some() || (self.flip_pending && !self.modeset_done) {
            return;
        }
        // the time since the last drawn frame drives animations
        let dt = std::mem::take(dt).min(50.0);
        let drawn_before = self.comp.frames_drawn;
        let started = Instant::now();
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
        let drawn = started.elapsed();
        self.comp.times.add(crate::times::Phase::Shell, drawn);
        self.comp.pointer_shown();
        self.comp.roll_times();
        if self.flip_pending {
            self.queued = Some(frame);
            self.stats.add(drawn, Duration::ZERO);
        } else {
            self.show(frame);
            self.stats.add(drawn, started.elapsed() - drawn);
        }
    }
    fn show(&mut self, frame: Vec<u8>) {
        self.flip_frame(Some(&frame));
        self.last_frame = frame;
    }
    /// Put the pointer image on the cursor plane and move it to the pointer. Falls back to drawing it into the frame.
    fn update_cursor(&mut self) {
        let Some(mut c) = self.cursor.take() else { return };
        let sc = self.comp.scale();
        let view = self.comp.cursor_view();
        let key = cursor_key(&view, sc);
        let lp = self.comp.pointer_position();
        let pos = ((lp.0 * sc) as i32, (lp.1 * sc) as i32);
        if c.key != Some(key) {
            let (size, hot) = cursor_extent(&view, sc);
            let was = c.active;
            c.active = size.0 <= CURSOR_SIZE && size.1 <= CURSOR_SIZE;
            c.hot = hot;
            let shown = c.active && {
                match self.card.map_dumb_buffer(&mut c.buf) {
                    Ok(mut map) => {
                        let dst: &mut [u8] = map.as_mut();
                        dst.fill(0);
                        let pitch = dst.len() / CURSOR_SIZE as usize;
                        draw_cursor(dst, pitch, CURSOR_SIZE as usize, CURSOR_SIZE as usize, (hot.0 as f32, hot.1 as f32), &view, sc);
                        true
                    }
                    Err(_) => false,
                }
            };
            #[allow(deprecated)]
            let r = if shown && !matches!(view, crate::CursorView::Hidden) { self.card.set_cursor2(self.crtc, Some(&c.buf), hot) } else { self.card.set_cursor2(self.crtc, None::<&drm::control::dumbbuffer::DumbBuffer>, (0, 0)) };
            if let Err(e) = r {
                eprintln!("kms: no hardware cursor ({e}); drawing it in software");
                self.comp.hw_cursor = false;
                self.comp.mark_dirty();
                return;
            }
            c.active = shown;
            c.key = Some(key);
            c.at = (i32::MIN, 0);
            if was != c.active {
                self.comp.mark_dirty(); // the software cursor has to appear or disappear in the frame
            }
        }
        let at = (pos.0 - c.hot.0, pos.1 - c.hot.1);
        if c.active && c.at != at {
            #[allow(deprecated)]
            if self.card.move_cursor(self.crtc, at).is_ok() {
                c.at = at;
            }
        }
        self.comp.hw_cursor = c.active;
        self.cursor = Some(c);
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
            if !self.cursor.as_ref().is_some_and(|c| c.active) {
                draw_cursor(dst, pitch, w, h, pos, &view, sc);
            }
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
        let size = self.size;
        if self.keys.handle(&mut self.comp, &mut self.session, ev, size) {
            self.quit = true;
        }
    }
}

/// Power a screen on or off (the connector's DPMS property).
pub(crate) fn set_dpms<D: smithay::reexports::drm::control::Device>(device: &D, connector: connector::Handle, on: bool) {
    let Ok(props) = device.get_properties(connector) else { return };
    let (handles, _) = props.as_props_and_values();
    for &h in handles {
        if device.get_property(h).is_ok_and(|p| p.name().to_bytes() == b"DPMS") {
            if let Err(e) = device.set_property(connector, h, if on { 0 } else { 3 }) {
                eprintln!("kms: cannot turn the screen {}: {e}", if on { "on" } else { "off" });
            }
        }
    }
}

/// Changes when the pointer picture does.
pub(crate) fn cursor_key(view: &crate::CursorView, ui_scale: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ui_scale.to_bits().hash(&mut h);
    match view {
        crate::CursorView::Hidden => 0u8.hash(&mut h),
        crate::CursorView::Default(n) => (1u8, n).hash(&mut h),
        crate::CursorView::Image { w, h: ih, rgba, hot, scale } => (2u8, w, ih, rgba, hot, scale.to_bits()).hash(&mut h),
    }
    h.finish()
}
/// The pointer picture's size and hotspot in screen pixels.
pub(crate) fn cursor_extent(view: &crate::CursorView, ui_scale: f32) -> ((u32, u32), (i32, i32)) {
    match view {
        crate::CursorView::Image { w, h, hot, scale, .. } => ((*w, *h), ((hot.0 as f32 * scale) as i32, (hot.1 as f32 * scale) as i32)),
        _ => {
            let k = ui_scale.round().max(1.0) as u32;
            ((ARROW[0].len() as u32 * k, ARROW.len() as u32 * k), (0, 0))
        }
    }
}

pub(crate) fn draw_cursor(dst: &mut [u8], pitch: usize, w: usize, h: usize, pos: (f32, f32), view: &crate::CursorView, ui_scale: f32) {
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
        // alpha, for the cursor plane (unused by the opaque screen buffers)
        dst[i + 3] = (a as u32 + dst[i + 3] as u32 * inv / 255).min(255) as u8;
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
    let db = Box::into_raw(Box::new(db));
    // SAFETY: `db` stays allocated until `free_buf`, which drops the mapping first
    let map = card.map_dumb_buffer(unsafe { &mut *db }).map_err(|e| format!("map: {e}"))?;
    Ok(Buf { fb, map, pitch, db })
}
fn free_buf(card: &Card, b: Buf) {
    let Buf { fb, map, db, .. } = b;
    drop(map);
    let _ = card.destroy_framebuffer(fb);
    // SAFETY: made by `Box::into_raw` in `make_buf`; the only borrow (the mapping) is gone
    let db = unsafe { Box::from_raw(db) };
    let _ = card.destroy_dumb_buffer(*db);
}
/// The mode a display asks for (its first one when none is marked).
pub(crate) fn preferred_mode(modes: &[Mode]) -> Option<Mode> {
    modes.iter().find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED)).or(modes.first()).copied()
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
    let (mut session, notifier) = LibSeatSession::new().map_err(|e| format!("cannot open a seat session ({e:?}). Start Nacre from a text console or the display manager, not inside another desktop; logind or seatd must be running"))?;
    let seat = session.seat();
    let path: PathBuf = primary_gpu(&seat).ok().flatten().or_else(|| all_gpus(&seat).ok().and_then(|v| v.into_iter().next())).ok_or("no GPU found for this seat")?;
    println!("kms: seat {seat}, GPU {}", path.display());
    let fd = session.open(Path::new(&path), OFlags::RDWR | OFlags::CLOEXEC).map_err(|e| format!("cannot open {}: {e:?}", path.display()))?;
    let card = Card(fd);
    let (conn, mode, crtc) = pick_output(&card, opts.mode)?;
    let preferred = card.get_connector(conn, false).ok().and_then(|i| preferred_mode(i.modes())).unwrap_or(mode).size();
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
    comp.be_heard();
    let mut runner = Runner { dark: false, comp, card, crtc, conn, mode, bufs, front: 0, flip_pending: false, active: session.is_active(), modeset_done: false, session, libinput, keys: Input::default(), quit: false, last_frame: vec![], size: (mw, mh), preferred, hotplug: None, cursor: None, stats: Stats::default(), queued: None };
    if std::env::var("GLASS_NO_HW_CURSOR").is_err() {
        match runner.card.create_dumb_buffer((CURSOR_SIZE, CURSOR_SIZE), DrmFourcc::Argb8888, 32) {
            Ok(buf) => runner.cursor = Some(HwCursor { buf, key: None, hot: (0, 0), at: (i32::MIN, 0), active: false }),
            Err(e) => eprintln!("kms: no hardware cursor ({e})"),
        }
    }
    let name = runner.comp.desktop.display.name.clone();
    if let Some((w, h, hz)) = runner.comp.desktop.settings.monitors.iter().find(|m| m.name == name).and_then(|m| m.mode) {
        if opts.mode.is_none() && (w, h, hz) != (runner.size.0, runner.size.1, runner.mode.vrefresh()) {
            runner.switch_mode(w, h, hz);
        }
    }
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
            if let Some(c) = r.cursor.as_mut() {
                c.key = None;
            }
            r.flip_pending = false;
            r.queued = None;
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
    // the screen changed (a VM window was resized, a cable was plugged): look again shortly after the last such event
    match UdevBackend::new(&seat) {
        Ok(udev) => {
            h.insert_source(udev, |ev, _, r: &mut Runner| {
                if let UdevEvent::Changed { .. } = ev {
                    r.hotplug = Some(Instant::now());
                }
            })
            .map_err(|e| format!("udev source: {e}"))?;
        }
        Err(e) => eprintln!("kms: cannot watch for display changes ({e}); the screen size is fixed for this session"),
    }
    // children inherit the compositor's environment; the helper program (if any) starts once the display is up
    // an idle desktop sleeps until a client or a helper has something to say
    for fd in runner.comp.wake_fds() {
        let _ = h.insert_source(Generic::new(fd, Interest::READ, PollMode::Level), |_, _, _| Ok(smithay::reexports::calloop::PostAction::Continue));
    }
    let mut child = None;
    let end = opts.seconds.map(|s| Instant::now() + Duration::from_secs_f64(s));
    let mut last = Instant::now();
    let mut since_draw = 0.0f32;
    // the night light colours last given to the screen, and the mode they went with
    let mut tinted: Option<(Option<[f32; 3]>, (u16, u16))> = None;
    let mut spawned = false;
    while !runner.quit && end.map(|e| Instant::now() < e).unwrap_or(true) {
        // wake up on input / vblank; the short timeout also services Wayland clients and Xwayland
        el.dispatch(Some(runner.comp.sleep_for(false)), &mut runner).map_err(|e| format!("loop: {e}"))?;
        runner.comp.note_turn();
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
        if runner.active && runner.hotplug.is_some_and(|t| t.elapsed() > Duration::from_millis(200)) {
            runner.hotplug = None;
            runner.follow_display();
        }
        runner.keys.apply_settings(&runner.comp);
        if !runner.active || !runner.modeset_done {
            // set again once the screen is ours and set up
            tinted = tinted.map(|(f, _)| (f, (0, 0)));
        } else {
            let want = runner.comp.desktop.night_now();
            let now = (want, runner.mode.size());
            if (want.is_some() || tinted.is_some_and(|t| t.0.is_some())) && tinted != Some(now) {
                runner.comp.set_screen_tint(&runner.card, &[runner.crtc], want);
                tinted = Some(now);
            }
        }
        since_draw += dt;
        runner.present(&mut since_draw, &mut gpu);
        if runner.active && runner.modeset_done {
            runner.update_cursor();
        }
        if !spawned && runner.modeset_done && !opts.spawn.is_empty() {
            spawned = true;
            let mut cmd = std::process::Command::new(&opts.spawn[0]);
            glass_shell::links::apply_env(&mut cmd);
            // (this backend draws on the processor: the program can spare it work)
            cmd.env("GLASS_RENDERER", "cpu");
            cmd.args(&opts.spawn[1..]).env("WAYLAND_DISPLAY", &runner.comp.socket_name).env_remove("DISPLAY").envs(runner.comp.x_display().map(|n| ("DISPLAY", format!(":{n}"))));
            child = cmd.spawn().ok();
        }
        if opts.exit_with_child && child.as_mut().is_some_and(|c| c.try_wait().ok().flatten().is_some()) {
            break;
        }
        if let Some(kind) = runner.comp.take_screenshot_request() {
            let (w, h) = runner.size;
            let frame = runner.last_frame.clone();
            runner.comp.deliver_shot(kind, w, h, &frame);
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
    if tinted.is_some_and(|t| t.0.is_some()) {
        runner.comp.set_screen_tint(&runner.card, &[runner.crtc], None);
    }
    if let Some(mut c) = child {
        let _ = c.kill();
    }
    Ok(())
}

pub(crate) fn chrono_stamp() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{t}")
}
