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
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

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
}

fn say(s: String) {
    println!("{s}");
}

impl App {
    fn draw(&mut self, qh: &QueueHandle<App>) {
        let (w, h) = self.size;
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
                let (r, g, b) = if x < 24 && y < 24 {
                    (40, 220, 80)
                } else if x < w / 2 {
                    (220, 40, 40)
                } else {
                    (40, 80, 220)
                };
                let i = ((y * w + x) * 4) as usize;
                map[i..i + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
        let pool = self.shm.create_pool(file.as_fd(), size as i32, qh, ());
        let buffer = pool.create_buffer(0, w, h, stride, wl_shm::Format::Argb8888, qh, ());
        pool.destroy();
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w, h);
        self.surface.commit();
        self.drawn = Some((w, h));
        say(format!("DRAWN {w} {h}"));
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
            if app.drawn != Some(app.size) {
                app.draw(qh);
            }
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(app: &mut Self, _: &xdg_toplevel::XdgToplevel, e: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                say(format!("CONFIGURE {width} {height}"));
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
    let surface = compositor.create_surface(&qh, ());
    let xs = wm.get_xdg_surface(&surface, &qh, ());
    let top = xs.get_toplevel(&qh, ());
    top.set_title("External Test Client".into());
    top.set_app_id("glass.test-client".into());
    surface.commit();
    say("READY".into());
    let mut app = App { running: true, shm, surface, size: (300, 200), drawn: None, counter: 0, last_ptr: (0.0, 0.0), pointer: None, keyboard: None };
    let started = std::time::Instant::now();
    while app.running && started.elapsed().as_secs() < 90 {
        if queue.blocking_dispatch(&mut app).is_err() {
            break;
        }
    }
    say("EXIT".into());
}
