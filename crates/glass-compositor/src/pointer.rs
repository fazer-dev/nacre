//! The pointer on a thread of its own: it reads the input devices and moves the display's cursor, so the pointer never
//! waits while the desktop is being drawn (which takes the main thread tens of milliseconds with windows open).
//!
//! The desktop stays in charge of where the pointer is. After working through input it says "this is the position, up to
//! movement number N"; this thread adds the movements after N, which the desktop has not reached yet, and puts the
//! cursor there. Everything else (keys, buttons, what apps are told) happens on the main thread as before, which also
//! opens the devices: the seat session cannot leave it.
use crate::kms::{apply_pointer_settings, convert};
use glass_ui::input::PointerCfg;
use glass_ui::Rect;
use smithay::backend::drm::DrmDeviceFd;
use smithay::backend::input::InputEvent;
use smithay::backend::libinput::LibinputInputBackend;
use smithay::reexports::calloop::{channel, EventLoop, LoopHandle};
use smithay::reexports::drm::buffer::{Buffer as _, DrmFourcc};
use smithay::reexports::drm::control::{crtc, dumbbuffer::DumbBuffer, from_u32, Device as ControlDevice};
use smithay::reexports::input::{Device, DeviceCapability, Libinput, LibinputInterface};
use std::collections::{HashMap, VecDeque};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// One input event, free of any device handle so it can cross threads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ev {
    /// Relative movement in device pixels.
    Motion { dx: f64, dy: f64 },
    /// An absolute device: the place as a fraction of the whole picture.
    Position { x: f64, y: f64 },
    Button { code: u32, down: bool },
    /// Wheel lines, positive scrolls down.
    Scroll(f64),
    Key { code: u32, down: bool },
    Lid(bool),
    /// Touchpad swipe with several fingers: begins, moves (device pixels), ends (`true`: cancelled).
    SwipeBegin(u32),
    SwipeBy { dx: f64, dy: f64 },
    SwipeEnd(bool),
}
impl Ev {
    pub fn moves(&self) -> bool {
        matches!(self, Ev::Motion { .. } | Ev::Position { .. })
    }
}

/// What the desktop says about the space the pointer moves in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// The desktop in logical units.
    pub size: (f32, f32),
    /// The composed picture in pixels (absolute devices cover it).
    pub canvas: (f32, f32),
    /// Pixels per logical unit.
    pub scale: f32,
    /// Where the screens are, when there are several (the pointer stays on one of them).
    pub screens: Vec<Rect>,
    /// An app holds the pointer where it is.
    pub held: bool,
}

/// A pointer picture ready for the cursor plane (premultiplied ARGB8888, `size` pixels).
/// (`Eq`, so that comparing two shared copies of one picture does not read its pixels)
#[derive(Debug, PartialEq, Eq)]
pub struct Image {
    pub key: u64,
    pub size: (u32, u32),
    pub pixels: Vec<u8>,
    pub hot: (i32, i32),
    pub visible: bool,
}

/// One screen's cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// The display controller driving it.
    pub id: u32,
    /// The part of the desktop it shows.
    pub area: Rect,
    /// Screen pixels per logical unit.
    pub px: f32,
    /// False while the controller is being set up: nothing may be sent to it.
    pub ready: bool,
    /// Counts the times the controller was set up afresh (the cursor has to be set again then).
    pub generation: u32,
    pub image: Option<Arc<Image>>,
}

#[derive(Default)]
struct Shared {
    layout: Layout,
    screens: Vec<Screen>,
    /// The position after movement number `done`.
    base: (f32, f32),
    done: u64,
    /// Movements the desktop has not reached yet.
    pending: VecDeque<(u64, Ev)>,
    seq: u64,
}

/// Where one movement takes the pointer (the same arithmetic as the desktop's own).
fn step(p: (f32, f32), ev: &Ev, l: &Layout) -> (f32, f32) {
    let scale = l.scale.max(0.01);
    let to = match *ev {
        Ev::Motion { dx, dy } if !l.held => ((p.0 as f64 + dx / scale as f64).clamp(0.0, (l.size.0 as f64 - 1.0).max(0.0)) as f32, (p.1 as f64 + dy / scale as f64).clamp(0.0, (l.size.1 as f64 - 1.0).max(0.0)) as f32),
        Ev::Position { x, y } => (x as f32 * l.canvas.0 / scale, y as f32 * l.canvas.1 / scale),
        _ => return p,
    };
    glass_shell::desktop::confine(&l.screens, to.0, to.1)
}

/// The cursor plane of the display's controllers.
pub trait Plane: Send {
    /// Show `image` on controller `screen`, or nothing.
    fn set(&mut self, screen: u32, image: Option<&Image>) -> std::io::Result<()>;
    /// Move the picture's top left corner.
    fn move_to(&mut self, screen: u32, x: i32, y: i32) -> std::io::Result<()>;
}

/// What a controller was last given.
#[derive(Clone, Copy, PartialEq)]
struct Given {
    /// The picture shown, or None when hidden.
    key: Option<u64>,
    generation: u32,
    at: (i32, i32),
}

/// Brings the cursor planes up to date with a position.
#[derive(Default)]
struct Placer {
    given: HashMap<u32, Given>,
    worked: bool,
    /// Refusals in a row.
    failures: u32,
}
impl Placer {
    /// `Err` when the display does not accept a cursor (at once if it never did, else after many refusals in a row):
    /// the desktop has to draw the pointer itself then.
    fn place(&mut self, plane: &mut dyn Plane, pos: (f32, f32), screens: &[Screen]) -> Result<(), String> {
        // screens that are no longer listed (switched off in Settings) lose their cursor
        let gone: Vec<u32> = self.given.keys().copied().filter(|id| !screens.iter().any(|s| s.id == *id)).collect();
        for id in gone {
            let _ = plane.set(id, None);
            self.given.remove(&id);
        }
        let mut error = None;
        for s in screens {
            if !s.ready {
                self.given.remove(&s.id);
                continue;
            }
            let before = self.given.get(&s.id).copied().filter(|g| g.generation == s.generation);
            let image = s.image.as_ref().filter(|i| i.visible && s.area.contains(pos.0, pos.1));
            let result = match image {
                None => {
                    if before.is_some_and(|g| g.key.is_none()) {
                        continue;
                    }
                    plane.set(s.id, None).map(|_| Given { key: None, generation: s.generation, at: (0, 0) })
                }
                Some(image) => {
                    let at = (((pos.0 - s.area.x) * s.px) as i32 - image.hot.0, ((pos.1 - s.area.y) * s.px) as i32 - image.hot.1);
                    let same = before.is_some_and(|g| g.key == Some(image.key));
                    if same && before.is_some_and(|g| g.at == at) {
                        continue;
                    }
                    // (moved first, so a new picture never flashes up in the old place)
                    plane.move_to(s.id, at.0, at.1).and_then(|_| if same { Ok(()) } else { plane.set(s.id, Some(image)) }).map(|_| Given { key: Some(image.key), generation: s.generation, at })
                }
            };
            match result {
                Ok(g) => {
                    if g.key.is_some() {
                        (self.worked, self.failures) = (true, 0);
                    }
                    self.given.insert(s.id, g);
                }
                Err(e) => {
                    // tried again with the next movement
                    self.given.remove(&s.id);
                    if image.is_some() {
                        error = Some(e.to_string());
                    }
                }
            }
        }
        let Some(e) = error else { return Ok(()) };
        self.failures += 1;
        if self.failures >= if self.worked { 60 } else { 3 } { Err(e) } else { Ok(()) }
    }
}

/// What the main thread tells this one.
pub enum Command {
    /// The shared state changed: put the cursor where it now belongs.
    Refresh,
    /// Mouse and touchpad settings.
    Configure(PointerCfg, PointerCfg),
    Suspend,
    Resume,
    Quit,
}

/// What this thread tells the main one.
pub enum ToDesktop {
    /// An event, with the movement's number (0 for events that do not move the pointer).
    Input(u64, Ev),
    /// Open a device through the seat session and answer.
    Open { path: PathBuf, flags: i32, reply: mpsc::SyncSender<Result<OwnedFd, i32>> },
    Close(OwnedFd),
    /// The display does not take a cursor from this thread.
    NoPlane(String),
    /// The input devices cannot be read at all.
    Failed(String),
}

/// libinput's way to the seat session, which lives on the main thread.
pub struct Opener(channel::Sender<ToDesktop>);
impl LibinputInterface for Opener {
    fn open_restricted(&mut self, path: &Path, flags: i32) -> Result<OwnedFd, i32> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.0.send(ToDesktop::Open { path: path.to_path_buf(), flags, reply }).map_err(|_| 1)?;
        answer.recv().unwrap_or(Err(1))
    }
    fn close_restricted(&mut self, fd: OwnedFd) {
        let _ = self.0.send(ToDesktop::Close(fd));
    }
}

/// The thread's own state.
pub struct Worker {
    shared: Arc<Mutex<Shared>>,
    to: channel::Sender<ToDesktop>,
    libinput: Option<Libinput>,
    devices: Vec<Device>,
    cfg: (PointerCfg, PointerCfg),
    quit: bool,
}
impl Worker {
    /// Note a movement and pass the event on.
    pub fn input(&mut self, ev: Ev) {
        let mut number = 0;
        if ev.moves() {
            let mut s = self.shared.lock().unwrap();
            s.seq += 1;
            number = s.seq;
            s.pending.push_back((number, ev));
            // a desktop that is stuck does not need an endless list: fold the oldest into the base
            if s.pending.len() > 4096 {
                if let Some((n, old)) = s.pending.pop_front() {
                    s.base = step(s.base, &old, &s.layout);
                    s.done = n;
                }
            }
        }
        let _ = self.to.send(ToDesktop::Input(number, ev));
    }
    fn command(&mut self, c: Command) {
        match c {
            Command::Refresh => {}
            Command::Configure(mouse, pad) => {
                self.cfg = (mouse, pad);
                for d in self.devices.iter_mut() {
                    apply_pointer_settings(d, &self.cfg.0, &self.cfg.1);
                }
            }
            Command::Suspend => {
                if let Some(l) = &self.libinput {
                    l.suspend();
                }
            }
            Command::Resume => {
                if let Some(l) = self.libinput.as_mut() {
                    if l.resume().is_err() {
                        eprintln!("kms: input devices could not be reopened");
                    }
                }
            }
            Command::Quit => self.quit = true,
        }
    }
}

/// Read the seat's devices on the pointer thread (the `source` for `Pointer::start`).
pub fn libinput_source(seat: String) -> impl FnOnce(LoopHandle<'static, Worker>, Opener, &mut Worker) -> Result<(), String> + Send + 'static {
    move |handle, opener, worker| {
        let mut libinput = Libinput::new_with_udev(opener);
        libinput.udev_assign_seat(&seat).map_err(|_| "libinput: cannot assign the seat")?;
        worker.libinput = Some(libinput.clone());
        handle
            .insert_source(LibinputInputBackend::new(libinput), |ev, _, w: &mut Worker| match ev {
                InputEvent::DeviceAdded { mut device } => {
                    if device.has_capability(DeviceCapability::Pointer) {
                        apply_pointer_settings(&mut device, &w.cfg.0, &w.cfg.1);
                        w.devices.push(device);
                    }
                }
                InputEvent::DeviceRemoved { device } => w.devices.retain(|d| d.sysname() != device.sysname()),
                ev => {
                    if let Some(ev) = convert(&ev) {
                        w.input(ev);
                    }
                }
            })
            .map_err(|e| format!("input source: {e}"))?;
        Ok(())
    }
}

/// The main thread's handle on the pointer thread.
pub struct Pointer {
    shared: Arc<Mutex<Shared>>,
    commands: channel::Sender<Command>,
    thread: std::thread::JoinHandle<()>,
}
impl Pointer {
    /// Start the thread. `source` adds the input devices to its event loop; what it reads arrives on the returned
    /// channel, which must be served by the main thread's loop.
    pub fn start<F>(plane: Option<Box<dyn Plane>>, cfg: (PointerCfg, PointerCfg), source: F) -> Result<(Pointer, channel::Channel<ToDesktop>), String>
    where
        F: FnOnce(LoopHandle<'static, Worker>, Opener, &mut Worker) -> Result<(), String> + Send + 'static,
    {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (to, from) = channel::channel();
        let (commands, orders) = channel::channel();
        let theirs = shared.clone();
        let thread = std::thread::Builder::new()
            .name("glass-pointer".into())
            .spawn(move || {
                // Cursor ioctls may wait for a modeset or a vertical blank. Keep
                // reading libinput while the kernel is busy, and present only
                // the newest position when the cursor plane becomes available.
                let (wake, refresh) = mpsc::sync_channel(1);
                let cursor = plane.map(|mut plane| {
                    let shared = theirs.clone();
                    let to = to.clone();
                    std::thread::spawn(move || {
                        let mut placer = Placer::default();
                        while refresh.recv().is_ok() {
                            let (pos, screens) = {
                                let s = shared.lock().unwrap();
                                (s.pending.iter().fold(s.base, |p, (_, e)| step(p, e, &s.layout)), s.screens.clone())
                            };
                            if let Err(e) = placer.place(plane.as_mut(), pos, &screens) {
                                let _ = to.send(ToDesktop::NoPlane(e));
                                break;
                            }
                        }
                    })
                });
                let mut worker = Worker { shared: theirs, to: to.clone(), libinput: None, devices: vec![], cfg, quit: false };
                let run = || -> Result<(), String> {
                    let mut el: EventLoop<'static, Worker> = EventLoop::try_new().map_err(|e| format!("pointer loop: {e}"))?;
                    el.handle()
                        .insert_source(orders, |ev, _, w: &mut Worker| match ev {
                            channel::Event::Msg(c) => w.command(c),
                            channel::Event::Closed => w.quit = true,
                        })
                        .map_err(|e| format!("pointer loop: {e}"))?;
                    source(el.handle(), Opener(to.clone()), &mut worker)?;
                    while !worker.quit {
                        // everything waiting is read first, then the cursor moves once
                        el.dispatch(None, &mut worker).map_err(|e| format!("pointer loop: {e}"))?;
                        if !worker.quit {
                            let _ = wake.try_send(());
                        }
                    }
                    Ok(())
                };
                if let Err(e) = run() {
                    let _ = to.send(ToDesktop::Failed(e));
                }
                drop(wake);
                if let Some(cursor) = cursor {
                    let _ = cursor.join();
                }
            })
            .map_err(|e| format!("pointer thread: {e}"))?;
        Ok((Pointer { shared, commands, thread }, from))
    }
    /// The pointer is at `base` after movement number `done`, in this space, with these screens.
    pub fn publish(&self, done: u64, base: (f32, f32), layout: Layout, screens: Vec<Screen>) {
        {
            let mut s = self.shared.lock().unwrap();
            let done = done.max(s.done);
            if (s.done, s.base) == (done, base) && s.layout == layout && s.screens == screens {
                return;
            }
            while s.pending.front().is_some_and(|(n, _)| *n <= done) {
                s.pending.pop_front();
            }
            (s.done, s.base, s.layout, s.screens) = (done, base, layout, screens);
        }
        self.send(Command::Refresh);
    }
    pub fn send(&self, c: Command) {
        let _ = self.commands.send(c);
    }
    /// End the thread, waiting briefly: it may itself be waiting for the main thread.
    pub fn stop(self) {
        self.send(Command::Quit);
        let since = Instant::now();
        while !self.thread.is_finished() && since.elapsed() < Duration::from_millis(200) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// The real cursor plane, through the kernel's cursor requests: they take effect at once, without waiting for a frame,
/// and can be made from this thread while the main one queues frames.
pub struct DrmPlane {
    fd: DrmDeviceFd,
    size: (u32, u32),
    /// Two pictures per controller, so the one on screen is never written to.
    buffers: HashMap<u32, ([DumbBuffer; 2], usize)>,
}
impl DrmPlane {
    /// `size`: what the display wants a cursor picture to be.
    pub fn new(fd: DrmDeviceFd, size: (u32, u32)) -> DrmPlane {
        DrmPlane { fd, size, buffers: HashMap::new() }
    }
}
fn controller(id: u32) -> std::io::Result<crtc::Handle> {
    from_u32(id).ok_or_else(|| std::io::Error::other("no such display controller"))
}
#[allow(deprecated)]
impl Plane for DrmPlane {
    fn set(&mut self, screen: u32, image: Option<&Image>) -> std::io::Result<()> {
        let crtc = controller(screen)?;
        let Some(image) = image else { return self.fd.set_cursor(crtc, None::<&DumbBuffer>) };
        if !self.buffers.contains_key(&screen) {
            let make = || self.fd.create_dumb_buffer(self.size, DrmFourcc::Argb8888, 32);
            self.buffers.insert(screen, ([make()?, make()?], 0));
        }
        let (pair, shown) = self.buffers.get_mut(&screen).unwrap();
        let next = 1 - *shown;
        let buffer = &mut pair[next];
        let pitch = buffer.pitch() as usize;
        {
            let mut map = self.fd.map_dumb_buffer(buffer)?;
            let dst: &mut [u8] = map.as_mut();
            dst.fill(0);
            let row = image.size.0.min(self.size.0) as usize * 4;
            for (y, src) in image.pixels.chunks_exact(image.size.0 as usize * 4).take(self.size.1 as usize).enumerate() {
                dst[y * pitch..y * pitch + row].copy_from_slice(&src[..row]);
            }
        }
        // (the hot spot matters to virtual machines; older drivers only know the plain request)
        self.fd.set_cursor2(crtc, Some(&pair[next]), image.hot).or_else(|_| self.fd.set_cursor(crtc, Some(&pair[next])))?;
        *shown = next;
        Ok(())
    }
    fn move_to(&mut self, screen: u32, x: i32, y: i32) -> std::io::Result<()> {
        self.fd.move_cursor(controller(screen)?, (x, y))
    }
}
impl Drop for DrmPlane {
    fn drop(&mut self) {
        for (_, (pair, _)) in self.buffers.drain() {
            for b in pair {
                let _ = self.fd.destroy_dumb_buffer(b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    enum Call {
        Set(u32, Option<u64>),
        Move(u32, i32, i32),
    }
    /// A stand-in cursor plane that writes down what it is asked.
    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<Mutex<Vec<Call>>>,
        broken: bool,
    }
    impl Plane for Fake {
        fn set(&mut self, screen: u32, image: Option<&Image>) -> std::io::Result<()> {
            if self.broken && image.is_some() {
                return Err(std::io::Error::other("refused"));
            }
            self.calls.lock().unwrap().push(Call::Set(screen, image.map(|i| i.key)));
            Ok(())
        }
        fn move_to(&mut self, screen: u32, x: i32, y: i32) -> std::io::Result<()> {
            self.calls.lock().unwrap().push(Call::Move(screen, x, y));
            Ok(())
        }
    }
    impl Fake {
        fn take(&self) -> Vec<Call> {
            std::mem::take(&mut self.calls.lock().unwrap())
        }
        fn last_move(&self) -> Option<(u32, i32, i32)> {
            self.calls.lock().unwrap().iter().rev().find_map(|c| match c {
                Call::Move(s, x, y) => Some((*s, *x, *y)),
                _ => None,
            })
        }
    }
    fn image(key: u64) -> Arc<Image> {
        Arc::new(Image { key, size: (4, 4), pixels: vec![255; 64], hot: (1, 2), visible: true })
    }
    fn screen(id: u32, area: Rect, px: f32) -> Screen {
        Screen { id, area, px, ready: true, generation: 0, image: Some(image(7)) }
    }
    fn layout() -> Layout {
        Layout { size: (1000.0, 500.0), canvas: (2000.0, 1000.0), scale: 2.0, screens: vec![], held: false }
    }
    fn cfg() -> (PointerCfg, PointerCfg) {
        let s = glass_ui::Settings::default();
        (glass_ui::input::mouse_cfg(&s), glass_ui::input::touchpad_cfg(&s))
    }

    #[test]
    fn movements_follow_the_desktops_arithmetic() {
        let mut l = layout();
        // device pixels become logical units, and the edges hold
        assert_eq!(step((10.0, 10.0), &Ev::Motion { dx: 20.0, dy: 4.0 }, &l), (20.0, 12.0));
        assert_eq!(step((10.0, 10.0), &Ev::Motion { dx: -90.0, dy: 9000.0 }, &l), (0.0, 499.0));
        assert_eq!(step((10.0, 10.0), &Ev::Position { x: 0.5, y: 0.25 }, &l), (500.0, 125.0));
        // two screens of different heights: no pointer in the gap below the smaller one
        l.screens = vec![Rect::new(0.0, 0.0, 600.0, 500.0), Rect::new(600.0, 0.0, 400.0, 300.0)];
        assert_eq!(step((700.0, 290.0), &Ev::Motion { dx: 0.0, dy: 200.0 }, &l), (700.0, 299.0));
        // an app holding the pointer keeps it where it is
        l.held = true;
        assert_eq!(step((10.0, 10.0), &Ev::Motion { dx: 20.0, dy: 4.0 }, &l), (10.0, 10.0));
        assert_eq!(step((10.0, 10.0), &Ev::Key { code: 1, down: true }, &l), (10.0, 10.0));
    }

    #[test]
    fn the_cursor_is_set_once_then_only_moved_and_follows_screens() {
        let (mut p, mut fake) = (Placer::default(), Fake::default());
        let screens = [screen(1, Rect::new(0.0, 0.0, 600.0, 500.0), 2.0), screen(2, Rect::new(600.0, 0.0, 400.0, 500.0), 1.0)];
        p.place(&mut fake, (10.0, 20.0), &screens).unwrap();
        assert_eq!(fake.take(), vec![Call::Move(1, 19, 38), Call::Set(1, Some(7)), Call::Set(2, None)]);
        p.place(&mut fake, (11.0, 20.0), &screens).unwrap();
        assert_eq!(fake.take(), vec![Call::Move(1, 21, 38)]);
        p.place(&mut fake, (11.0, 20.0), &screens).unwrap();
        assert_eq!(fake.take(), vec![], "nothing to say when nothing changed");
        p.place(&mut fake, (610.0, 20.0), &screens).unwrap();
        assert_eq!(fake.take(), vec![Call::Set(1, None), Call::Move(2, 9, 18), Call::Set(2, Some(7))]);
        // a controller being set up is left alone, and gets the picture again afterwards
        let mut busy = screens.clone();
        busy[1].ready = false;
        p.place(&mut fake, (620.0, 20.0), &busy).unwrap();
        assert_eq!(fake.take(), vec![]);
        busy[1].ready = true;
        busy[1].generation = 1;
        p.place(&mut fake, (620.0, 20.0), &busy).unwrap();
        assert_eq!(fake.take(), vec![Call::Move(2, 19, 18), Call::Set(2, Some(7))]);
        // another picture (a text or hand pointer)
        busy[1].image = Some(image(8));
        p.place(&mut fake, (620.0, 20.0), &busy).unwrap();
        assert_eq!(fake.take(), vec![Call::Move(2, 19, 18), Call::Set(2, Some(8))]);
        // a screen switched off loses its cursor
        p.place(&mut fake, (620.0, 20.0), &busy[..1]).unwrap();
        assert_eq!(fake.take(), vec![Call::Set(2, None)]);
    }

    #[test]
    fn a_display_that_never_takes_the_cursor_is_reported() {
        let (mut p, mut fake) = (Placer::default(), Fake { broken: true, ..Default::default() });
        let screens = [screen(1, Rect::new(0.0, 0.0, 600.0, 500.0), 1.0)];
        assert!(p.place(&mut fake, (1.0, 1.0), &screens).is_ok());
        assert!(p.place(&mut fake, (2.0, 1.0), &screens).is_ok());
        assert_eq!(p.place(&mut fake, (3.0, 1.0), &screens), Err("refused".into()));
        // one that did and then stops is given many more chances
        let (mut p, mut fake) = (Placer::default(), Fake::default());
        p.place(&mut fake, (1.0, 1.0), &screens).unwrap();
        fake.broken = true;
        let mut changed = screens.clone();
        changed[0].generation = 1;
        let refusals = (0..100).take_while(|_| p.place(&mut fake, (4.0, 1.0), &changed).is_ok()).count();
        assert_eq!(refusals, 59);
    }

    /// The point of it all: the cursor moves while the main thread does nothing but draw.
    #[test]
    fn the_cursor_moves_while_the_main_thread_is_busy_and_is_corrected_afterwards() {
        let fake = Fake::default();
        let (devices, feed) = channel::channel::<Ev>();
        let (pointer, from) = Pointer::start(Some(Box::new(fake.clone())), cfg(), move |handle, _, _| {
            handle
                .insert_source(feed, |ev, _, w: &mut Worker| {
                    if let channel::Event::Msg(ev) = ev {
                        w.input(ev);
                    }
                })
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .unwrap();
        let screens = vec![screen(1, Rect::new(0.0, 0.0, 1000.0, 500.0), 2.0)];
        let wait = |want: (u32, i32, i32)| {
            let since = Instant::now();
            while fake.last_move() != Some(want) {
                assert!(since.elapsed() < Duration::from_secs(2), "wanted {want:?}, got {:?}", fake.last_move());
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        pointer.publish(0, (100.0, 100.0), layout(), screens.clone());
        wait((1, 199, 198));
        // Stall the display ioctl while the main thread is also drawing.
        let stalled = fake.calls.lock().unwrap();
        devices.send(Ev::Motion { dx: 4.0, dy: 2.0 }).unwrap();
        let since = Instant::now();
        while pointer.shared.lock().unwrap().seq == 0 {
            assert!(since.elapsed() < Duration::from_secs(2));
            std::thread::yield_now();
        }
        for _ in 1..10 {
            devices.send(Ev::Motion { dx: 4.0, dy: 2.0 }).unwrap();
        }
        // it catches up with the first four movements: the six it has not reached are still added
        let mut el: EventLoop<Vec<(u64, Ev)>> = EventLoop::try_new().unwrap();
        el.handle()
            .insert_source(from, |ev, _, got: &mut Vec<(u64, Ev)>| {
                if let channel::Event::Msg(ToDesktop::Input(n, ev)) = ev {
                    got.push((n, ev));
                }
            })
            .unwrap();
        let mut got = vec![];
        let since = Instant::now();
        while got.len() < 10 && since.elapsed() < Duration::from_secs(2) {
            el.dispatch(Some(Duration::from_millis(5)), &mut got).unwrap();
        }
        assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), (1..=10).collect::<Vec<_>>(), "every movement reaches the desktop, in order");
        drop(stalled);
        wait((1, 239, 218));
        pointer.publish(4, (108.0, 104.0), layout(), screens.clone());
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(fake.last_move(), Some((1, 239, 218)), "no jump backwards");
        // the desktop decided differently (it confined the pointer): its word wins
        pointer.publish(10, (50.0, 60.0), layout(), screens);
        wait((1, 99, 118));
        pointer.stop();
    }

    #[test]
    fn devices_are_opened_by_the_main_thread() {
        let (opened, result) = mpsc::channel();
        let (pointer, from) = Pointer::start(None, cfg(), move |_, mut opener, _| {
            opened.send(opener.open_restricted(Path::new("/dev/input/event-test"), 2).map(|_| ())).unwrap();
            Ok(())
        })
        .unwrap();
        let mut el: EventLoop<Option<PathBuf>> = EventLoop::try_new().unwrap();
        el.handle()
            .insert_source(from, |ev, _, asked: &mut Option<PathBuf>| {
                if let channel::Event::Msg(ToDesktop::Open { path, reply, .. }) = ev {
                    *asked = Some(path);
                    let _ = reply.send(std::fs::File::open("/dev/null").map(OwnedFd::from).map_err(|_| 1));
                }
            })
            .unwrap();
        let mut asked = None;
        let since = Instant::now();
        while asked.is_none() && since.elapsed() < Duration::from_secs(2) {
            el.dispatch(Some(Duration::from_millis(5)), &mut asked).unwrap();
        }
        assert_eq!(asked, Some(PathBuf::from("/dev/input/event-test")));
        assert_eq!(result.recv_timeout(Duration::from_secs(2)).unwrap(), Ok(()));
        pointer.stop();
    }
}
