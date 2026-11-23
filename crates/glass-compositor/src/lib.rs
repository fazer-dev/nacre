//! glass-compositor: a Wayland compositor core that hosts external clients inside the glass shell.
//!
//! Clients (xdg toplevels backed by wl_shm buffers) appear as glass windows; their pixels are copied into
//! the shell's `Desktop`, which draws, moves, resizes and closes them like native windows. Pointer and
//! keyboard input is forwarded to the client under the pointer / in focus.
//!
//! Frontends (nested winit window, headless tests) drive `pump`, `render_frame` and the input methods.
//! Limits (see docs): wl_shm only (no dmabuf/GL clients), no popups, no clipboard, one output.
use glass_shell::desktop::{Desktop, ShellEvent};
use glass_ui::{Canvas, Settings};
use smithay::{
    backend::input::{Axis, AxisSource, ButtonState, KeyState},
    delegate_compositor, delegate_data_device, delegate_output, delegate_seat, delegate_shm, delegate_tablet_manager, delegate_xdg_shell,
    input::{
        keyboard::{FilterResult, Keycode, XkbConfig},
        pointer::{AxisFrame, ButtonEvent, MotionEvent},
        Seat, SeatHandler, SeatState,
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::{wl_buffer, wl_callback::WlCallback, wl_seat, wl_shm, wl_surface::WlSurface},
            Client, Display, DisplayHandle, ListeningSocket,
        },
    },
    utils::{Serial, Transform, SERIAL_COUNTER},
    wayland::{
        buffer::BufferHandler,
        compositor::{with_states, BufferAssignment, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes},
        output::{OutputHandler, OutputManagerState},
        shell::xdg::{PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState, XdgToplevelSurfaceData},
        selection::{
            data_device::{ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler},
            SelectionHandler,
        },
        shm::{with_buffer_contents, ShmHandler, ShmState},
        tablet_manager::{TabletManagerState, TabletSeatHandler},
    },
};
use std::sync::Arc;
use std::time::Instant;

const BTN_LEFT: u32 = 0x110;

/// Things clients did, queued by protocol handlers and applied to the Desktop in `pump`.
enum ClientEvent {
    NewWindow { id: u32, title: String },
    Title { id: u32, title: String },
    AppId { id: u32, app_id: String },
    Buffer { id: u32, w: u32, h: u32, rgba: Vec<u8> },
    Gone { id: u32 },
}

struct Ext {
    id: u32,
    toplevel: ToplevelSurface,
}

#[derive(Default)]
pub struct ClientState {
    compositor_state: CompositorClientState,
}
impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

pub struct State {
    dh: DisplayHandle,
    compositor_state: CompositorState,
    xdg_shell_state: XdgShellState,
    shm_state: ShmState,
    output_manager_state: OutputManagerState,
    data_device_state: DataDeviceState,
    tablet_state: TabletManagerState,
    seat_state: SeatState<State>,
    seat: Seat<State>,
    _output: Output,
    toplevels: Vec<Ext>,
    next_id: u32,
    events: Vec<ClientEvent>,
    frame_callbacks: Vec<WlCallback>,
    start: Instant,
    kbd_focus: Option<u32>,
    /// Human-readable protocol log (kept for evidence).
    pub log: Vec<String>,
}

impl State {
    fn time_ms(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }
    fn id_of(&self, s: &WlSurface) -> Option<u32> {
        self.toplevels.iter().find(|e| e.toplevel.wl_surface() == s).map(|e| e.id)
    }
    fn surface_of(&self, id: u32) -> Option<WlSurface> {
        self.toplevels.iter().find(|e| e.id == id).map(|e| e.toplevel.wl_surface().clone())
    }
    fn app_id_of(s: &WlSurface) -> String {
        with_states(s, |st| st.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())).unwrap_or_default()
    }
    fn title_of(s: &WlSurface) -> String {
        with_states(s, |st| st.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone())).unwrap_or_default()
    }
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor_state
    }
    fn commit(&mut self, surface: &WlSurface) {
        let Some(id) = self.id_of(surface) else { return };
        // initial configure is mandatory before the client may attach a buffer
        if let Some(e) = self.toplevels.iter().find(|e| e.id == id) {
            let sent = with_states(surface, |st| st.data_map.get::<XdgToplevelSurfaceData>().map(|d| d.lock().unwrap().initial_configure_sent).unwrap_or(true));
            if !sent {
                e.toplevel.send_configure();
            }
        }
        // take the pending buffer + frame callbacks
        let (assign, callbacks) = with_states(surface, |st| {
            let mut guard = st.cached_state.get::<SurfaceAttributes>();
            let cur = guard.current();
            (cur.buffer.take(), std::mem::take(&mut cur.frame_callbacks))
        });
        self.frame_callbacks.extend(callbacks);
        if let Some(BufferAssignment::NewBuffer(buf)) = assign {
            let copied = with_buffer_contents(&buf, |ptr, len, d| {
                let (w, h, stride, off) = (d.width.max(0) as usize, d.height.max(0) as usize, d.stride.max(0) as usize, d.offset.max(0) as usize);
                if w == 0 || h == 0 || off + stride * (h - 1) + w * 4 > len {
                    return None;
                }
                let opaque = matches!(d.format, wl_shm::Format::Xrgb8888);
                if !matches!(d.format, wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888) {
                    return None;
                }
                let src = unsafe { std::slice::from_raw_parts(ptr, len) };
                let mut out = vec![0u8; w * h * 4];
                for y in 0..h {
                    for x in 0..w {
                        let s = off + y * stride + x * 4; // little-endian ARGB: B G R A
                        let o = (y * w + x) * 4;
                        out[o] = src[s + 2];
                        out[o + 1] = src[s + 1];
                        out[o + 2] = src[s];
                        out[o + 3] = if opaque { 255 } else { src[s + 3] };
                    }
                }
                Some((w as u32, h as u32, out))
            });
            buf.release();
            match copied {
                Ok(Some((w, h, rgba))) => self.events.push(ClientEvent::Buffer { id, w, h, rgba }),
                other => self.log.push(format!("unsupported or invalid buffer for window {id}: {:?}", other.map(|o| o.map(|_| ())))),
            }
        }
    }
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}
impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}
impl OutputHandler for State {}
impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;
    fn seat_state(&mut self) -> &mut SeatState<State> {
        &mut self.seat_state
    }
}
impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let id = self.next_id;
        self.next_id += 1;
        surface.with_pending_state(|s| {
            s.states.set(xdg_toplevel::State::Activated);
        });
        let title = State::title_of(surface.wl_surface());
        self.log.push(format!("new toplevel id={id} title='{title}'"));
        self.toplevels.push(Ext { id, toplevel: surface });
        let app_id = State::app_id_of(self.toplevels.last().unwrap().toplevel.wl_surface());
        self.events.push(ClientEvent::NewWindow { id, title });
        if !app_id.is_empty() {
            self.events.push(ClientEvent::AppId { id, app_id });
        }
    }
    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        if let Some(id) = self.id_of(surface.wl_surface()) {
            let app_id = State::app_id_of(surface.wl_surface());
            self.events.push(ClientEvent::AppId { id, app_id });
        }
    }
    fn title_changed(&mut self, surface: ToplevelSurface) {
        if let Some(id) = self.id_of(surface.wl_surface()) {
            let title = State::title_of(surface.wl_surface());
            self.events.push(ClientEvent::Title { id, title });
        }
    }
    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if let Some(id) = self.id_of(surface.wl_surface()) {
            self.log.push(format!("toplevel destroyed id={id}"));
            self.toplevels.retain(|e| e.id != id);
            if self.kbd_focus == Some(id) {
                self.kbd_focus = None;
            }
            self.events.push(ClientEvent::Gone { id });
        }
    }
    fn new_popup(&mut self, _surface: PopupSurface, _positioner: PositionerState) {
        self.log.push("popup requested (unsupported, ignored)".into());
    }
    fn grab(&mut self, _surface: PopupSurface, _seat: wl_seat::WlSeat, _serial: Serial) {}
    fn reposition_request(&mut self, _surface: PopupSurface, _positioner: PositionerState, _token: u32) {}
}
// Clipboard/drag-and-drop globals exist so clients that require them start; they are not wired to the shell yet.
impl SelectionHandler for State {
    type SelectionUserData = ();
}
impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}
impl ClientDndGrabHandler for State {}
impl ServerDndGrabHandler for State {}
impl TabletSeatHandler for State {}
delegate_data_device!(State);
delegate_tablet_manager!(State);
delegate_compositor!(State);
delegate_shm!(State);
delegate_xdg_shell!(State);
delegate_seat!(State);
delegate_output!(State);

pub struct Compositor {
    display: Display<State>,
    pub state: State,
    listener: ListeningSocket,
    pub socket_name: String,
    pub desktop: Desktop,
    pub canvas: Canvas,
    /// Something changed since the last drawn frame (input, client commit, shell event, resize).
    dirty: bool,
    was_animating: bool,
    /// Frames actually drawn (idle frames are skipped).
    pub frames_drawn: u64,
    last_ptr: (f32, f32),
}

impl Compositor {
    /// `socket`: fixed socket name, or None to pick the first free `glass-wayland-N`.
    pub fn new(w: u32, h: u32, settings: Settings, socket: Option<&str>) -> Result<Compositor, String> {
        let display: Display<State> = Display::new().map_err(|e| e.to_string())?;
        let dh = display.handle();
        let listener = match socket {
            Some(n) => ListeningSocket::bind(n),
            None => ListeningSocket::bind_auto("glass-wayland", 0..32),
        }
        .map_err(|e| format!("cannot create wayland socket (is XDG_RUNTIME_DIR set?): {e}"))?;
        let socket_name = listener.socket_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&dh, "glass-seat");
        seat.add_keyboard(XkbConfig::default(), 400, 30).map_err(|e| format!("keyboard: {e:?}"))?;
        seat.add_pointer();
        let output = Output::new("glass-0".into(), PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "Glass".into(), model: "Nested".into() });
        output.create_global::<State>(&dh);
        let mode = Mode { size: (w as i32, h as i32).into(), refresh: 60_000 };
        output.change_current_state(Some(mode), Some(Transform::Normal), Some(Scale::Integer(1)), Some((0, 0).into()));
        output.set_preferred(mode);
        let state = State {
            compositor_state: CompositorState::new::<State>(&dh),
            xdg_shell_state: XdgShellState::new::<State>(&dh),
            shm_state: ShmState::new::<State>(&dh, vec![]),
            output_manager_state: OutputManagerState::new_with_xdg_output::<State>(&dh),
            data_device_state: DataDeviceState::new::<State>(&dh),
            tablet_state: TabletManagerState::new::<State>(&dh),
            seat_state,
            seat,
            _output: output,
            dh,
            toplevels: vec![],
            next_id: 1,
            events: vec![],
            frame_callbacks: vec![],
            start: Instant::now(),
            kbd_focus: None,
            log: vec![],
        };
        let _ = (&state.output_manager_state, &state.tablet_state);
        let mut desktop = Desktop::new(w, h, settings);
        desktop.external_launch = true;
        desktop.refresh_installed();
        // GLASS_SERVICES=fake gives tests/screenshots a deterministic machine (never touches the real one)
        let backend: Box<dyn glass_shell::services::Backend> = if std::env::var("GLASS_SERVICES").map(|v| v == "fake").unwrap_or(false) {
            Box::new(glass_shell::services::FakeBackend::new(Default::default()))
        } else {
            Box::new(glass_shell::services::SystemBackend::new())
        };
        desktop.attach_services(glass_shell::services::Services::start(backend));
        Ok(Compositor { display, state, listener, socket_name, desktop, canvas: Canvas::new(w, h), dirty: true, was_animating: false, frames_drawn: 0, last_ptr: (-1.0, -1.0) })
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if (w as f32, h as f32) != (self.canvas.width(), self.canvas.height()) {
            self.dirty = true;
        }
        self.canvas.resize(w, h);
        self.desktop.resize(w, h);
    }
    /// Request a redraw on the next `render_frame` (call after changing `desktop` directly).
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// Accept clients, process their requests, apply them to the shell, and deliver shell events to clients.
    pub fn pump(&mut self) {
        while let Ok(Some(stream)) = self.listener.accept() {
            if let Err(e) = self.display.handle().insert_client(stream, Arc::new(ClientState::default())) {
                self.state.log.push(format!("insert_client failed: {e}"));
            }
        }
        let _ = self.display.dispatch_clients(&mut self.state);
        self.dirty |= self.desktop.poll_services();
        let events: Vec<ClientEvent> = self.state.events.drain(..).collect();
        self.dirty |= !events.is_empty();
        for ev in events {
            match ev {
                ClientEvent::NewWindow { id, title } => {
                    // No size in the first configure: the client picks its own size, and the window follows its first buffer.
                    self.desktop.add_external(id, &title);
                }
                ClientEvent::Title { id, title } => self.desktop.set_external_title(id, &title),
                ClientEvent::AppId { id, app_id } => self.desktop.set_external_app_id(id, &app_id),
                ClientEvent::Buffer { id, w, h, rgba } => self.desktop.update_external(id, w, h, rgba),
                ClientEvent::Gone { id } => self.desktop.remove_external(id),
            }
        }
        let shell_events: Vec<ShellEvent> = self.desktop.events.drain(..).collect();
        self.dirty |= !shell_events.is_empty();
        for ev in shell_events {
            match ev {
                ShellEvent::Configure { id, w, h } => {
                    if let Some(e) = self.state.toplevels.iter().find(|e| e.id == id) {
                        e.toplevel.with_pending_state(|s| s.size = Some((w as i32, h as i32).into()));
                        e.toplevel.send_configure();
                        self.state.log.push(format!("configure id={id} {w}x{h}"));
                    }
                }
                ShellEvent::Launch { argv } => {
                    let Some((prog, args)) = argv.split_first() else { continue };
                    let mut cmd = std::process::Command::new(prog);
                    glass_shell::links::apply_env(&mut cmd);
                    match cmd
                        .args(args)
                        .env("WAYLAND_DISPLAY", &self.socket_name)
                        .env_remove("DISPLAY")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                    {
                        Ok(mut child) => {
                            self.state.log.push(format!("launched {argv:?}"));
                            std::thread::spawn(move || {
                                let _ = child.wait(); // reap
                            });
                        }
                        Err(e) => {
                            self.state.log.push(format!("launch failed {argv:?}: {e}"));
                            self.desktop.notify("Can't start application", &format!("{prog}: {e}"));
                        }
                    }
                }
                ShellEvent::Close { id } => {
                    if let Some(e) = self.state.toplevels.iter().find(|e| e.id == id) {
                        e.toplevel.send_close();
                        self.state.log.push(format!("close requested id={id}"));
                    }
                }
            }
        }
        let _ = self.display.flush_clients();
    }

    /// Draw one frame, keep keyboard focus on the top external window, and release frame callbacks.
    pub fn render_frame(&mut self, dt_ms: f32) -> bool {
        self.render_inner(dt_ms, false).unwrap_or(false)
    }
    /// GPU path: like `render_frame`, but records layers (take them with `take_layers`) instead of rasterizing glass.
    /// Returns None when nothing changed (idle), otherwise Some(still animating).
    pub fn render_scene(&mut self, dt_ms: f32) -> Option<bool> {
        self.render_inner(dt_ms, true)
    }
    pub fn take_layers(&mut self) -> Vec<glass_ui::canvas::Layer> {
        std::mem::take(&mut self.canvas.layers)
    }
    fn render_inner(&mut self, dt_ms: f32, record: bool) -> Option<bool> {
        if !self.dirty && !self.was_animating {
            // idle: nothing to draw, but clients waiting for a frame callback must not stall
            let t = self.state.time_ms();
            for cb in self.state.frame_callbacks.drain(..) {
                cb.done(t);
            }
            let _ = self.display.flush_clients();
            return None;
        }
        self.dirty = false;
        self.frames_drawn += 1;
        if record {
            self.canvas.begin_recording();
        } else {
            self.canvas.recording = false;
        }
        let animating = self.desktop.frame(dt_ms, &mut self.canvas);
        if record {
            self.canvas.end_layer();
        }
        self.was_animating = animating;
        let want = if self.desktop.launcher_open { None } else { self.desktop.top_external() };
        if want != self.state.kbd_focus {
            let surface = want.and_then(|id| self.state.surface_of(id));
            if let Some(kbd) = self.state.seat.get_keyboard() {
                kbd.set_focus(&mut self.state, surface, SERIAL_COUNTER.next_serial());
            }
            self.state.kbd_focus = want;
        }
        let t = self.state.time_ms();
        for cb in self.state.frame_callbacks.drain(..) {
            cb.done(t);
        }
        let _ = self.display.flush_clients();
        Some(animating || !self.state.frame_callbacks.is_empty())
    }

    // ---- input from the frontend ----
    pub fn pointer_move(&mut self, x: f32, y: f32) {
        if (x, y) != self.last_ptr {
            self.dirty = true;
            self.last_ptr = (x, y);
        }
        self.desktop.pointer_move(x, y);
        let focus = self.desktop.external_under(x, y).and_then(|(id, lx, ly)| {
            self.state.surface_of(id).map(|s| (s, smithay::utils::Point::from(((x - lx) as f64, (y - ly) as f64))))
        });
        let t = self.state.time_ms();
        if let Some(ptr) = self.state.seat.get_pointer() {
            ptr.motion(&mut self.state, focus, &MotionEvent { location: (x as f64, y as f64).into(), serial: SERIAL_COUNTER.next_serial(), time: t });
            ptr.frame(&mut self.state);
        }
    }
    /// Mouse wheel / touchpad scroll: `lines` > 0 scrolls content down. Shell pages scroll themselves; hosted apps
    /// under the pointer get a Wayland axis event.
    pub fn wheel(&mut self, lines: f32) {
        self.dirty = true;
        if self.desktop.wheel(lines) {
            return;
        }
        let over_client = self.desktop.external_under(self.last_ptr.0, self.last_ptr.1).is_some();
        if over_client {
            let t = self.state.time_ms();
            if let Some(ptr) = self.state.seat.get_pointer() {
                let frame = AxisFrame::new(t).source(AxisSource::Wheel).value(Axis::Vertical, lines as f64 * 15.0).v120(Axis::Vertical, (lines * 120.0) as i32);
                ptr.axis(&mut self.state, frame);
                ptr.frame(&mut self.state);
            }
        }
    }
    pub fn pointer_button(&mut self, down: bool) {
        self.dirty = true;
        self.desktop.pointer_button(down);
        let t = self.state.time_ms();
        if let Some(ptr) = self.state.seat.get_pointer() {
            let state = if down { ButtonState::Pressed } else { ButtonState::Released };
            ptr.button(&mut self.state, &ButtonEvent { button: BTN_LEFT, state, serial: SERIAL_COUNTER.next_serial(), time: t });
            ptr.frame(&mut self.state);
        }
    }
    /// Force the next frame to be drawn (used when the shell state changed outside a normal input path).
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }
    /// Right button: shell pop-ups (taskbar / launcher menus) first; otherwise the client under the pointer gets BTN_RIGHT.
    pub fn pointer_button_right(&mut self, down: bool) {
        self.dirty = true;
        let over_client = self.desktop.external_under(self.last_ptr.0, self.last_ptr.1).is_some();
        if !over_client {
            self.desktop.pointer_button_right(down);
            return;
        }
        let t = self.state.time_ms();
        if let Some(ptr) = self.state.seat.get_pointer() {
            let state = if down { ButtonState::Pressed } else { ButtonState::Released };
            ptr.button(&mut self.state, &ButtonEvent { button: 0x111, state, serial: SERIAL_COUNTER.next_serial(), time: t });
            ptr.frame(&mut self.state);
        }
    }
    /// Forward a key (Linux evdev code, e.g. KEY_A = 30) to the focused client.
    pub fn key(&mut self, evdev: u32, pressed: bool) {
        self.dirty = true;
        let t = self.state.time_ms();
        if let Some(kbd) = self.state.seat.get_keyboard() {
            let st = if pressed { KeyState::Pressed } else { KeyState::Released };
            kbd.input::<(), _>(&mut self.state, Keycode::new(evdev + 8), st, SERIAL_COUNTER.next_serial(), t, |_, _, _| FilterResult::Forward);
        }
        let _ = self.display.flush_clients();
    }
    /// True when the keyboard should go to a client rather than the shell.
    pub fn keyboard_goes_to_client(&self) -> bool {
        !self.desktop.launcher_open && self.desktop.top_external().is_some()
    }
    pub fn display_handle(&self) -> &DisplayHandle {
        &self.state.dh
    }
}
