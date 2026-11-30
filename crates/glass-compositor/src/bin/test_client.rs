//! A minimal external Wayland client used to verify the compositor end to end.
//! Paints a known pattern (left half red, right half blue, green 24x24 square top-left) with wl_shm and
//! prints one line per protocol event it receives, so tests can check what actually reached a client.
use memmap2::MmapMut;
use std::fs::OpenOptions;
use std::os::fd::AsFd;
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm::{self, WlShm}, wl_shm_pool::WlShmPool,
        wl_surface::WlSurface,
    },
    Connection, Dispatch, QueueHandle, WEnum,
};
use wayland_client::protocol::{wl_subcompositor::WlSubcompositor, wl_subsurface::WlSubsurface};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, wp_fractional_scale_v1::{self, WpFractionalScaleV1}},
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
    idle_inhibit::zv1::client::{zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1},
    pointer_constraints::zv1::client::{zwp_locked_pointer_v1, zwp_pointer_constraints_v1::{self, ZwpPointerConstraintsV1}},
    relative_pointer::zv1::client::{zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1, zwp_relative_pointer_v1},
};
use wayland_protocols::xdg::decoration::zv1::client::{zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, zxdg_toplevel_decoration_v1::{self, ZxdgToplevelDecorationV1}};
use wayland_protocols::xdg::shell::client::{xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base};

/// What this client does besides painting its pattern (flags on the command line).
#[derive(Default, Clone)]
struct Mode {
    fullscreen: bool,
    popup: bool,
    subsurface: bool,
    lock: bool,
    inhibit: bool,
    /// Client-side shadow margin: a bigger buffer with a transparent 20 px border and an xdg window geometry.
    shadow: bool,
    /// Honour the output scale like a HiDPI-aware app: draw scale x bigger and set the buffer scale.
    hidpi: bool,
    /// Do not negotiate decorations: the app draws its own (like GTK apps such as Firefox).
    csd: bool,
    /// Negotiate, but ask for client-side decorations on purpose.
    want_client_side: bool,
    /// Draw at the scale the compositor prefers, shown through a viewport (what winit, GTK and Qt do).
    fractional: bool,
}

struct App {
    running: bool,
    shm: WlShm,
    surface: WlSurface,
    size: (i32, i32),
    drawn: Option<(i32, i32)>,
    counter: u32,
    last_ptr: (f64, f64),
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    mode: Mode,
    compositor: WlCompositor,
    wm: xdg_wm_base::XdgWmBase,
    xs: xdg_surface::XdgSurface,
    subcompositor: Option<WlSubcompositor>,
    popup_surface: Option<WlSurface>,
    popup_drawn: bool,
    extras_started: bool,
    constraints: Option<ZwpPointerConstraintsV1>,
    relative: Option<ZwpRelativePointerManagerV1>,
    keep: Vec<Box<dyn std::any::Any>>,
    out_scale: i32,
    /// The preferred fractional scale, and the viewport that gives the buffer its logical size.
    preferred: f64,
    viewport: Option<WpViewport>,
}

fn say(s: String) {
    println!("{s}");
}

impl App {
    fn draw(&mut self, qh: &QueueHandle<App>) {
        let (cw, ch) = self.size;
        let bs = if self.mode.hidpi { self.out_scale.max(1) } else { 1 };
        let m = if self.mode.shadow { 20 } else { 0 };
        let fs = if self.viewport.is_some() { self.preferred } else { 1.0 };
        let (w, h) = (((cw + 2 * m) as f64 * fs).round() as i32 * bs, ((ch + 2 * m) as f64 * fs).round() as i32 * bs);
        let stride = w * 4;
        let size = (stride * h) as u64;
        self.counter += 1;
        let path = format!("/dev/shm/glass-tc-{}-{}", std::process::id(), self.counter);
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(&path).expect("shm file");
        let _ = std::fs::remove_file(&path);
        file.set_len(size).unwrap();
        let mut map = unsafe { MmapMut::map_mut(&file).unwrap() };
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let logical = |v: i32| (v as f64 / fs) as i32 / bs;
                let (x, y, w2, h2) = (logical(x), logical(y), cw + 2 * m, ch + 2 * m);
                if x < m || y < m || x >= w2 - m || y >= h2 - m {
                    map[i..i + 4].copy_from_slice(&[0, 0, 0, 0]); // the shadow margin
                    continue;
                }
                let (px, py) = (x - m, y - m);
                let (r, g, b) = if px < 24 && py < 24 {
                    (40, 220, 80)
                } else if px < cw / 2 {
                    (220, 40, 40)
                } else {
                    (40, 80, 220)
                };
                map[i..i + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
        let pool = self.shm.create_pool(file.as_fd(), size as i32, qh, ());
        let buffer = pool.create_buffer(0, w, h, stride, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        if self.mode.shadow {
            self.xs.set_window_geometry(m, m, cw, ch);
        }
        if bs > 1 {
            self.surface.set_buffer_scale(bs);
        }
        if let Some(v) = &self.viewport {
            v.set_destination(cw + 2 * m, ch + 2 * m);
        }
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w, h);
        self.surface.commit();
        self.drawn = Some((cw, ch));
        if self.viewport.is_some() {
            say(format!("BUFFER {w} {h} at {fs}"));
        }
        say(format!("DRAWN {cw} {ch} scale {bs}"));
        self.start_extras(qh);
    }
    fn solid(&self, w: i32, h: i32, bgra: [u8; 4], qh: &QueueHandle<App>) -> WlBuffer {
        let stride = w * 4;
        let size = (stride * h) as u64;
        let path = format!("/dev/shm/glass-tc-x-{}-{}", std::process::id(), w * 1000 + h);
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).expect("shm file");
        let _ = std::fs::remove_file(&path);
        file.set_len(size).unwrap();
        let mut map = unsafe { MmapMut::map_mut(&file).unwrap() };
        for px in map.chunks_exact_mut(4) {
            px.copy_from_slice(&bgra);
        }
        let pool = self.shm.create_pool(file.as_fd(), size as i32, qh, ());
        let b = pool.create_buffer(0, w, h, stride, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        b
    }
    /// Popup / subsurface / pointer lock / idle inhibitor, once the main window has content.
    fn start_extras(&mut self, qh: &QueueHandle<App>) {
        if self.extras_started {
            return;
        }
        self.extras_started = true;
        if self.mode.subsurface {
            if let Some(sc) = &self.subcompositor {
                let sub = self.compositor.create_surface(qh, ());
                let ss: WlSubsurface = sc.get_subsurface(&sub, &self.surface, qh, ());
                ss.set_position(220, 120);
                ss.set_desync();
                let b = self.solid(50, 50, [200, 0, 200, 255], qh); // magenta (BGRA)
                sub.attach(Some(&b), 0, 0);
                sub.damage_buffer(0, 0, 50, 50);
                sub.commit();
                self.surface.commit(); // parent commit applies cached subsurface state
                say("SUB_DRAWN".into());
                self.keep.push(Box::new((sub, ss)));
            }
        }
        if self.mode.popup {
            let pos = self.wm.create_positioner(qh, ());
            pos.set_size(120, 80);
            pos.set_anchor_rect(50, 50, 1, 1);
            pos.set_anchor(xdg_positioner::Anchor::TopLeft);
            pos.set_gravity(xdg_positioner::Gravity::BottomRight);
            let psurf = self.compositor.create_surface(qh, ());
            let pxs = self.wm.get_xdg_surface(&psurf, qh, ());
            let popup = pxs.get_popup(Some(&self.xs), &pos, qh, ());
            psurf.commit();
            say("POPUP_REQUESTED".into());
            self.popup_surface = Some(psurf);
            self.keep.push(Box::new((pos, pxs, popup)));
        }
        if self.mode.lock {
            if let (Some(c), Some(ptr)) = (&self.constraints, &self.pointer) {
                let l = c.lock_pointer(&self.surface, ptr, None, zwp_pointer_constraints_v1::Lifetime::Persistent, qh, ());
                self.keep.push(Box::new(l));
                say("LOCK_REQUESTED".into());
            }
            if let (Some(r), Some(ptr)) = (&self.relative, &self.pointer) {
                let rp = r.get_relative_pointer(ptr, qh, ());
                self.keep.push(Box::new(rp));
            }
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for App {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(App: ignore WlCompositor);
delegate_noop!(App: ignore WlShm);
delegate_noop!(App: ignore WlShmPool);
delegate_noop!(App: ignore WlBuffer);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore WlSubcompositor);
delegate_noop!(App: ignore WlSubsurface);
delegate_noop!(App: ignore xdg_positioner::XdgPositioner);
delegate_noop!(App: ignore ZwpPointerConstraintsV1);
delegate_noop!(App: ignore ZwpRelativePointerManagerV1);
delegate_noop!(App: ignore ZwpIdleInhibitManagerV1);
delegate_noop!(App: ignore ZwpIdleInhibitorV1);
delegate_noop!(App: ignore ZxdgDecorationManagerV1);
delegate_noop!(App: ignore ZxdgToplevelDecorationV1);
delegate_noop!(App: ignore WpFractionalScaleManagerV1);
delegate_noop!(App: ignore WpViewporter);
delegate_noop!(App: ignore WpViewport);

impl Dispatch<WpFractionalScaleV1, ()> for App {
    fn event(app: &mut Self, _: &WpFractionalScaleV1, e: wp_fractional_scale_v1::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = e {
            let scale = scale as f64 / 120.0;
            say(format!("PREFERRED {scale}"));
            let changed = app.preferred != scale;
            app.preferred = scale;
            if changed && app.drawn.is_some() {
                app.draw(qh);
            }
        }
    }
}

impl Dispatch<wayland_client::protocol::wl_output::WlOutput, ()> for App {
    fn event(app: &mut Self, _: &wayland_client::protocol::wl_output::WlOutput, e: wayland_client::protocol::wl_output::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wayland_client::protocol::wl_output::Event::Scale { factor } = e {
            let changed = app.out_scale != factor;
            app.out_scale = factor;
            say(format!("OUTPUT_SCALE {factor}"));
            if changed && app.mode.hidpi && app.drawn.is_some() {
                app.draw(qh); // a HiDPI-aware app redraws when the scale changes
            }
        }
    }
}
impl Dispatch<xdg_popup::XdgPopup, ()> for App {
    fn event(_: &mut Self, _: &xdg_popup::XdgPopup, e: xdg_popup::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            xdg_popup::Event::Configure { x, y, width, height } => say(format!("POPUP_CONFIGURE {x} {y} {width} {height}")),
            xdg_popup::Event::PopupDone => say("POPUP_DONE".into()),
            _ => {}
        }
    }
}
impl Dispatch<zwp_locked_pointer_v1::ZwpLockedPointerV1, ()> for App {
    fn event(_: &mut Self, _: &zwp_locked_pointer_v1::ZwpLockedPointerV1, e: zwp_locked_pointer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            zwp_locked_pointer_v1::Event::Locked => say("LOCKED".into()),
            zwp_locked_pointer_v1::Event::Unlocked => say("UNLOCKED".into()),
            _ => {}
        }
    }
}
impl Dispatch<zwp_relative_pointer_v1::ZwpRelativePointerV1, ()> for App {
    fn event(_: &mut Self, _: &zwp_relative_pointer_v1::ZwpRelativePointerV1, e: zwp_relative_pointer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, .. } = e {
            say(format!("RELATIVE {dx:.1} {dy:.1}"));
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for App {
    fn event(_: &mut Self, b: &xdg_wm_base::XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            b.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(app: &mut Self, s: &xdg_surface::XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = e {
            s.ack_configure(serial);
            if s == &app.xs {
                if app.drawn != Some(app.size) {
                    app.draw(qh);
                }
            } else if !app.popup_drawn {
                // the popup's own xdg_surface: paint it orange
                app.popup_drawn = true;
                if let Some(ps) = app.popup_surface.clone() {
                    let b = app.solid(120, 80, [20, 160, 255, 255], qh);
                    ps.attach(Some(&b), 0, 0);
                    ps.damage_buffer(0, 0, 120, 80);
                    ps.commit();
                    say("POPUP_DRAWN 120 80".into());
                }
            }
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(app: &mut Self, _: &xdg_toplevel::XdgToplevel, e: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            xdg_toplevel::Event::Configure { width, height, states } => {
                let fs = states.chunks_exact(4).any(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]) == xdg_toplevel::State::Fullscreen as u32);
                say(format!("CONFIGURE {width} {height}{}", if fs { " fullscreen" } else { "" }));
                if width > 0 && height > 0 {
                    app.size = (width, height);
                }
            }
            xdg_toplevel::Event::Close => {
                say("CLOSE".into());
                app.running = false;
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for App {
    fn event(app: &mut Self, seat: &wl_seat::WlSeat, e: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = e {
            if c.contains(wl_seat::Capability::Pointer) && app.pointer.is_none() {
                app.pointer = Some(seat.get_pointer(qh, ()));
            }
            if c.contains(wl_seat::Capability::Keyboard) && app.keyboard.is_none() {
                app.keyboard = Some(seat.get_keyboard(qh, ()));
            }
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for App {
    fn event(app: &mut Self, _: &wl_pointer::WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_pointer::Event::Enter { surface_x, surface_y, .. } => {
                app.last_ptr = (surface_x, surface_y);
                say(format!("POINTER_ENTER {surface_x:.1} {surface_y:.1}"));
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                app.last_ptr = (surface_x, surface_y);
                say(format!("POINTER {surface_x:.1} {surface_y:.1}"));
            }
            wl_pointer::Event::Button { button, state, .. } => {
                let st = if matches!(state, WEnum::Value(wl_pointer::ButtonState::Pressed)) { "pressed" } else { "released" };
                say(format!("BUTTON {button} {st} at {:.1} {:.1}", app.last_ptr.0, app.last_ptr.1));
            }
            wl_pointer::Event::Leave { .. } => say("POINTER_LEAVE".into()),
            _ => {}
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(_: &mut Self, _: &wl_keyboard::WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_keyboard::Event::Enter { .. } => say("KB_ENTER".into()),
            wl_keyboard::Event::Leave { .. } => say("KB_LEAVE".into()),
            wl_keyboard::Event::Key { key, state, .. } => {
                let st = if matches!(state, WEnum::Value(wl_keyboard::KeyState::Pressed)) { "pressed" } else { "released" };
                say(format!("KEY {key} {st}"));
            }
            wl_keyboard::Event::Keymap { .. } => say("KEYMAP".into()),
            _ => {}
        }
    }
}

fn main() {
    let conn = Connection::connect_to_env().expect("connect to WAYLAND_DISPLAY");
    let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("registry");
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 1..=4, ()).expect("wl_compositor");
    let shm: WlShm = globals.bind(&qh, 1..=1, ()).expect("wl_shm");
    let wm: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=2, ()).expect("xdg_wm_base");
    let _seat: wl_seat::WlSeat = globals.bind(&qh, 1..=5, ()).expect("wl_seat");
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--list-globals") {
        for g in globals.contents().clone_list() {
            println!("GLOBAL {}", g.interface);
        }
    }
    let mode = Mode { fullscreen: args.iter().any(|a| a == "--fullscreen"), popup: args.iter().any(|a| a == "--popup"), subsurface: args.iter().any(|a| a == "--subsurface"), lock: args.iter().any(|a| a == "--lock"), inhibit: args.iter().any(|a| a == "--inhibit"), shadow: args.iter().any(|a| a == "--shadow"), hidpi: args.iter().any(|a| a == "--hidpi"), csd: args.iter().any(|a| a == "--csd"), want_client_side: args.iter().any(|a| a == "--csd-request"), fractional: args.iter().any(|a| a == "--fractional") };
    let subcompositor: Option<WlSubcompositor> = globals.bind(&qh, 1..=1, ()).ok();
    let constraints: Option<ZwpPointerConstraintsV1> = globals.bind(&qh, 1..=1, ()).ok();
    let relative: Option<ZwpRelativePointerManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    let inhibit_mgr: Option<ZwpIdleInhibitManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    let surface = compositor.create_surface(&qh, ());
    let xs = wm.get_xdg_surface(&surface, &qh, ());
    let top = xs.get_toplevel(&qh, ());
    top.set_title("External Test Client".into());
    // `--app-id=glass-...` stands in for one of Nacre's own applications
    top.set_app_id(args.iter().find_map(|a| a.strip_prefix("--app-id=")).unwrap_or("glass.test-client").into());
    if mode.fullscreen {
        top.set_fullscreen(None);
    }
    let mut keep: Vec<Box<dyn std::any::Any>> = vec![];
    if !mode.csd {
        // a well-behaved client asks for server-side decorations (winit and Qt do)
        let dm: Option<ZxdgDecorationManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
        if let Some(dm) = dm {
            let d = dm.get_toplevel_decoration(&top, &qh, ());
            d.set_mode(if mode.want_client_side { zxdg_toplevel_decoration_v1::Mode::ClientSide } else { zxdg_toplevel_decoration_v1::Mode::ServerSide });
            keep.push(Box::new(d));
        }
    }
    if mode.inhibit {
        if let Some(m) = &inhibit_mgr {
            keep.push(Box::new(m.create_inhibitor(&surface, &qh, ())));
            say("INHIBITING".into());
        }
    }
    let output: Option<wayland_client::protocol::wl_output::WlOutput> = globals.bind(&qh, 2..=4, ()).ok();
    let _ = &output;
    let size = args.iter().find_map(|a| a.strip_prefix("--size=")).and_then(|v| v.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((300, 200));
    let mut app = App { running: true, shm, surface, size, drawn: None, counter: 0, last_ptr: (0.0, 0.0), pointer: None, keyboard: None, mode, compositor, wm, xs, subcompositor, popup_surface: None, popup_drawn: false, extras_started: false, constraints, relative, keep, out_scale: 1, preferred: 1.0, viewport: None };
    if app.mode.fractional {
        let viewporter: WpViewporter = globals.bind(&qh, 1..=1, ()).expect("wp_viewporter");
        let manager: WpFractionalScaleManagerV1 = globals.bind(&qh, 1..=1, ()).expect("wp_fractional_scale_manager_v1");
        app.viewport = Some(viewporter.get_viewport(&app.surface, &qh, ()));
        app.keep.push(Box::new(manager.get_fractional_scale(&app.surface, &qh, ())));
    }
    app.keep.push(Box::new(top));
    // learn the output scale before the first frame (a HiDPI-aware app draws at it)
    let _ = queue.roundtrip(&mut app);
    app.surface.commit();
    say("READY".into());
    let started = std::time::Instant::now();
    while app.running && started.elapsed().as_secs() < 90 {
        if queue.blocking_dispatch(&mut app).is_err() {
            break;
        }
    }
    say("EXIT".into());
}
