//! Dragging files between windows. winit offers no drag-and-drop on Wayland, so this shares winit's own connection to
//! the display and listens on a second event queue: it remembers the last button press (a drag may only be started from
//! one), offers files as `text/uri-list`, and receives them from other windows. Call [`Dnd::poll`] every loop turn.
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_pointer::{self, ButtonState, WlPointer};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use winit::window::Window;

const URIS: &str = "text/uri-list";
const TEXT: &str = "text/plain;charset=utf-8";

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Files are being held over this window, at these surface coordinates (logical units).
    Over { x: f32, y: f32 },
    /// They left again.
    Left,
    /// They were let go here. `copy`: the other side wants them copied, not moved.
    Dropped { paths: Vec<PathBuf>, x: f32, y: f32, copy: bool },
    /// A drag started here is over (dropped somewhere or given up).
    Ended,
}

pub fn uri(p: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~!$&'()*+,;=:@".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}
/// Local files named by a URI list (comments and other schemes are ignored).
pub fn parse_uris(text: &str) -> Vec<PathBuf> {
    text.lines().map(str::trim).filter(|l| l.starts_with("file://")).map(glass_ui::mime::path_of).filter(|p| p.is_absolute()).collect()
}

struct Incoming {
    offer: WlDataOffer,
    x: f32,
    y: f32,
}
struct Reading {
    offer: WlDataOffer,
    x: f32,
    y: f32,
    rx: Receiver<Option<String>>,
}

#[derive(Default)]
struct State {
    surface: Option<WlSurface>,
    /// Serial of the button press held right now (0: none).
    serial: u32,
    offers: HashMap<ObjectId, Vec<String>>,
    actions: HashMap<ObjectId, DndAction>,
    over: Option<Incoming>,
    reading: Vec<Reading>,
    /// What this window is offering.
    source: Option<(WlDataSource, Vec<PathBuf>)>,
    events: Vec<Event>,
}

pub struct Dnd {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    _pointer: WlPointer,
}

impl Dnd {
    /// `None` without a Wayland display or its drag-and-drop support. The window must outlive this.
    pub fn new(window: &Window) -> Option<Dnd> {
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else { return None };
        let RawWindowHandle::Wayland(surface) = window.window_handle().ok()?.as_raw() else { return None };
        // SAFETY: both pointers come from a live winit window; the backend borrows the display and never closes it.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
        let qh = queue.handle();
        let seat: WlSeat = globals.bind(&qh, 1..=7, ()).ok()?;
        let manager: WlDataDeviceManager = globals.bind(&qh, 1..=3, ()).ok()?;
        let device = manager.get_data_device(&seat, &qh, ());
        let pointer = seat.get_pointer(&qh, ());
        // SAFETY: the pointer is winit's wl_surface proxy, alive as long as the window.
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()) }.ok()?;
        let mut state = State { surface: WlSurface::from_id(&conn, id).ok(), ..Default::default() };
        queue.roundtrip(&mut state).ok()?;
        Some(Dnd { conn, queue, state, manager, device, _pointer: pointer })
    }
    /// Offer these files to whatever the pointer is taken to. Only works while a button pressed on this window is held.
    pub fn start(&mut self, paths: Vec<PathBuf>) -> bool {
        self.dispatch();
        let (Some(surface), false) = (self.state.surface.clone(), self.state.serial == 0 || paths.is_empty()) else { return false };
        let qh = self.queue.handle();
        let source = self.manager.create_data_source(&qh, ());
        source.offer(URIS.into());
        source.offer(TEXT.into());
        if source.version() >= 3 {
            source.set_actions(DndAction::Copy | DndAction::Move);
        }
        self.device.start_drag(Some(&source), &surface, None, self.state.serial);
        self.state.source = Some((source, paths));
        self.state.serial = 0;
        let _ = self.conn.flush();
        true
    }
    /// Something is under way: poll again soon.
    pub fn busy(&self) -> bool {
        !self.state.reading.is_empty() || self.state.source.is_some() || self.state.over.is_some()
    }
    fn dispatch(&mut self) {
        let _ = self.queue.dispatch_pending(&mut self.state);
    }
    pub fn poll(&mut self) -> Vec<Event> {
        self.dispatch();
        let mut k = 0;
        while k < self.state.reading.len() {
            match self.state.reading[k].rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => k += 1,
                got => {
                    let r = self.state.reading.remove(k);
                    let copy = self.state.actions.remove(&r.offer.id()).is_some_and(|a| a == DndAction::Copy);
                    let paths = got.ok().flatten().map(|t| parse_uris(&t)).unwrap_or_default();
                    if r.offer.version() >= 3 {
                        r.offer.finish();
                    }
                    r.offer.destroy();
                    self.state.events.push(if paths.is_empty() { Event::Left } else { Event::Dropped { paths, x: r.x, y: r.y, copy } });
                }
            }
        }
        let _ = self.conn.flush();
        std::mem::take(&mut self.state.events)
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: WlDataDeviceManager);

impl Dispatch<WlPointer, ()> for State {
    fn event(s: &mut Self, _: &WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_pointer::Event::Button { serial, state, .. } = e {
            s.serial = if state == WEnum::Value(ButtonState::Pressed) { serial } else { 0 };
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(s: &mut Self, _: &WlDataDevice, e: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_data_device::Event::DataOffer { id } => {
                s.offers.insert(id.id(), vec![]);
            }
            // offers of the clipboard are of no use here: let them go
            wl_data_device::Event::Selection { id: Some(offer) } => {
                s.offers.remove(&offer.id());
                offer.destroy();
            }
            wl_data_device::Event::Enter { serial, surface, x, y, id: Some(offer) } => {
                let ours = s.surface.as_ref() == Some(&surface);
                if ours && s.offers.get(&offer.id()).is_some_and(|m| m.iter().any(|m| m == URIS)) {
                    offer.accept(serial, Some(URIS.into()));
                    if offer.version() >= 3 {
                        offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Move);
                    }
                    s.over = Some(Incoming { offer, x: x as f32, y: y as f32 });
                    s.events.push(Event::Over { x: x as f32, y: y as f32 });
                } else {
                    offer.accept(serial, None);
                    s.offers.remove(&offer.id());
                    offer.destroy();
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some(o) = s.over.as_mut() {
                    (o.x, o.y) = (x as f32, y as f32);
                    s.events.push(Event::Over { x: o.x, y: o.y });
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(o) = s.over.take() {
                    s.offers.remove(&o.offer.id());
                    s.actions.remove(&o.offer.id());
                    o.offer.destroy();
                    s.events.push(Event::Left);
                }
            }
            wl_data_device::Event::Drop => {
                let Some(o) = s.over.take() else { return };
                s.offers.remove(&o.offer.id());
                let Ok((read, write)) = std::io::pipe() else { return };
                o.offer.receive(URIS.into(), write.as_fd());
                drop(write);
                // read elsewhere: the giver may be slow, or be this very window
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let mut text = String::new();
                    let ok = read.take(4 << 20).read_to_string(&mut text).is_ok();
                    let _ = tx.send(ok.then_some(text));
                });
                s.reading.push(Reading { offer: o.offer, x: o.x, y: o.y, rx });
            }
            _ => {}
        }
    }
    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for State {
    fn event(s: &mut Self, offer: &WlDataOffer, e: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_data_offer::Event::Offer { mime_type } => {
                if let Some(m) = s.offers.get_mut(&offer.id()) {
                    m.push(mime_type);
                }
            }
            wl_data_offer::Event::Action { dnd_action: WEnum::Value(a) } => {
                s.actions.insert(offer.id(), a);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, ()> for State {
    fn event(s: &mut Self, source: &WlDataSource, e: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_data_source::Event::Send { mime_type, fd } => {
                let Some((_, paths)) = s.source.as_ref().filter(|(ours, _)| ours == source) else { return };
                let text = if mime_type == URIS { paths.iter().map(|p| format!("{}\r\n", uri(p))).collect::<String>() } else { paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n") };
                std::thread::spawn(move || {
                    let _ = std::fs::File::from(fd).write_all(text.as_bytes());
                });
            }
            wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished => {
                source.destroy();
                if s.source.as_ref().is_some_and(|(ours, _)| ours == source) {
                    s.source = None;
                    s.events.push(Event::Ended);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_survive_the_trip() {
        let paths = vec![PathBuf::from("/tmp/a b#%/é.txt"), PathBuf::from("/x")];
        let list: String = paths.iter().map(|p| format!("{}\r\n", uri(p))).collect();
        assert_eq!(parse_uris(&format!("# comment\r\n{list}http://example.org/\r\n")), paths);
    }
}
