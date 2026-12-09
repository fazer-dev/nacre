//! glass-compositor: a Wayland compositor core that hosts external clients inside the glass shell.
//!
//! Clients (xdg toplevels backed by wl_shm buffers) appear as glass windows; their pixels are copied into
//! the shell's `Desktop`, which draws, moves, resizes and closes them like native windows. Pointer and
//! keyboard input is forwarded to the client under the pointer / in focus.
//!
//! Frontends (nested winit window, headless tests) drive `pump`, `render_frame` and the input methods.
//! Limits (see docs): wl_shm only (no dmabuf/GL clients), no popups, no clipboard, one output.
pub mod gl;
pub mod record;
pub mod script;
pub mod times;
pub mod startup;
mod keys;
pub use keys::HostKey;
pub mod kms;
pub mod kms_gl;
pub mod pointer;
mod protocols;
mod surfaces;
pub mod clipboard;
mod xwayland;
mod xtray;
use smithay::{reexports::calloop::EventLoop, wayland::xwayland_shell::XWaylandShellState, xwayland::X11Wm};
use smithay::delegate_xwayland_shell;
use glass_shell::desktop::{Desktop, PopupImg, ShellEvent};
pub use surfaces::Pix;
use surfaces::{blit_over, crop, density, read_dmabuf, read_shm, resample, root_of, tree_bottom_up};
use smithay::wayland::viewporter::ViewportCachedState;
use smithay::backend::renderer::utils::{on_commit_buffer_handler, with_renderer_surface_state};
use std::collections::HashMap;
use glass_ui::{Canvas, Settings};
use smithay::utils::IsAlive;
use smithay::{
    backend::input::{Axis, AxisSource, ButtonState, KeyState},
    delegate_compositor, delegate_cursor_shape, delegate_data_device, delegate_idle_inhibit, delegate_output, delegate_pointer_constraints, delegate_primary_selection,
    delegate_relative_pointer, delegate_seat, delegate_shm, delegate_tablet_manager, delegate_xdg_activation, delegate_xdg_decoration, delegate_xdg_shell,
    delegate_data_control,
    desktop::{PopupKind, PopupManager},
    input::{
        keyboard::{FilterResult, Keycode, XkbConfig},
        pointer::{AxisFrame, ButtonEvent, CursorImageStatus, CursorImageSurfaceData, MotionEvent, RelativeMotionEvent},
        Seat, SeatHandler, SeatState,
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecoMode,
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason, ObjectId},
            protocol::{wl_buffer, wl_callback::WlCallback, wl_seat, wl_surface::WlSurface},
            Client, Display, DisplayHandle, ListeningSocket, Resource,
        },
    },
    utils::{Serial, Transform, SERIAL_COUNTER},
    wayland::{
        buffer::BufferHandler,
        compositor::{with_states, BufferAssignment, CompositorClientState, CompositorHandler, CompositorState, RectangleKind, SurfaceAttributes},
        cursor_shape::CursorShapeManagerState,
        dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        idle_inhibit::{IdleInhibitHandler, IdleInhibitManagerState},
        output::{OutputHandler, OutputManagerState},
        pointer_constraints::{with_pointer_constraint, PointerConstraintsHandler, PointerConstraintsState},
        relative_pointer::RelativePointerManagerState,
        shell::xdg::{
            decoration::{XdgDecorationHandler, XdgDecorationState},
            PopupSurface, PositionerState, SurfaceCachedState, ToplevelSurface, XdgShellHandler, XdgShellState, XdgToplevelSurfaceData,
        },
        selection::{
            data_device::{request_data_device_client_selection, set_data_device_focus, set_data_device_selection, SelectionRequestError, ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler},
            primary_selection::{set_primary_focus, PrimarySelectionHandler, PrimarySelectionState},
            wlr_data_control::{DataControlHandler, DataControlState},
            SelectionHandler, SelectionTarget,
        },
        shm::{ShmHandler, ShmState},
        tablet_manager::{TabletManagerState, TabletSeatHandler},
        xdg_activation::{XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData},
    },
};
use std::sync::Arc;
use std::time::Instant;

const BTN_LEFT: u32 = 0x110;

/// Things clients did, queued by protocol handlers and applied to the Desktop in `pump`.
enum ClientEvent {
    /// A drag between windows began or ended.
    Dragging(bool),
    NewWindow { id: u32, title: String },
    Title { id: u32, title: String },
    AppId { id: u32, app_id: String },
    /// An X11 window asked for this size.
    XSize { id: u32, w: u32, h: u32 },
    Pid { id: u32, pid: u32 },
    Buffer { id: u32, w: u32, h: u32, rgba: Vec<u8>, scale: f32 },
    /// GPU compositing: the window's content is the surfaces behind `key` (`w`x`h` buffer pixels).
    GpuBuffer { id: u32, key: u64, w: u32, h: u32, scale: f32 },
    /// The window is (or stopped being) completely solid.
    Opaque { id: u32, on: bool },
    Gone { id: u32 },
    /// The window draws its own decorations (it never asked for server-side ones).
    Csd { id: u32, on: bool },
    MoveRequest { id: u32 },
    ResizeRequest { id: u32 },
    Fullscreen { id: u32, on: bool },
    /// Fullscreen on the screen with this name.
    FullscreenOn { id: u32, screen: String },
    Maximize { id: u32, on: bool },
    Minimize { id: u32 },
    Activate { id: u32 },
    Popups { parent: u32, list: Vec<PopupImg> },
    /// The window is an X11 client (Xwayland).
    X11 { id: u32 },
    OrWindow { id: u32, x: i32, y: i32, w: u32, h: u32, rgba: Vec<u8> },
    OrGpuWindow { id: u32, x: i32, y: i32, key: u64, w: u32, h: u32 },
    OrMove { id: u32, x: i32, y: i32 },
    OrGone { id: u32 },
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
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {
        // it may have been the one holding the clipboard
        clipboard::DISCONNECTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// One screen as the display backend drives it.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputDesc {
    pub name: String,
    pub size: (u32, u32),
    pub refresh_mhz: u32,
    pub mm: (u32, u32),
    /// Logical position in the desktop.
    pub position: (i32, i32),
    pub scale: f32,
}

/// What the pointer should look like (clients choose via wl_pointer.set_cursor or the cursor-shape protocol).
#[derive(Clone, Debug, PartialEq)]
pub enum CursorView {
    /// The shell's default arrow (or the named shape).
    Default(Option<String>),
    Hidden,
    /// A client-provided image with its hotspot.
    Image { w: u32, h: u32, rgba: Vec<u8>, hot: (i32, i32), scale: f32 },
}

pub struct State {
    dh: DisplayHandle,
    compositor_state: CompositorState,
    xdg_shell_state: XdgShellState,
    xdg_decoration_state: XdgDecorationState,
    shm_state: ShmState,
    output_manager_state: OutputManagerState,
    data_device_state: DataDeviceState,
    primary_selection_state: PrimarySelectionState,
    data_control_state: DataControlState,
    tablet_state: TabletManagerState,
    relative_pointer_state: RelativePointerManagerState,
    constraints_state: PointerConstraintsState,
    idle_inhibit_state: IdleInhibitManagerState,
    /// Input methods (IBus, Fcitx...): text-input-v3 for apps, input-method-v2 for the engine, virtual-keyboard for engines that type for you.
    #[allow(dead_code)]
    input_method_state: smithay::wayland::input_method::InputMethodManagerState,
    #[allow(dead_code)]
    text_input_state: smithay::wayland::text_input::TextInputManagerState,
    #[allow(dead_code)]
    virtual_keyboard_state: smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState,
    activation_state: XdgActivationState,
    cursor_shape_state: CursorShapeManagerState,
    dmabuf_state: DmabufState,
    /// The linux-dmabuf global (replaced when the GPU compositor takes over).
    dmabuf_global: DmabufGlobal,
    seat_state: SeatState<State>,
    seat: Seat<State>,
    _output: Output,
    out_size: (i32, i32),
    toplevels: Vec<Ext>,
    popups: PopupManager,
    /// Popup surface -> shell id, and the popups that took a grab (dismissed by an outside click).
    popup_ids: HashMap<ObjectId, u32>,
    popup_list: Vec<(u32, PopupSurface)>,
    grabbed_popups: Vec<u32>,
    /// Dialog (transient) window -> the window it belongs to, as last told to the desktop.
    parents: HashMap<u32, u32>,
    /// Pixels of every surface that has a buffer (root surfaces, subsurfaces, popups, cursor images).
    pix: HashMap<ObjectId, Pix>,
    /// Toplevels that created an xdg-decoration object (the others decorate themselves).
    deco: std::collections::HashSet<ObjectId>,
    /// Toplevels that asked for client-side decorations through xdg-decoration (their own title bar, on purpose).
    deco_client: std::collections::HashSet<ObjectId>,
    csd_sent: HashMap<u32, bool>,
    opaque_sent: HashMap<u32, bool>,
    cursor: CursorImageStatus,
    xwm: Option<X11Wm>,
    clips: clipboard::Clips,
    xwayland_shell_state: XWaylandShellState,
    x_wins: Vec<xwayland::XWin>,
    /// wl_surface of an X11 window -> its X11 window id (set when Xwayland associates them)
    x_surface_win: HashMap<ObjectId, u32>,
    xdisplay: Option<u32>,
    /// The hidden windows holding old X11 tray icons.
    tray_holders: Vec<smithay::xwayland::X11Surface>,
    inhibitors: Vec<WlSurface>,
    next_id: u32,
    events: Vec<ClientEvent>,
    /// Apps waiting to be told they may draw again, with the window each belongs to.
    frame_callbacks: Vec<(WlCallback, Option<u32>)>,
    /// Windows nobody can see (minimized): their callbacks come only now and then, so that they do not draw for nothing.
    hidden_ids: Vec<u32>,
    hidden_sent: std::time::Instant,
    start: Instant,
    kbd_focus: Option<u32>,
    /// Human-readable protocol log (kept for evidence). Only the newest lines are kept: a session runs for weeks.
    pub log: Vec<String>,
    /// The GPU compositor, when there is one (otherwise client pixels are copied and composed on the CPU).
    gpu: Option<Box<gl::GpuState>>,
    protocols: Option<protocols::GpuProtocols>,
    /// Viewports and fractional scale, offered by both renderers: apps draw at the screen's own pixels.
    #[allow(dead_code)]
    scaling: (smithay::wayland::viewporter::ViewporterState, smithay::wayland::fractional_scale::FractionalScaleManagerState),
    syncobj: Option<smithay::wayland::drm_syncobj::DrmSyncobjState>,
    /// Windows and pop-ups the shell can place in the GPU scene, by key.
    surface_refs: HashMap<u64, gl::SurfaceRef>,
    surface_keys: HashMap<ObjectId, u64>,
    next_key: u64,
    loop_handle: smithay::reexports::calloop::LoopHandle<'static, State>,
    ui_scale: f64,
}

impl State {
    fn time_ms(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }
    /// Every window that is a dialog of another one (xdg parent, or X11 transient-for), as (dialog, owner).
    fn dialog_pairs(&self) -> Vec<(u32, u32)> {
        let mut out = vec![];
        for e in &self.toplevels {
            if let Some(p) = e.toplevel.parent().and_then(|ps| self.id_of(&ps)) {
                out.push((e.id, p));
            }
        }
        for x in self.x_wins.iter().filter(|x| !x.or) {
            if let Some(p) = x.win.is_transient_for().and_then(|w| self.x_by_win(w)).map(|o| o.id).filter(|p| *p != x.id) {
                out.push((x.id, p));
            }
        }
        out
    }
    fn id_of(&self, s: &WlSurface) -> Option<u32> {
        self.toplevels.iter().find(|e| e.toplevel.wl_surface() == s).map(|e| e.id)
    }
    fn surface_of(&self, id: u32) -> Option<WlSurface> {
        self.toplevels.iter().find(|e| e.id == id).map(|e| e.toplevel.wl_surface().clone()).or_else(|| self.x_by_id(id).and_then(|x| x.win.wl_surface())).or_else(|| self.popup_list.iter().find(|(pid, _)| *pid == id).map(|(_, p)| p.wl_surface().clone()))
    }
    fn app_id_of(s: &WlSurface) -> String {
        with_states(s, |st| st.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())).unwrap_or_default()
    }
    fn title_of(s: &WlSurface) -> String {
        with_states(s, |st| st.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone())).unwrap_or_default()
    }
    /// Take the pending buffer of one surface into the pixel store (and release it: we keep a copy).
    fn ingest(&mut self, surface: &WlSurface) {
        if self.gpu.is_some() {
            return self.ingest_gpu(surface);
        }
        let (assign, callbacks, bscale, src, dst) = with_states(surface, |st| {
            let (src, dst) = {
                let mut view = st.cached_state.get::<ViewportCachedState>();
                let view = view.current();
                (view.src, view.dst)
            };
            let mut guard = st.cached_state.get::<SurfaceAttributes>();
            let cur = guard.current();
            (cur.buffer.take(), std::mem::take(&mut cur.frame_callbacks), cur.buffer_scale.max(1) as f32, src, dst)
        });
        let owner = self.id_of(&root_of(surface));
        self.frame_callbacks.extend(callbacks.into_iter().map(|c| (c, owner)));
        let preferred = self.ui_scale as f32;
        match assign {
            Some(BufferAssignment::NewBuffer(buf)) => {
                let pix = match smithay::wayland::dmabuf::get_dmabuf(&buf) {
                    Ok(d) => read_dmabuf(d),
                    Err(_) => read_shm(&buf, surfaces::ALPHA_IN_X_APPS.contains(&State::app_id_of(&root_of(surface)).as_str())),
                };
                buf.release();
                match pix {
                    Some(mut p) => {
                        // the part of the buffer a viewport selects
                        if let Some(r) = src {
                            let at = |v: f64| (v * bscale as f64).round() as i32;
                            p = crop(&p, at(r.loc.x), at(r.loc.y), at(r.size.w), at(r.size.h)).unwrap_or(p);
                        }
                        // how large it is meant to be: what the viewport says, else what the buffer scale says
                        let units = dst.map(|d| (d.w, d.h)).or_else(|| src.map(|r| (r.size.w.round() as i32, r.size.h.round() as i32)));
                        p.scale = units.map_or(bscale, |u| density((p.w, p.h), u, preferred));
                        self.pix.insert(surface.id(), p);
                    }
                    None => self.log.push("unsupported or invalid buffer (only wl_shm RGB(A)8888 is supported)".to_string()),
                }
            }
            Some(BufferAssignment::Removed) => {
                self.pix.remove(&surface.id());
            }
            // the same picture, perhaps shown at another size
            None => {
                if let (Some(d), Some(p)) = (dst, self.pix.get_mut(&surface.id())) {
                    p.scale = density((p.w, p.h), (d.w, d.h), preferred);
                }
            }
        }
    }
    /// GPU compositing: smithay holds the buffer (and imports it when drawing). Pixels are copied only where the shell
    /// itself needs them: Glass's own see-through apps and pointer images. A fullscreen window of ours has nothing to
    /// show through it (its premultiplied pixels over black look the same as the colours alone), so the GPU draws it
    /// like any other: the installer and first-start setup never have a screenful of pixels copied by the processor.
    fn ingest_gpu(&mut self, surface: &WlSurface) {
        let callbacks = with_states(surface, |st| std::mem::take(&mut st.cached_state.get::<SurfaceAttributes>().current().frame_callbacks));
        let owner = self.id_of(&root_of(surface));
        self.frame_callbacks.extend(callbacks.into_iter().map(|c| (c, owner)));
        let role = smithay::wayland::compositor::get_role(surface);
        // looked up before the surface's state is locked below (the root may be this very surface)
        let alpha_in_x = surfaces::ALPHA_IN_X_APPS.contains(&State::app_id_of(&root_of(surface)).as_str());
        let root = root_of(surface);
        let fullscreen = self.toplevels.iter().any(|e| e.toplevel.wl_surface() == &root && e.toplevel.current_state().states.contains(xdg_toplevel::State::Fullscreen));
        let wants_pixels = role == Some("cursor_image") || alpha_in_x && !fullscreen;
        let preferred = self.ui_scale as f32;
        let state = with_renderer_surface_state(surface, |s| {
            let buffer = s.buffer()?;
            let view = s.view()?;
            let scale = s.buffer_scale().max(1);
            let pixels = if wants_pixels { read_shm(buffer, alpha_in_x).or_else(|| smithay::wayland::dmabuf::get_dmabuf(buffer).ok().and_then(read_dmabuf)) } else { None };
            let pixels = pixels.map(|mut p| {
                p.scale = density((p.w, p.h), (view.dst.w, view.dst.h), preferred);
                p
            });
            Some(pixels.unwrap_or(Pix { w: (view.dst.w * scale).max(0) as u32, h: (view.dst.h * scale).max(0) as u32, rgba: vec![], scale: scale as f32 }))
        })
        .flatten();
        match state {
            Some(p) => {
                self.pix.insert(surface.id(), p);
            }
            None => {
                self.pix.remove(&surface.id());
            }
        }
    }
    /// The key under which the shell refers to this surface tree in the GPU scene.
    fn key_for(&mut self, root: &WlSurface, origin: (i32, i32), size: (i32, i32)) -> u64 {
        let next = &mut self.next_key;
        let key = *self.surface_keys.entry(root.id()).or_insert_with(|| {
            *next += 1;
            *next
        });
        self.surface_refs.insert(key, gl::SurfaceRef { surface: root.clone(), origin, size });
        key
    }
    fn forget_surface(&mut self, surface: &WlSurface) {
        self.pix.remove(&surface.id());
        if let Some(k) = self.surface_keys.remove(&surface.id()) {
            self.surface_refs.remove(&k);
        }
    }
    /// A surface whose content the GPU draws (everything but Glass's own apps, whose pixels the shell composes).
    fn gpu_drawn(&self, root: &WlSurface) -> bool {
        self.gpu.is_some() && self.pix.get(&root.id()).is_some_and(|p| p.rgba.is_empty())
    }
    /// The window geometry an app reported (xdg_surface.set_window_geometry): the part of its buffer that is the window
    /// itself, without client-side shadow margins. (0,0)-origin and the whole buffer when it did not report one.
    fn geometry_of(&self, s: &WlSurface) -> Option<(i32, i32, i32, i32)> {
        with_states(s, |st| {
            let mut g = st.cached_state.get::<SurfaceCachedState>();
            g.current().geometry.map(|r| (r.loc.x, r.loc.y, r.size.w, r.size.h))
        })
    }
    /// Composite a surface and its subsurfaces into one image the size of the root buffer.
    fn composite(&self, root: &WlSurface) -> Option<Pix> {
        let base = self.pix.get(&root.id())?;
        let list = tree_bottom_up(root);
        if list.len() <= 1 {
            return Some(base.clone());
        }
        let mut out = Pix { w: base.w, h: base.h, rgba: vec![0; base.rgba.len()], scale: base.scale };
        for (s, (ox, oy)) in list {
            if let Some(p) = self.pix.get(&s.id()) {
                let at = |v: i32| (v as f32 * base.scale).round() as i32;
                let (w, h) = p.logical();
                let (w, h) = (at(w).max(1) as u32, at(h).max(1) as u32);
                if p.w.abs_diff(w) <= 1 && p.h.abs_diff(h) <= 1 {
                    blit_over(&mut out, p, at(ox), at(oy));
                } else {
                    blit_over(&mut out, &resample(p, w, h, base.scale), at(ox), at(oy));
                }
            }
        }
        Some(out)
    }
    /// Did the app say its whole window is solid (wl_surface.set_opaque_region covering its geometry)?
    fn declared_opaque(&self, root: &WlSurface) -> bool {
        let Some(p) = self.pix.get(&root.id()) else { return false };
        let (w, h) = p.logical();
        let (x, y, w, h) = self.geometry_of(root).filter(|g| g.2 > 0 && g.3 > 0).unwrap_or((0, 0, w, h));
        with_states(root, |st| {
            let mut a = st.cached_state.get::<SurfaceAttributes>();
            let Some(region) = a.current().opaque_region.as_ref() else { return false };
            let whole = region.rects.iter().any(|(kind, r)| matches!(kind, RectangleKind::Add) && r.loc.x <= x && r.loc.y <= y && r.loc.x.saturating_add(r.size.w) >= x + w && r.loc.y.saturating_add(r.size.h) >= y + h);
            whole && !region.rects.iter().any(|(kind, _)| matches!(kind, RectangleKind::Subtract))
        })
    }
    /// After any commit below `toplevel`: send its image and the images of its popups to the shell.
    fn publish(&mut self, id: u32, root: &WlSurface) {
        let csd = !self.deco.contains(&root.id()) || self.deco_client.contains(&root.id());
        if self.csd_sent.get(&id) != Some(&csd) {
            self.csd_sent.insert(id, csd);
            self.events.push(ClientEvent::Csd { id, on: csd });
        }
        // subsurfaces are ingested first (their state may have been applied by the parent's commit)
        for (s, _) in tree_bottom_up(root) {
            self.ingest(&s);
        }
        // pixels on the GPU cannot be looked at cheaply: take the app's word. Copied pixels are looked at instead
        // (Glass's own apps declare themselves solid while drawing see-through pixels).
        let mut solid = false;
        if self.gpu_drawn(root) {
            solid = self.declared_opaque(root);
            let p = &self.pix[&root.id()];
            let ((full_w, full_h), sc) = (p.logical(), p.scale);
            // only the window geometry (apps with client-side shadows draw a margin around the window)
            let (x, y, w, h) = self.geometry_of(root).filter(|g| g.2 > 0 && g.3 > 0).unwrap_or((0, 0, full_w, full_h));
            let key = self.key_for(root, (x, y), (w, h));
            self.events.push(ClientEvent::GpuBuffer { id, key, w: (w as f32 * sc).round() as u32, h: (h as f32 * sc).round() as u32, scale: sc });
        } else if let Some(img) = self.composite(root) {
            // show only the window geometry: apps with client-side shadows draw a margin around the window
            let sc = img.scale;
            let (full_w, full_h) = img.logical();
            let at = |v: i32| (v as f32 * sc).round() as i32;
            // (a window that is its whole buffer is passed on as it is)
            let part = self.geometry_of(root).filter(|g| *g != (0, 0, full_w, full_h));
            let img = match part.and_then(|(x, y, w, h)| crop(&img, at(x), at(y), at(w), at(h))) {
                Some(c) => c,
                None => img,
            };
            // a picture with no see-through pixel anywhere sampled is solid
            solid = sampled_opaque(&img.rgba, img.w, img.h);
            self.events.push(ClientEvent::Buffer { id, w: img.w, h: img.h, rgba: img.rgba, scale: img.scale });
        }
        if self.opaque_sent.get(&id) != Some(&solid) {
            self.opaque_sent.insert(id, solid);
            // after the buffer, so the window exists
            self.events.push(ClientEvent::Opaque { id, on: solid });
        }
        let mut list = vec![];
        for (kind, off) in PopupManager::popups_for_surface(root) {
            let psurf = kind.wl_surface().clone();
            for (s, _) in tree_bottom_up(&psurf) {
                self.ingest(&s);
            }
            let Some(pid) = self.popup_ids.get(&psurf.id()).copied() else { continue };
            let geo = kind.geometry().loc;
            if self.gpu_drawn(&psurf) {
                let p = &self.pix[&psurf.id()];
                let (w, h, sc) = (p.w, p.h, p.scale);
                let key = self.key_for(&psurf, (0, 0), p.logical());
                list.push(PopupImg { id: pid, scale: sc, x: off.x - geo.x, y: off.y - geo.y, w, h, rgba: vec![], gpu: Some(key) });
                continue;
            }
            let Some(img) = self.composite(&psurf) else { continue };
            list.push(PopupImg { id: pid, scale: img.scale, x: off.x - geo.x, y: off.y - geo.y, w: img.w, h: img.h, rgba: img.rgba, gpu: None });
        }
        self.events.push(ClientEvent::Popups { parent: id, list });
    }
    /// Pointer focus for a point inside window `id` (local coordinates): the deepest surface there, with its origin
    /// in the same coordinate space (window content origin = (gx - lx, gy - ly)).
    fn focus_at(&self, id: u32, lx: f32, ly: f32, gx: f32, gy: f32) -> Option<(WlSurface, smithay::utils::Point<f64, smithay::utils::Logical>)> {
        let root = self.surface_of(id)?;
        // window-local coordinates are relative to the window geometry, the buffer starts (geo.x, geo.y) earlier
        let (geo_x, geo_y) = self.geometry_of(&root).map(|g| (g.0, g.1)).unwrap_or((0, 0));
        let (lx, ly) = (lx + geo_x as f32, ly + geo_y as f32);
        let origin = (gx - lx, gy - ly);
        // topmost surface of the tree whose pixels (and input region) contain the point
        let (px, py) = (lx as i32, ly as i32);
        for (surf, (ox, oy)) in tree_bottom_up(&root).into_iter().rev() {
            let Some(p) = self.pix.get(&surf.id()) else { continue };
            let (x, y) = (px - ox, py - oy);
            if x < 0 || y < 0 || x >= p.logical().0 || y >= p.logical().1 {
                continue;
            }
            let in_region = with_states(&surf, |st| {
                let mut g = st.cached_state.get::<SurfaceAttributes>();
                g.current().input_region.as_ref().map(|r| r.contains((x, y))).unwrap_or(true)
            });
            if in_region {
                return Some((surf, (origin.0 as f64 + ox as f64, origin.1 as f64 + oy as f64).into()));
            }
        }
        Some((root, (origin.0 as f64, origin.1 as f64).into()))
    }
    fn client_of(&self, s: &WlSurface) -> Option<Client> {
        self.dh.get_client(s.id()).ok()
    }
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        // Xwayland is a client with its own client data
        if let Some(x) = client.get_data::<smithay::xwayland::XWaylandClientData>() {
            return &x.compositor_state;
        }
        &client.get_data::<ClientState>().unwrap().compositor_state
    }
    fn new_surface(&mut self, surface: &WlSurface) {
        if self.gpu.is_some() {
            State::add_sync_hook(surface);
        }
    }
    fn commit(&mut self, surface: &WlSurface) {
        if self.gpu.is_some() {
            // takes the new buffer into smithay's per-surface state (released when replaced)
            on_commit_buffer_handler::<State>(surface);
        }
        self.popups.commit(surface);
        let root = root_of(surface);
        if let Some(&win) = self.x_surface_win.get(&root.id()) {
            self.publish_x(&root, win);
            return;
        }
        // cursor images are plain surfaces: keep their pixels
        if !matches!(self.cursor, CursorImageStatus::Hidden | CursorImageStatus::Named(_)) {
            if let CursorImageStatus::Surface(cs) = &self.cursor {
                if cs == surface {
                    self.ingest(surface);
                    return;
                }
            }
        }
        if let Some(id) = self.id_of(&root) {
            // initial configure is mandatory before the client may attach a buffer
            let sent = with_states(&root, |st| st.data_map.get::<XdgToplevelSurfaceData>().map(|d| d.lock().unwrap().initial_configure_sent).unwrap_or(true));
            if !sent {
                if let Some(e) = self.toplevels.iter().find(|e| e.id == id) {
                    e.toplevel.send_configure();
                }
            }
            self.publish(id, &root);
        } else if let Some(&pid) = self.popup_ids.get(&root.id()) {
            // the first commit of a popup must be answered with its initial configure
            if let Some(PopupKind::Xdg(x)) = self.popups.find_popup(&root) {
                if !x.is_initial_configure_sent() {
                    let _ = x.send_configure();
                }
            }
            // a popup (or one of its subsurfaces) changed: republish the toplevel it belongs to
            if let Some((_, popup)) = self.popup_list.iter().find(|(i, _)| *i == pid) {
                if let Ok(top) = smithay::desktop::find_popup_root_surface(&PopupKind::Xdg(popup.clone())) {
                    if let Some(tid) = self.id_of(&top) {
                        self.publish(tid, &top);
                    }
                }
            }
        } else {
            // unknown role (drag icon, not-yet-assigned surface): just keep its buffer state consistent
            self.ingest(surface);
        }
    }
    fn destroyed(&mut self, surface: &WlSurface) {
        self.forget_surface(surface);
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
impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }
    fn dmabuf_imported(&mut self, _global: &DmabufGlobal, dmabuf: smithay::backend::allocator::dmabuf::Dmabuf, notifier: ImportNotifier) {
        use smithay::backend::allocator::{Buffer, Fourcc, Modifier};
        if let Some(gpu) = self.gpu.as_mut() {
            if gpu.can_import(&dmabuf) {
                let _ = notifier.successful::<State>();
            } else {
                self.log.push(format!("dmabuf rejected by the GPU: {:?}", dmabuf.format()));
                notifier.failed();
            }
            return;
        }
        let f = dmabuf.format();
        let ok = dmabuf.num_planes() == 1 && f.modifier == Modifier::Linear && matches!(f.code, Fourcc::Argb8888 | Fourcc::Xrgb8888 | Fourcc::Abgr8888 | Fourcc::Xbgr8888);
        if ok {
            let _ = notifier.successful::<State>();
        } else {
            self.log.push(format!("dmabuf rejected: {:?} planes={}", f, dmabuf.num_planes()));
            notifier.failed();
        }
    }
}
smithay::delegate_dmabuf!(State);
impl OutputHandler for State {}
impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;
    fn seat_state(&mut self) -> &mut SeatState<State> {
        &mut self.seat_state
    }
    fn focus_changed(&mut self, seat: &Seat<State>, focused: Option<&WlSurface>) {
        // the clipboard follows keyboard focus
        let client = focused.and_then(|s| self.client_of(s));
        set_data_device_focus(&self.dh, seat, client.clone());
        set_primary_focus(&self.dh, seat, client);
    }
    fn cursor_image(&mut self, _seat: &Seat<State>, image: CursorImageStatus) {
        self.cursor = image;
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
        let pid = {
            let t = self.toplevels.last().unwrap().toplevel.wl_surface().clone();
            smithay::reexports::wayland_server::Resource::client(&t).and_then(|cl| cl.get_credentials(&self.dh).ok()).map(|c| c.pid as u32)
        };
        self.events.push(ClientEvent::NewWindow { id, title });
        if let Some(pid) = pid {
            self.events.push(ClientEvent::Pid { id, pid });
        }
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
            self.forget_surface(surface.wl_surface());
            self.deco.remove(&surface.wl_surface().id());
            self.deco_client.remove(&surface.wl_surface().id());
            self.csd_sent.remove(&id);
            self.opaque_sent.remove(&id);
            self.toplevels.retain(|e| e.id != id);
            if self.kbd_focus == Some(id) {
                self.kbd_focus = None;
            }
            self.events.push(ClientEvent::Gone { id });
        }
    }
    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>) {
        let wanted = output.as_ref().and_then(Output::from_resource).map(|o| o.name());
        if let Some(id) = self.id_of(surface.wl_surface()) {
            let (w, h) = self.out_size;
            surface.with_pending_state(|s| {
                s.states.set(xdg_toplevel::State::Fullscreen);
                s.size = Some((w, h).into());
            });
            surface.send_pending_configure();
            match wanted {
                Some(screen) => self.events.push(ClientEvent::FullscreenOn { id, screen }),
                None => self.events.push(ClientEvent::Fullscreen { id, on: true }),
            }
        }
    }
    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(id) = self.id_of(surface.wl_surface()) {
            surface.with_pending_state(|s| {
                s.states.unset(xdg_toplevel::State::Fullscreen);
            });
            // the shell sends the restored size right away (ShellEvent::Configure)
            self.events.push(ClientEvent::Fullscreen { id, on: false });
        }
    }
    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(id) = self.id_of(surface.wl_surface()) {
            self.events.push(ClientEvent::Maximize { id, on: true });
        }
        surface.send_pending_configure();
    }
    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(id) = self.id_of(surface.wl_surface()) {
            self.events.push(ClientEvent::Maximize { id, on: false });
        }
        surface.send_pending_configure();
    }
    fn move_request(&mut self, surface: ToplevelSurface, _seat: smithay::reexports::wayland_server::protocol::wl_seat::WlSeat, _serial: smithay::utils::Serial) {
        if let Some(id) = self.id_of(surface.wl_surface()) {
            self.events.push(ClientEvent::MoveRequest { id });
        }
    }
    fn resize_request(&mut self, surface: ToplevelSurface, _seat: smithay::reexports::wayland_server::protocol::wl_seat::WlSeat, _serial: smithay::utils::Serial, _edges: xdg_toplevel::ResizeEdge) {
        if let Some(id) = self.id_of(surface.wl_surface()) {
            self.events.push(ClientEvent::ResizeRequest { id });
        }
    }
    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(id) = self.id_of(surface.wl_surface()) {
            self.events.push(ClientEvent::Minimize { id });
        }
    }
    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        let id = self.next_id;
        self.next_id += 1;
        surface.with_pending_state(|s| s.geometry = positioner.get_geometry());
        self.popup_ids.insert(surface.wl_surface().id(), id);
        self.popup_list.push((id, surface.clone()));
        if let Err(e) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            self.log.push(format!("popup tracking failed: {e:?}"));
        }
        self.log.push(format!("popup id={id}"));
    }
    fn grab(&mut self, surface: PopupSurface, _seat: wl_seat::WlSeat, _serial: Serial) {
        if let Some(&id) = self.popup_ids.get(&surface.wl_surface().id()) {
            self.grabbed_popups.push(id);
        }
    }
    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        surface.with_pending_state(|s| {
            s.geometry = positioner.get_geometry();
            s.positioner = positioner;
        });
        surface.send_repositioned(token);
    }
    fn popup_destroyed(&mut self, surface: PopupSurface) {
        if let Some(id) = self.popup_ids.remove(&surface.wl_surface().id()) {
            self.popup_list.retain(|(i, _)| *i != id);
            self.grabbed_popups.retain(|i| *i != id);
            self.forget_surface(surface.wl_surface());
            // republish the parent so the popup disappears
            if let Ok(top) = smithay::desktop::find_popup_root_surface(&PopupKind::Xdg(surface)) {
                if let Some(tid) = self.id_of(&top) {
                    self.events.push(ClientEvent::Popups { parent: tid, list: vec![] });
                    self.publish(tid, &top);
                }
            }
        }
    }
}
/// Chooses how much the glass does so that the graphics keep up. A picture should take the graphics well under a
/// frame; when it takes longer the glass is made lighter, and when it is far under for a long while a fuller one is
/// tried (and given up again, for good measure, if that is too slow).
pub struct GlassGovernor {
    pub tier: u8,
    average: f32,
    pub(crate) changed: std::time::Instant,
    tried_fuller: bool,
    no_more_tries_until: std::time::Instant,
    over: u32,
}
impl GlassGovernor {
    pub fn new() -> GlassGovernor {
        let now = std::time::Instant::now();
        GlassGovernor { tier: 0, average: 0.0, changed: now, tried_fuller: false, no_more_tries_until: now, over: 0 }
    }
    /// One picture cost `ms` of the graphics' time; `budget` is what a frame may spend. True when the tier changed.
    pub fn frame(&mut self, ms: f32, budget: f32) -> bool {
        self.average = if self.average == 0.0 { ms } else { self.average * 0.9 + ms * 0.1 };
        let now = std::time::Instant::now();
        self.over = if self.average > budget { self.over + 1 } else { 0 };
        if self.over >= 30 && self.tier < 2 {
            // too slow: lighter, and a fuller one that was just tried is not tried again for five minutes
            if self.tried_fuller {
                self.no_more_tries_until = now + std::time::Duration::from_secs(300);
            }
            self.set(self.tier + 1, false);
            return true;
        }
        if self.tier > 0 && now >= self.no_more_tries_until && self.changed.elapsed() >= std::time::Duration::from_secs(20) && self.average < budget * 0.3 {
            self.set(self.tier - 1, true);
            return true;
        }
        if self.tried_fuller && self.changed.elapsed() >= std::time::Duration::from_secs(20) {
            self.tried_fuller = false;
        }
        false
    }
    fn set(&mut self, tier: u8, fuller: bool) {
        (self.tier, self.average, self.over, self.tried_fuller, self.changed) = (tier, 0.0, 0, fuller, std::time::Instant::now());
    }
}

/// What a swipe on the touchpad with several fingers does: (fingers, how far sideways, how far down) to the action
/// (an id of `glass_ui::shortcuts`). Three or four fingers; short ones are accidents.
pub fn swipe_action(fingers: u32, dx: f64, dy: f64) -> Option<&'static str> {
    const FAR: f64 = 70.0;
    if !(3..=4).contains(&fingers) {
        return None;
    }
    if dx.abs() >= dy.abs() * 1.2 && dx.abs() >= FAR {
        // the fingers go left: the next desktop comes in from the right
        return Some(if dx < 0.0 { "desktop-next" } else { "desktop-previous" });
    }
    if dy.abs() >= dx.abs() * 1.2 && dy.abs() >= FAR {
        return Some(if dy < 0.0 { "overview" } else { "show-desktop" });
    }
    None
}

/// What a screenshot key asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShotKind {
    /// The whole screen, kept at once.
    Whole,
    /// The screen frozen, then what to keep chosen on it.
    Choose,
}

/// How often an app nobody can see is told it may draw.
const HIDDEN_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// Callbacks to answer now, and those to keep: the ones of hidden windows wait unless it is their turn.
fn split_callbacks<T>(list: Vec<(T, Option<u32>)>, hidden: impl Fn(Option<u32>) -> bool, due: bool) -> (Vec<(T, Option<u32>)>, Vec<(T, Option<u32>)>) {
    list.into_iter().partition(|(_, o)| due || !hidden(*o))
}

/// The engine's popup (the candidate list) is accepted but not drawn yet: composing text works, a candidate window does not.
impl smithay::wayland::input_method::InputMethodHandler for State {
    fn new_popup(&mut self, _surface: smithay::wayland::input_method::PopupSurface) {}
    fn dismiss_popup(&mut self, _surface: smithay::wayland::input_method::PopupSurface) {}
    fn popup_repositioned(&mut self, _surface: smithay::wayland::input_method::PopupSurface) {}
    fn parent_geometry(&self, _parent: &WlSurface) -> smithay::utils::Rectangle<i32, smithay::utils::Logical> {
        smithay::utils::Rectangle::default()
    }
}
impl XdgDecorationHandler for State {
    /// Nacre draws the window frame, so clients are asked to leave theirs out.
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        self.deco.insert(toplevel.wl_surface().id());
        toplevel.with_pending_state(|s| s.decoration_mode = Some(DecoMode::ServerSide));
    }
    /// Apps decide: one that asks to draw its own decorations gets to; one that asks for ours (or says nothing) gets Glass's.
    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: DecoMode) {
        let id = toplevel.wl_surface().id();
        let mode = if mode == DecoMode::ClientSide {
            self.deco_client.insert(id);
            DecoMode::ClientSide
        } else {
            self.deco_client.remove(&id);
            DecoMode::ServerSide
        };
        toplevel.with_pending_state(|s| s.decoration_mode = Some(mode));
        toplevel.send_pending_configure();
    }
    /// No preference: the default, a Glass frame.
    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.deco_client.remove(&toplevel.wl_surface().id());
        toplevel.with_pending_state(|s| s.decoration_mode = Some(DecoMode::ServerSide));
        toplevel.send_pending_configure();
    }
}
// Clipboard, primary selection and drag-and-drop follow keyboard focus (see SeatHandler::focus_changed).
/// Is a premultiplied RGBA picture solid, judging by a grid of its pixels (edges included)?
fn sampled_opaque(rgba: &[u8], w: u32, h: u32) -> bool {
    if w == 0 || h == 0 || rgba.len() < (w as usize * h as usize * 4) {
        return false;
    }
    (0..=24u32).all(|j| (0..=24u32).all(|i| {
        let (x, y) = ((w - 1) * i / 24, (h - 1) * j / 24);
        rgba[(y as usize * w as usize + x as usize) * 4 + 3] == 255
    }))
}
/// The forms of plain text offered and accepted, best first.
const TEXT_MIMES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];
/// How many lines of the protocol log are kept.
pub const LOG_LINES: usize = 2000;
fn trim_log(log: &mut Vec<String>) {
    if log.len() > LOG_LINES {
        // half at a time, so trimming is rare
        log.drain(..log.len() - LOG_LINES / 2);
    }
}
impl SelectionHandler for State {
    /// What the desktop holds as a selection (see `clipboard`).
    type SelectionUserData = clipboard::Held;
    /// An application copied.
    fn new_selection(&mut self, target: SelectionTarget, source: Option<smithay::wayland::selection::SelectionSource>, _seat: Seat<Self>) {
        self.client_selection(target, source.map(|s| s.mime_types()));
    }
    /// An application pastes something the desktop holds.
    fn send_selection(&mut self, target: SelectionTarget, mime: String, fd: std::os::fd::OwnedFd, _seat: Seat<Self>, held: &Self::SelectionUserData) {
        self.serve(target, mime, fd, held);
    }
}
impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}
impl PrimarySelectionHandler for State {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection_state
    }
}
impl DataControlHandler for State {
    fn data_control_state(&self) -> &DataControlState {
        &self.data_control_state
    }
}
impl ClientDndGrabHandler for State {
    fn started(&mut self, _source: Option<smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource>, _icon: Option<WlSurface>, _seat: Seat<Self>) {
        self.events.push(ClientEvent::Dragging(true));
    }
    fn dropped(&mut self, _target: Option<WlSurface>, _validated: bool, _seat: Seat<Self>) {
        self.events.push(ClientEvent::Dragging(false));
    }
}
impl ServerDndGrabHandler for State {}
impl TabletSeatHandler for State {}
impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &smithay::input::pointer::PointerHandle<State>) {
        // a lock/confine is only effective while the pointer is over the surface that asked for it
        if pointer.current_focus().as_ref() == Some(surface) {
            with_pointer_constraint(surface, pointer, |c| {
                if let Some(c) = c {
                    c.activate();
                }
            });
        }
    }
    fn cursor_position_hint(&mut self, _surface: &WlSurface, _pointer: &smithay::input::pointer::PointerHandle<State>, _location: smithay::utils::Point<f64, smithay::utils::Logical>) {}
}
impl IdleInhibitHandler for State {
    fn inhibit(&mut self, surface: WlSurface) {
        self.inhibitors.push(surface);
    }
    fn uninhibit(&mut self, surface: WlSurface) {
        self.inhibitors.retain(|s| s != &surface);
    }
}
impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation_state
    }
    fn request_activation(&mut self, _token: XdgActivationToken, _data: XdgActivationTokenData, surface: WlSurface) {
        if let Some(id) = self.id_of(&surface) {
            self.events.push(ClientEvent::Activate { id });
        }
    }
}
delegate_data_device!(State);
delegate_primary_selection!(State);
delegate_data_control!(State);
delegate_tablet_manager!(State);
delegate_compositor!(State);
delegate_shm!(State);
delegate_xdg_shell!(State);
delegate_xdg_decoration!(State);
delegate_seat!(State);
delegate_output!(State);
delegate_relative_pointer!(State);
delegate_pointer_constraints!(State);
delegate_idle_inhibit!(State);
smithay::delegate_input_method_manager!(State);
smithay::delegate_text_input_manager!(State);
smithay::delegate_virtual_keyboard_manager!(State);
delegate_xdg_activation!(State);
delegate_cursor_shape!(State);
delegate_xwayland_shell!(State);

pub struct Compositor {
    /// The pointer is on a hardware plane (set by the display backend), so it is not part of the drawn frame.
    pub hw_cursor: bool,
    /// When a one-program session last looked at the settings file.
    settings_looked: std::time::Instant,
    display: Display<State>,
    pub state: State,
    listener: ListeningSocket,
    pub socket_name: String,
    pub desktop: Desktop,
    event_loop: EventLoop<'static, State>,
    pub canvas: Canvas,
    /// Something changed since the last drawn frame (input, client commit, shell event, resize).
    dirty: bool,
    was_animating: bool,
    /// The display backend sends frame callbacks itself, when frames reach the screen.
    /// Side buttons whose press the desktop used (their release must not reach an application either).
    desktop_buttons: Vec<u32>,
    pub external_pacing: bool,
    /// Pointer pictures already read from the theme.
    cursors: std::cell::RefCell<std::collections::HashMap<(String, String, u32), Option<glass_ui::cursors::Frame>>>,
    /// One wl_output per screen, when the backend drives several (empty: the single `_output`).
    outputs: Vec<(String, Output, smithay::reexports::wayland_server::backend::GlobalId)>,
    managed_outputs: Vec<OutputDesc>,
    /// Frames actually drawn (idle frames are skipped).
    pub frames_drawn: u64,
    pub times: times::Times,
    /// A screen recording in progress.
    recorder: Option<record::Recorder>,
    last_compose_ms: f32,
    /// Paint the desktop's layers on the graphics chip when the renderer can (`GLASS_RASTER=cpu`: on the processor).
    pub gpu_raster: bool,
    /// Glass quality chosen by the desktop (when Settings says "automatic"): 0 full, 1 reduced, 2 flat; and what it
    /// is based on: a running average of what a picture costs the graphics, when that was last changed, whether a
    /// better one was tried and failed (then it is not tried again for a while).
    glass: GlassGovernor,
    turns: u32,
    /// Steps of the start-up that finish after the first picture (services that talk to other programs): each is asked
    /// every turn until it says it is done.
    late: Vec<Box<dyn FnMut(&mut glass_shell::desktop::Desktop) -> bool>>,
    /// When the pointer first moved without the screen being told yet.
    pointer_since: Option<std::time::Instant>,
    /// Frames made without drawing the desktop again.
    pub frames_composed: u64,
    /// Only what apps show is new; the desktop's own picture stands.
    content: bool,
    /// The layers of the desktop as last drawn for the GPU, and whether the GPU has them.
    kept: (Vec<glass_ui::canvas::Layer>, bool),
    drawn_at: std::time::Instant,
    /// Pointer movement not yet drawn: when it began and when it last went on.
    pointer_stale: Option<(std::time::Instant, std::time::Instant)>,
    last_ptr: (f32, f32),
    logo_down: bool,
    logo_used: bool,
    shot_request: Option<ShotKind>,
    quit: bool,
    mode_request: Option<(u32, u32, u32)>,
    out_scale: i32,
    /// The keyboard settings last applied (layout, variant, options, repeat delay, rate).
    kb_applied: Option<(glass_ui::input::XkbSpec, u32, u32)>,
    /// The X11 tray runs on this compositor's Xwayland.
    xtray_started: bool,
    xtray_presses: Option<std::sync::mpsc::Receiver<xtray::Press>>,
    xtray_waiting: Vec<(xtray::Press, std::time::Instant)>,
    /// The tray click being made: (what, since when, whether the button was sent).
    xtray_click: Option<(xtray::Press, std::time::Instant, bool)>,
    /// Clipboard text on its way to the shell.
    pasting: Option<std::sync::mpsc::Receiver<String>>,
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
        let output = Output::new("glass-0".into(), PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "Nacre".into(), model: "Nested".into() });
        output.create_global::<State>(&dh);
        let mode = Mode { size: (w as i32, h as i32).into(), refresh: 60_000 };
        output.change_current_state(Some(mode), Some(Transform::Normal), Some(Scale::Integer(1)), Some((0, 0).into()));
        output.set_preferred(mode);
        // GPU-rendered clients (Vulkan, EGL) hand over dmabufs. We only advertise LINEAR single-plane RGB formats, which
        // the compositor can read directly; tiled layouts would need GPU import (not done).
        let mut dmabuf_state = DmabufState::new();
        let dmabuf_global = {
            use smithay::backend::allocator::{Format, Fourcc, Modifier};
            let formats = [Fourcc::Argb8888, Fourcc::Xrgb8888, Fourcc::Abgr8888, Fourcc::Xbgr8888].map(|code| Format { code, modifier: Modifier::Linear });
            dmabuf_state.create_global::<State>(&dh, formats)
        };
        let event_loop: EventLoop<'static, State> = EventLoop::try_new().map_err(|e| format!("event loop: {e}"))?;
        let state = State {
            compositor_state: CompositorState::new::<State>(&dh),
            xdg_shell_state: XdgShellState::new::<State>(&dh),
            xdg_decoration_state: XdgDecorationState::new::<State>(&dh),
            shm_state: ShmState::new::<State>(&dh, vec![]),
            output_manager_state: OutputManagerState::new_with_xdg_output::<State>(&dh),
            data_device_state: DataDeviceState::new::<State>(&dh),
            primary_selection_state: PrimarySelectionState::new::<State>(&dh),
            data_control_state: DataControlState::new::<State, _>(&dh, Some(&PrimarySelectionState::new::<State>(&dh)), |_| true),
            tablet_state: TabletManagerState::new::<State>(&dh),
            relative_pointer_state: RelativePointerManagerState::new::<State>(&dh),
            constraints_state: PointerConstraintsState::new::<State>(&dh),
            idle_inhibit_state: IdleInhibitManagerState::new::<State>(&dh),
            input_method_state: smithay::wayland::input_method::InputMethodManagerState::new::<State, _>(&dh, |_| true),
            text_input_state: smithay::wayland::text_input::TextInputManagerState::new::<State>(&dh),
            virtual_keyboard_state: smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState::new::<State, _>(&dh, |_| true),
            activation_state: XdgActivationState::new::<State>(&dh),
            cursor_shape_state: CursorShapeManagerState::new::<State>(&dh),
            dmabuf_state,
            dmabuf_global,
    
            seat_state,
            seat,
            _output: output,
            out_size: (w as i32, h as i32),
            popups: PopupManager::default(),
            popup_ids: HashMap::new(),
            popup_list: vec![],
            grabbed_popups: vec![],
            parents: HashMap::new(),
            pix: HashMap::new(),
            deco: Default::default(),
            deco_client: Default::default(),
            csd_sent: HashMap::new(),
            opaque_sent: HashMap::new(),
            cursor: CursorImageStatus::default_named(),
            xwm: None,
            clips: Default::default(),
            xwayland_shell_state: XWaylandShellState::new::<State>(&dh),
            x_wins: vec![],
            x_surface_win: HashMap::new(),
            xdisplay: None,
            tray_holders: vec![],
            inhibitors: vec![],
            scaling: (smithay::wayland::viewporter::ViewporterState::new::<State>(&dh), smithay::wayland::fractional_scale::FractionalScaleManagerState::new::<State>(&dh)),
            dh,
            toplevels: vec![],
            next_id: 1,
            events: vec![],
            frame_callbacks: vec![],
            hidden_ids: vec![],
            hidden_sent: std::time::Instant::now(),
            start: Instant::now(),
            kbd_focus: None,
            log: vec![],
            gpu: None,
            protocols: None,
            syncobj: None,
            surface_refs: HashMap::new(),
            surface_keys: HashMap::new(),
            next_key: 0,
            loop_handle: event_loop.handle(),
            ui_scale: 1.0,
        };
        let _ = (&state.output_manager_state, &state.tablet_state, &state.xdg_decoration_state, &state.relative_pointer_state, &state.constraints_state, &state.idle_inhibit_state, &state.cursor_shape_state);
        let mut desktop = Desktop::new(w, h, settings);
        // Files, as the picker for the desktop's own settings, opens its window here
        desktop.use_picker(glass_ui::picker::program(), vec![("WAYLAND_DISPLAY".to_string(), socket_name.clone())]);
        if std::env::var("GLASS_NO_WIDGETS").is_err() {
            desktop.load_widgets();
        }
        if std::env::var("GLASS_NO_WIDGETS").is_err() {
            desktop.load_stickies();
        }
        // (tests with stand-in services must not reach the machine's players or sound)
        desktop.media_enabled = std::env::var("GLASS_SERVICES").map_or(true, |v| v != "fake");
        if desktop.media_enabled {
            desktop.set_package_system(std::sync::Arc::new(glass_pkg::Real));
            desktop.net.enabled = true;
            // Spotlight's file index, built and kept fresh in the background
            if let Some(home) = std::env::var_os("HOME") {
                desktop.start_search(home.into());
            }
        }
        desktop.external_launch = true;
        desktop.refresh_installed();
        // GLASS_SERVICES=fake gives tests/screenshots a deterministic machine (never touches the real one)
        let backend: Box<dyn glass_shell::services::Backend> = if std::env::var("GLASS_SERVICES").map(|v| v == "fake").unwrap_or(false) {
            Box::new(glass_shell::services::FakeBackend::new(Default::default()))
        } else {
            Box::new(glass_shell::services::SystemBackend::new())
        };
        desktop.attach_services(glass_shell::services::Services::start(backend));
        Ok(Compositor { display, state, listener, socket_name, desktop, event_loop, canvas: Canvas::new(w, h), dirty: true, was_animating: false, hw_cursor: false, external_pacing: false, cursors: Default::default(), outputs: vec![], managed_outputs: vec![], frames_drawn: 0, frames_composed: 0, times: Default::default(), glass: GlassGovernor::new(), recorder: None, last_compose_ms: 0.0, gpu_raster: !std::env::var("GLASS_RASTER").is_ok_and(|v| v == "cpu"), turns: 0, late: vec![], pointer_since: None, content: false, kept: Default::default(), drawn_at: std::time::Instant::now(), pointer_stale: None, last_ptr: (-1.0, -1.0), logo_down: false, logo_used: false, shot_request: None, quit: false, mode_request: None, out_scale: 1, kb_applied: None, xtray_started: false, xtray_presses: None, xtray_waiting: vec![], xtray_click: None, pasting: None, desktop_buttons: vec![], settings_looked: std::time::Instant::now() })
    }

    /// Compose on the GPU from now on (call before any client connects): clients get the GPU's buffer formats,
    /// explicit sync where the device supports it, and the protocols games expect.
    pub fn enable_gpu(&mut self, gpu: gl::GpuState) {
        // a software renderer starts with the lighter glass
        self.glass.tier = u8::from(gpu.software);
        let dh = self.state.dh.clone();
        let formats = gpu.dmabuf_formats();
        match gpu.device_id().and_then(|dev| smithay::wayland::dmabuf::DmabufFeedbackBuilder::new(dev as _, formats.clone()).build().ok()) {
            Some(feedback) => {
                let global = self.state.dmabuf_state.create_global_with_default_feedback::<State>(&dh, &feedback);
                let old = std::mem::replace(&mut self.state.dmabuf_global, global);
                self.state.dmabuf_state.destroy_global::<State>(&dh, old);
            }
            None => self.state.log.push("gpu: no dmabuf feedback; only linear buffers are offered".into()),
        }
        let fd = gpu.device_fd();
        if let Some(fd) = fd.filter(smithay::wayland::drm_syncobj::supports_syncobj_eventfd) {
            self.state.syncobj = Some(smithay::wayland::drm_syncobj::DrmSyncobjState::new::<State>(&dh, fd));
        }
        self.state.protocols = Some(protocols::GpuProtocols::new(&dh));
        self.state.log.push(format!("gpu: {} ({} buffer formats, explicit sync {})", gpu.description, formats.len(), if self.state.syncobj.is_some() { "on" } else { "off" }));
        self.state.gpu = Some(Box::new(gpu));
        self.dirty = true;
    }
    pub fn gpu_description(&self) -> Option<&str> {
        self.state.gpu.as_ref().map(|g| g.description.as_str())
    }
    pub fn gpu(&mut self) -> Option<&mut gl::GpuState> {
        self.state.gpu.as_deref_mut()
    }
    /// GPU path: draw the shell and compose the scene texture. None when nothing changed, else Some(still animating).
    pub fn render_gpu(&mut self, dt_ms: f32) -> Option<bool> {
        self.render_gpu_with(dt_ms, true)
    }
    /// Like `render_gpu`; without `compose` the shell runs (input, animations) but no picture is made, for when every
    /// screen shows a fullscreen client directly.
    pub fn render_gpu_with(&mut self, dt_ms: f32, compose: bool) -> Option<bool> {
        self.pointer_due();
        if !self.dirty && !self.was_animating {
            if !self.content {
                return self.render_scene(dt_ms);
            }
            // new frames from apps only: put them under and over the desktop's layers as they are, without drawing the
            // desktop again (but now and then it is, for its clocks)
            if self.drawn_at.elapsed() < std::time::Duration::from_millis(250) && !self.kept.0.is_empty() {
                self.content = false;
                self.frames_composed += 1;
                if compose {
                    self.compose_kept();
                }
                let _ = self.display.flush_clients();
                if !self.external_pacing {
                    self.send_frame_callbacks();
                }
                return Some(false);
            }
        }
        let (old, _) = std::mem::take(&mut self.kept);
        self.canvas.recycle(old);
        let started = std::time::Instant::now();
        let animating = self.render_scene(dt_ms)?;
        self.times.add(times::Phase::Shell, started.elapsed());
        self.kept = (self.take_layers(), false);
        if compose {
            self.compose_kept();
        }
        Some(animating)
    }
    fn compose_kept(&mut self) {
        let size = (self.canvas.width() as u32, self.canvas.height() as u32);
        let (layers, uploaded) = (&self.kept.0, self.kept.1);
        let tier = self.glass_tier();
        let started = std::time::Instant::now();
        if let Some(gpu) = self.state.gpu.as_mut() {
            gpu.quality = tier;
            let background = self.canvas.background_layers;
            let canvas = &mut self.canvas;
            let scale = canvas.scale();
            let mut glyphs = |c: &glass_ui::canvas::Cmd| canvas.glyph_run(c);
            match gpu.compose(size, self.desktop.versioned_wallpaper(), layers, background, !uploaded, &self.state.surface_refs, (&mut glyphs, scale)) {
                Ok(()) => self.kept.1 = true,
                Err(e) => eprintln!("gpu: composing failed: {e}"),
            }
            // from the next frame on, layers are handed over as recorded calls and painted on the graphics chip
            // (`GLASS_RASTER=cpu`: painted on the processor as before)
            self.canvas.gpu_paint = gpu.paints() && self.gpu_raster;
        }
        self.last_compose_ms = started.elapsed().as_secs_f32() * 1000.0;
        self.times.add(times::Phase::Compose, started.elapsed());
    }
    /// The glass quality in use: what Settings says, or what the desktop chose.
    fn glass_tier(&self) -> u8 {
        match self.desktop.settings.glass_quality {
            0 => self.glass.tier,
            q => q - 1,
        }
    }
    /// A picture has been handed to the screen: with what composing took, how much the graphics spent on it (the
    /// graphics work on their own, so the wait for them to finish is part of it). Chooses the glass quality.
    pub fn gpu_frame_done(&mut self, shown: std::time::Duration, refresh_hz: f32) {
        let ms = self.last_compose_ms + shown.as_secs_f32() * 1000.0;
        if self.desktop.settings.glass_quality == 0 && self.glass.frame(ms, 600.0 / refresh_hz.clamp(24.0, 240.0)) {
            let note = match self.glass.tier {
                0 => "Full",
                1 => "Reduced: the graphics were slow",
                _ => "Flat: the graphics were too slow for glass",
            };
            self.desktop.glass_note = format!("{note} (chosen automatically)");
            println!("glass: {note}");
            self.dirty = true;
        }
    }
    /// What the last desktop drawing was made of: (layers, of which hold pixels, megabytes of pixels, client surfaces).
    pub fn layer_summary(&self) -> (usize, usize, usize, usize) {
        let l = &self.kept.0;
        (l.len(), l.iter().filter(|l| l.drawn).count(), l.iter().filter(|l| l.surface.is_none()).map(|l| l.pm.data().len()).sum::<usize>() >> 20, l.iter().filter(|l| l.surface.is_some()).count())
    }
    /// The screen has been told where the pointer is: how long it waited for that.
    pub fn pointer_shown(&mut self) {
        if let Some(t) = self.pointer_since.take() {
            self.times.add(times::Phase::Pointer, t.elapsed());
        }
    }
    /// Handles that become readable when a client or a helper has something for the compositor, so that an idle desktop
    /// can sleep until then instead of looking every few milliseconds.
    pub fn wake_fds(&mut self) -> Vec<std::os::fd::OwnedFd> {
        use std::os::fd::AsFd;
        [self.display.backend().poll_fd().try_clone_to_owned(), self.event_loop.as_fd().try_clone_to_owned(), self.listener.as_fd().try_clone_to_owned()].into_iter().flatten().collect()
    }
    /// Add a step that finishes later (see `late`).
    pub fn start_later(&mut self, f: Box<dyn FnMut(&mut glass_shell::desktop::Desktop) -> bool>) {
        self.late.push(f);
    }
    /// How long the display loop may sleep: not at all while a screen waits for drawing, briefly while apps wait for a
    /// frame callback, else until something is sent to the compositor (and now and then for its own timers).
    pub fn sleep_for(&self, busy: bool) -> std::time::Duration {
        std::time::Duration::from_millis(if busy { 0 } else if self.frame_callbacks_waiting() || self.dirty || self.was_animating { 3 } else { 25 })
    }
    /// One turn of the display loop (counted for the report of wake-ups a second).
    pub fn note_turn(&mut self) {
        self.turns += 1;
    }
    /// Once every few seconds: print the timings and hand them to Settings (the readout redraws when they change).
    pub fn roll_times(&mut self) {
        if self.times.since_roll() >= 5.0 {
            self.times.wakeups = self.turns as f32 / self.times.since_roll();
            self.turns = 0;
        }
        if self.times.roll() {
            println!("frames: {}", self.times.report.join("; "));
            if self.desktop.frame_report != self.times.report {
                self.desktop.frame_report = self.times.report.clone();
                if self.desktop.settings.show_frame_times {
                    self.dirty = true;
                }
            }
        }
    }
    /// Draw what pointer movement may have changed once it rests, or now and then while it goes on.
    fn pointer_due(&mut self) {
        if self.pointer_stale.is_some_and(|(since, last)| last.elapsed() >= std::time::Duration::from_millis(50) || since.elapsed() >= std::time::Duration::from_millis(250)) {
            self.pointer_stale = None;
            self.dirty = true;
        }
    }
    /// The surface of a client window and where its content starts in it (for showing it directly on a screen).
    pub fn client_surface(&self, id: u32) -> Option<(WlSurface, (i32, i32))> {
        let s = self.state.surface_of(id)?;
        let key = self.state.surface_keys.get(&s.id())?;
        let origin = self.state.surface_refs.get(key)?.origin;
        Some((s, origin))
    }
    /// What a screen of `size` pixels shows when client `id` is placed on it directly (tests).
    pub fn read_direct_frame(&mut self, id: u32, size: (u32, u32)) -> Result<Vec<u8>, String> {
        let (root, origin) = self.client_surface(id).ok_or("no such client surface")?;
        // as the display backend does it: the screen's pixels over the desktop's units
        let scale = size.0 as f64 / (self.desktop.w as f64).max(1.0);
        self.state.gpu.as_mut().ok_or("no GPU")?.read_direct(&root, origin, scale, size)
    }
    /// The screens the display backend drives: (name, physical size, refresh in mHz, physical mm, logical position and
    /// scale). Each becomes a wl_output, so apps know where they are and what to render for.
    pub fn set_outputs(&mut self, screens: &[OutputDesc]) {
        let dh = self.state.dh.clone();
        // the first one reuses the output made at start-up
        let wanted: Vec<&OutputDesc> = screens.iter().skip(1).collect();
        self.outputs.retain(|(name, _, global)| {
            let keep = wanted.iter().any(|s| &s.name == name);
            if !keep {
                dh.remove_global::<State>(global.clone());
            }
            keep
        });
        for (k, s) in screens.iter().enumerate() {
            let mode = Mode { size: (s.size.0 as i32, s.size.1 as i32).into(), refresh: s.refresh_mhz as i32 };
            let scale = Scale::Integer(s.scale.ceil().max(1.0) as i32);
            let at = (s.position.0, s.position.1).into();
            let output = if k == 0 {
                self.state._output.clone()
            } else {
                match self.outputs.iter().find(|(n, _, _)| n == &s.name) {
                    Some((_, o, _)) => o.clone(),
                    None => {
                        let o = Output::new(s.name.clone(), PhysicalProperties { size: (s.mm.0 as i32, s.mm.1 as i32).into(), subpixel: Subpixel::Unknown, make: "Nacre".into(), model: s.name.clone() });
                        let global = o.create_global::<State>(&dh);
                        self.outputs.push((s.name.clone(), o.clone(), global));
                        o
                    }
                }
            };
            output.change_current_state(Some(mode), Some(Transform::Normal), Some(scale), Some(at));
            output.set_preferred(mode);
        }
        self.managed_outputs = screens.to_vec();
        self.dirty = true;
    }
    /// Tell every window which screens it is on (apps choose their scale and refresh rate from this).
    pub fn update_surface_outputs(&mut self) {
        if self.managed_outputs.len() < 2 {
            return;
        }
        let screens = self.desktop.screens();
        let windows: Vec<(u32, glass_ui::Rect)> = self.desktop.windows.iter().filter_map(|w| match w.app {
            glass_shell::desktop::AppKind::External(id) => Some((id, w.rect)),
            _ => None,
        }).collect();
        for (id, rect) in windows {
            let Some(surface) = self.state.surface_of(id) else { continue };
            for (k, d) in self.managed_outputs.iter().enumerate() {
                let output = if k == 0 { Some(self.state._output.clone()) } else { self.outputs.iter().find(|(n, _, _)| n == &d.name).map(|(_, o, _)| o.clone()) };
                let Some(output) = output else { continue };
                let on = screens.iter().find(|s| s.name == d.name).is_some_and(|s| s.rect.x < rect.right() && rect.x < s.rect.right() && s.rect.y < rect.bottom() && rect.y < s.rect.bottom());
                for (child, _) in tree_bottom_up(&surface) {
                    if on {
                        output.enter(&child);
                    } else {
                        output.leave(&child);
                    }
                }
            }
        }
    }
    /// The last GPU frame as RGBA (screenshots, tests).
    /// What composing the last frame took (milliseconds, the processor's side).
    pub fn compose_ms(&self) -> f32 {
        self.last_compose_ms
    }
    pub fn read_gpu_frame(&mut self) -> Result<Vec<u8>, String> {
        self.state.gpu.as_mut().ok_or("no GPU")?.read_scene()
    }
    /// Report to clients that the last frame is on screen.
    pub fn presented(&mut self, seq: u64) {
        self.state.send_presented(seq, smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind::Vsync);
        let _ = self.display.flush_clients();
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if (w as f32, h as f32) != (self.canvas.width(), self.canvas.height()) {
            self.dirty = true;
        }
        // `w`x`h` are physical pixels; the desktop derives its logical size (and the UI scale) from them on the next frame
        self.canvas.resize(w, h);
        // with real screens, each wl_output describes its own screen (see `set_outputs`)
        if self.managed_outputs.is_empty() {
            let mode = Mode { size: (w as i32, h as i32).into(), refresh: 60_000 };
            self.state._output.change_current_state(Some(mode), None, None, None);
        }
        self.dirty = true;
    }
    /// Request a redraw on the next `render_frame` (call after changing `desktop` directly).
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// Accept clients, process their requests, apply them to the shell, and deliver shell events to clients.
    pub fn pump(&mut self) {
        self.follow_settings_file();
        while let Ok(Some(stream)) = self.listener.accept() {
            if let Err(e) = self.display.handle().insert_client(stream, Arc::new(ClientState::default())) {
                self.state.log.push(format!("insert_client failed: {e}"));
            }
        }
        let _ = self.display.dispatch_clients(&mut self.state);
        let _ = self.event_loop.dispatch(Some(std::time::Duration::ZERO), &mut self.state);
        self.pump_clipboard();
        self.dirty |= self.desktop.poll_services();
        trim_log(&mut self.state.log);
        self.start_x11_tray();
        self.x11_tray_presses();
        self.apply_keyboard_settings();
        if let Some(text) = self.pasting.as_ref().and_then(|r| r.try_recv().ok()) {
            self.pasting = None;
            self.desktop.paste_text(Some(text));
            self.dirty = true;
        }
        self.state.hidden_ids = self.desktop.hidden_externals();
        // dialogs stay above the window they belong to
        let pairs = self.state.dialog_pairs();
        if pairs.len() != self.state.parents.len() || pairs.iter().any(|(c, p)| self.state.parents.get(c) != Some(p)) {
            self.state.parents = pairs.iter().copied().collect();
            self.desktop.set_external_parents(&pairs);
            self.dirty = true;
        }
        if let Some(r) = &self.recorder {
            // the time on the screen counts up
            if r.started.elapsed().as_secs() != self.desktop.recording_secs.unwrap_or(u64::MAX) {
                self.desktop.recording_secs = Some(r.started.elapsed().as_secs());
                self.dirty = true;
            }
        }
        if let Some(pm) = self.desktop.take_shot() {
            self.finish_shot(pm);
        }
        if !self.late.is_empty() {
            let (desktop, before) = (&mut self.desktop, self.late.len());
            self.late.retain_mut(|f| !f(desktop));
            self.dirty |= self.late.len() != before;
        }
        let events: Vec<ClientEvent> = self.state.events.drain(..).collect();
        for ev in events {
            // a window's next frame (and the empty list of pop-ups that comes with it) leaves the desktop as it was
            match &ev {
                ClientEvent::GpuBuffer { .. } => {}
                ClientEvent::Popups { parent, list } if list.is_empty() && !self.desktop.has_popups(*parent) => {}
                _ => self.dirty = true,
            }
            match ev {
                ClientEvent::Dragging(on) => self.desktop.dragging_files = on,
                ClientEvent::NewWindow { id, title } => {
                    // No size in the first configure: the client picks its own size, and the window follows its first buffer.
                    self.desktop.add_external(id, &title);
                }
                ClientEvent::Title { id, title } => self.desktop.set_external_title(id, &title),
                ClientEvent::AppId { id, app_id } => self.desktop.set_external_app_id(id, &app_id),
                ClientEvent::Pid { id, pid } => self.desktop.set_external_pid(id, pid),
                ClientEvent::Buffer { id, w, h, rgba, scale } => self.desktop.update_external_scaled(id, w, h, rgba, scale),
                ClientEvent::GpuBuffer { id, key, w, h, scale } => {
                    if self.desktop.update_external_gpu(id, key, w, h, scale) {
                        self.content = true;
                    } else {
                        self.dirty = true;
                    }
                }
                ClientEvent::Opaque { id, on } => self.desktop.set_external_opaque(id, on),
                ClientEvent::Gone { id } => self.desktop.remove_external(id),
                ClientEvent::Csd { id, on } => self.desktop.set_external_csd(id, on),
                ClientEvent::MoveRequest { id } => self.desktop.begin_client_move(id),
                ClientEvent::ResizeRequest { id } => self.desktop.begin_client_resize(id),
                ClientEvent::Fullscreen { id, on } => self.desktop.set_external_fullscreen(id, on),
                ClientEvent::FullscreenOn { id, screen } => self.desktop.set_external_fullscreen_on(id, &screen),
                ClientEvent::Maximize { id, on } => self.desktop.set_external_maximized(id, on),
                ClientEvent::Minimize { id } => self.desktop.minimize_external(id),
                ClientEvent::Activate { id } => self.desktop.activate_external(id),
                ClientEvent::Popups { parent, list } => self.desktop.set_popups(parent, list),
                ClientEvent::X11 { id } => self.desktop.set_external_x11(id),
                ClientEvent::OrWindow { id, x, y, w, h, rgba } => self.desktop.set_override_redirect(id, x, y, w, h, rgba),
                ClientEvent::OrGpuWindow { id, x, y, key, w, h } => self.desktop.set_override_redirect_image(id, x, y, glass_shell::desktop::ClientImage::gpu(key, w, h)),
                ClientEvent::OrMove { id, x, y } => self.desktop.move_override_redirect(id, x, y),
                ClientEvent::XSize { id, w, h } => self.desktop.x11_resize_requested(id, w, h),
                ClientEvent::OrGone { id } => self.desktop.remove_override_redirect(id),
            }
        }
        let shell_events: Vec<ShellEvent> = self.desktop.events.drain(..).collect();
        self.dirty |= !shell_events.is_empty();
        for ev in shell_events {
            match ev {
                ShellEvent::Place { id, x, y, w, h } => {
                    if let Some(xw) = self.state.x_by_id(id) {
                        let _ = xw.win.configure(smithay::utils::Rectangle::<i32, smithay::utils::Logical>::new((x, y).into(), (w as i32, h as i32).into()));
                    }
                }
                ShellEvent::States { id, maximized, tiled } => {
                    if let Some(xw) = self.state.x_by_id(id) {
                        let _ = xw.win.set_maximized(maximized);
                        continue;
                    }
                    if let Some(e) = self.state.toplevels.iter().find(|e| e.id == id) {
                        e.toplevel.with_pending_state(|s| {
                            use xdg_toplevel::State as S;
                            for (state, on) in [(S::Maximized, maximized), (S::TiledLeft, tiled), (S::TiledRight, tiled), (S::TiledTop, tiled), (S::TiledBottom, tiled)] {
                                if on {
                                    s.states.set(state);
                                } else {
                                    s.states.unset(state);
                                }
                            }
                        });
                        e.toplevel.send_pending_configure();
                        self.state.log.push(format!("states id={id} maximized={maximized} tiled={tiled}"));
                    }
                }
                ShellEvent::Configure { id, w, h } => {
                    if self.state.x_by_id(id).is_some() {
                        continue; // X11 windows are sized through Place
                    }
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
                    // apps that draw their own pointer use the same pack
                    if !self.desktop.settings.cursor_theme.is_empty() {
                        cmd.env("XCURSOR_THEME", &self.desktop.settings.cursor_theme).env("XCURSOR_SIZE", self.desktop.settings.cursor_size.to_string());
                    }
                    match cmd
                        .args(args)
                        .env("WAYLAND_DISPLAY", &self.socket_name)
                        .env_remove("DISPLAY")
                        .envs(self.state.xdisplay.map(|n| ("DISPLAY", format!(":{n}"))))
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
                ShellEvent::Fullscreen { id, on, w, h } => {
                    if let Some(xw) = self.state.x_by_id(id) {
                        let _ = xw.win.set_fullscreen(on);
                        if on {
                            let _ = xw.win.configure(smithay::utils::Rectangle::<i32, smithay::utils::Logical>::new((0, 0).into(), (w as i32, h as i32).into()));
                        }
                        continue;
                    }
                    if let Some(e) = self.state.toplevels.iter().find(|e| e.id == id) {
                        e.toplevel.with_pending_state(|s| {
                            if on {
                                s.states.set(xdg_toplevel::State::Fullscreen);
                            } else {
                                s.states.unset(xdg_toplevel::State::Fullscreen);
                            }
                            s.size = Some((w as i32, h as i32).into());
                        });
                        e.toplevel.send_configure();
                        self.state.log.push(format!("fullscreen id={id} on={on} {w}x{h}"));
                    }
                }
                ShellEvent::Quit => self.quit = true,
                ShellEvent::TypeText(text) => self.type_text(&text),
                ShellEvent::SetClipboard(text) => {
                    let parts = Arc::new(clipboard::text_parts(&text));
                    self.state.offer(parts.clone());
                    self.remember(parts);
                }
                ShellEvent::UseClip(id) => self.use_clip(id),
                ShellEvent::ForgetClips(id) => self.forget_clips(id),
                ShellEvent::Paste => self.request_paste(),
                ShellEvent::SetMode { w, h, hz } => self.mode_request = Some((w, h, hz)),
                ShellEvent::Close { id } => {
                    if let Some(xw) = self.state.x_by_id(id) {
                        let _ = xw.win.close();
                        continue;
                    }
                    if let Some(e) = self.state.toplevels.iter().find(|e| e.id == id) {
                        e.toplevel.send_close();
                        self.state.log.push(format!("close requested id={id}"));
                    }
                }
            }
        }
        let _ = self.display.flush_clients();
    }

    /// Ask the clipboard's owner for text for the shell (a sticky note); it arrives in a later `pump`.
    fn request_paste(&mut self) {
        // what the desktop holds itself needs no asking
        let held = smithay::wayland::selection::data_device::current_data_device_selection_userdata(&self.state.seat).map(|h| h.clone());
        if let Some(clipboard::Held::Data(parts)) = held {
            let text = clipboard::part(&parts, TEXT_MIMES[0]).map(|b| String::from_utf8_lossy(b).into_owned());
            return self.desktop.paste_text(text);
        }
        let Ok((reader, writer)) = std::io::pipe() else { return };
        let writer = std::os::fd::OwnedFd::from(writer);
        for mime in TEXT_MIMES {
            let Ok(fd) = writer.try_clone() else { return };
            match request_data_device_client_selection::<State>(&self.state.seat, mime.to_string(), fd) {
                Ok(()) => {
                    // our copy of the write end must close, or the read never ends
                    drop(writer);
                    let (send, receive) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let mut bytes = vec![];
                        if std::io::Read::read_to_end(&mut std::io::Read::take(reader, 1 << 20), &mut bytes).is_ok() && !bytes.is_empty() {
                            let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
                        }
                    });
                    self.pasting = Some(receive);
                    return;
                }
                Err(SelectionRequestError::InvalidMimetype) => continue,
                // our own text, or nothing at all: the shell uses what it copied itself
                Err(_) => break,
            }
        }
        self.desktop.paste_text(None);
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
        self.pointer_due();
        if !self.dirty && !self.was_animating && !self.content {
            // idle: nothing to draw, but clients waiting for a frame callback must not stall
            if !self.external_pacing {
                self.send_frame_callbacks();
            }
            return None;
        }
        (self.dirty, self.content, self.pointer_stale) = (false, false, None);
        self.drawn_at = std::time::Instant::now();
        self.frames_drawn += 1;
        if record {
            self.canvas.begin_recording();
        } else {
            self.canvas.recording = false;
        }
        self.desktop.idle_inhibit = self.idle_inhibited();
        let animating = self.desktop.frame(dt_ms, &mut self.canvas);
        if self.desktop.input_captured() {
            // while locked no client keeps the pointer (it may have been over one when the lock started)
            if let Some(ptr) = self.state.seat.get_pointer() {
                if ptr.current_focus().is_some() {
                    let t = self.state.time_ms();
                    ptr.motion(&mut self.state, None, &MotionEvent { location: (self.last_ptr.0 as f64, self.last_ptr.1 as f64).into(), serial: SERIAL_COUNTER.next_serial(), time: t });
                    ptr.frame(&mut self.state);
                }
            }
        }
        // the output tells apps the (integer) scale to render at; fullscreen uses the logical size
        self.state.out_size = (self.desktop.w as i32, self.desktop.h as i32);
        let int_scale = self.desktop.scale.ceil().max(1.0) as i32;
        if (self.desktop.scale as f64 - self.state.ui_scale).abs() > 1e-3 {
            self.state.ui_scale = self.desktop.scale as f64;
            // windows already open draw again for the new scale
            self.state.prefer_scale();
        }
        if int_scale != self.out_scale && self.managed_outputs.is_empty() {
            self.out_scale = int_scale;
            self.state._output.change_current_state(None, None, Some(Scale::Integer(int_scale)), None);
        }
        if record {
            self.canvas.end_layer();
        }
        self.was_animating = animating;
        let want = if self.desktop.launcher_open || self.desktop.input_captured() { None } else { self.state.grabbed_popups.last().copied().or_else(|| self.desktop.top_external()) };
        let surface = want.and_then(|id| self.state.surface_of(id));
        // an X11 window gets its surface a moment after it appears: the keyboard moves once it is there
        if want != self.state.kbd_focus && (want.is_none() || surface.is_some()) {
            // X11 windows also need to be told they are active
            if let Some(prev) = self.state.kbd_focus.and_then(|i| self.state.x_by_id(i)) {
                let _ = prev.win.set_activated(false);
            }
            if let Some(next) = want.and_then(|i| self.state.x_by_id(i)) {
                let _ = next.win.set_activated(true);
            }
            if let Some(kbd) = self.state.seat.get_keyboard() {
                kbd.set_focus(&mut self.state, surface, SERIAL_COUNTER.next_serial());
            }
            self.state.kbd_focus = want;
        }
        let waiting = !self.state.frame_callbacks.is_empty();
        if !self.external_pacing {
            self.send_frame_callbacks();
        }
        let _ = self.display.flush_clients();
        Some(animating || waiting && !self.external_pacing)
    }
    /// Let clients draw their next frame.
    pub fn send_frame_callbacks(&mut self) {
        let t = self.state.time_ms();
        let due = self.state.hidden_sent.elapsed() >= HIDDEN_EVERY;
        if due {
            self.state.hidden_sent = std::time::Instant::now();
        }
        let hidden = std::mem::take(&mut self.state.hidden_ids);
        let (send, keep) = split_callbacks(std::mem::take(&mut self.state.frame_callbacks), |o| o.is_some_and(|id| hidden.contains(&id)), due);
        self.state.hidden_ids = hidden;
        self.state.frame_callbacks = keep;
        for (cb, _) in send {
            cb.done(t);
        }
        let _ = self.display.flush_clients();
    }
    /// Multiply what each of these screens shows by the night light's colours (or put the plain table back), through
    /// the display controller's colour table. Says whether any screen took it.
    pub fn set_screen_tint(&mut self, card: &impl smithay::reexports::drm::control::Device, crtcs: &[smithay::reexports::drm::control::crtc::Handle], factors: Option<[f32; 3]>) {
        let mut taken = false;
        for &crtc in crtcs {
            let Ok(info) = card.get_crtc(crtc) else { continue };
            let len = info.gamma_length() as usize;
            if len < 2 {
                continue;
            }
            let [r, g, b] = glass_ui::display::gamma_ramp(len, factors.unwrap_or([1.0; 3]));
            taken |= card.set_gamma(crtc, &r, &g, &b).is_ok();
        }
        if factors.is_some() && !crtcs.is_empty() {
            self.desktop.night_taken = Some(taken);
        }
    }
    /// In a one-program session (first-start setup), and on the live medium, a keyboard layout the installer writes to
    /// the settings file applies at once.
    pub fn follow_settings_file(&mut self) {
        let follow = self.desktop.kiosk || std::env::var_os("GLASS_FOLLOW_SETTINGS").is_some();
        if !follow || self.settings_looked.elapsed() < std::time::Duration::from_millis(700) {
            return;
        }
        self.settings_looked = std::time::Instant::now();
        let s = glass_ui::Settings::load();
        if s.kb_layouts != self.desktop.settings.kb_layouts || s.kb_variant != self.desktop.settings.kb_variant {
            self.desktop.settings.kb_layouts = s.kb_layouts;
            self.desktop.settings.kb_variant = s.kb_variant;
            self.apply_keyboard_settings();
        }
    }
    /// A session someone is sitting at (in a window or on the screen): its sounds are played, starting with the
    /// greeting. Headless test sessions stay silent.
    pub fn be_heard(&mut self) {
        if self.desktop.media_enabled {
            glass_ui::sound::enable_output();
            self.desktop.greet = true;
        }
    }
    /// Type text into the focused application: a keymap holding just those characters is put in place, the keys are
    /// pressed, and the user's keymap comes back. Works with every program that takes a keyboard.
    pub fn type_text(&mut self, text: &str) {
        let chars: Vec<char> = text.chars().filter(|c| !c.is_control()).take(40).collect();
        let Some(kbd) = self.state.seat.get_keyboard() else { return };
        if chars.is_empty() || self.state.kbd_focus.is_none() || self.desktop.input_captured() {
            return;
        }
        const FIRST: u32 = 200;
        let mut codes = String::new();
        let mut symbols = String::new();
        for (i, c) in chars.iter().enumerate() {
            codes.push_str(&format!("<T{i:02}> = {};\n", FIRST + i as u32));
            symbols.push_str(&format!("key <T{i:02}> {{ [ U{:04X} ] }};\n", *c as u32));
        }
        let keymap = format!("xkb_keymap {{\nxkb_keycodes \"glass\" {{ minimum = 8; maximum = 255;\n{codes}}};\nxkb_types \"glass\" {{ include \"complete\" }};\nxkb_compatibility \"glass\" {{ include \"complete\" }};\nxkb_symbols \"glass\" {{\n{symbols}}};\n}};\n");
        if let Err(e) = kbd.set_keymap_from_string(&mut self.state, keymap) {
            eprintln!("typing text: {e:?}");
            return;
        }
        for i in 0..chars.len() as u32 {
            self.key(FIRST + i - 8, true);
            self.key(FIRST + i - 8, false);
        }
        // the user's own layout again
        self.kb_applied = None;
        self.apply_keyboard_settings();
        let _ = self.display.flush_clients();
    }
    /// Clients are waiting to be told they may draw again (an app nobody sees waits for its turn, every half second).
    pub fn frame_callbacks_waiting(&self) -> bool {
        let s = &self.state;
        s.frame_callbacks.iter().any(|(_, o)| !o.is_some_and(|id| s.hidden_ids.contains(&id))) || (!s.frame_callbacks.is_empty() && s.hidden_sent.elapsed() >= HIDDEN_EVERY)
    }

    // ---- input from the frontend ----
    /// Pointer position in physical pixels (what the frontend sees); the desktop works in logical units.
    pub fn pointer_move(&mut self, x: f32, y: f32) {
        let (x, y) = self.desktop.to_logical(x, y);
        let (x, y) = self.desktop.confine_pointer(x, y);
        if (x, y) != self.last_ptr {
            self.pointer_since.get_or_insert_with(std::time::Instant::now);
            if self.desktop.wake() {
                self.dirty = true;
            }
            // with the pointer on its own plane, moving inside an app's window changes nothing the shell draws
            if self.desktop.dragging_files || !self.hw_cursor {
                self.dirty = true;
            } else if !(self.desktop.pointer_only_moves_in_client(self.last_ptr, (x, y)) || self.desktop.pointer_over_nothing(self.last_ptr, (x, y))) {
                // the pointer has its own plane: the desktop is drawn again only when something under it changes, so
                // that the pointer never waits for drawing
                if self.desktop.pointer_changes_picture(&self.canvas, self.last_ptr, (x, y)) {
                    self.dirty = true;
                } else {
                    let now = std::time::Instant::now();
                    self.pointer_stale = Some((self.pointer_stale.map_or(now, |s| s.0), now));
                }
            }
            self.last_ptr = (x, y);
        }
        self.desktop.pointer_move(x, y);
        let focus = self.desktop.external_under(x, y).and_then(|(id, lx, ly)| self.state.focus_at(id, lx, ly, x, y));
        let t = self.state.time_ms();
        if let Some(ptr) = self.state.seat.get_pointer() {
            ptr.motion(&mut self.state, focus.clone(), &MotionEvent { location: (x as f64, y as f64).into(), serial: SERIAL_COUNTER.next_serial(), time: t });
            ptr.frame(&mut self.state);
            // a pointer lock / confinement requested by the surface under the pointer becomes active
            if let Some((surface, _)) = focus {
                with_pointer_constraint(&surface, &ptr, |c| {
                    if let Some(c) = c {
                        if !c.is_active() {
                            c.activate();
                        }
                    }
                });
            }
        }
    }
    /// Mouse wheel / touchpad scroll: `lines` > 0 scrolls content down. Shell pages scroll themselves; hosted apps
    /// under the pointer get a Wayland axis event.
    pub fn wheel(&mut self, lines: f32) {
        self.desktop.note_activity();
        if self.desktop.input_captured() {
            return;
        }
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
    /// A mouse button other than left/right (middle = 0x112, side = 0x113, extra = 0x114): goes to the client under the
    /// pointer; the middle button over the shell's own parts (tray icons) goes to the shell.
    pub fn pointer_button_code(&mut self, code: u32, down: bool) {
        self.dirty = true;
        self.desktop.note_activity();
        if self.desktop.input_captured() {
            return; // clients get no input while the screen is locked
        }
        if code == 0x112 && self.desktop.external_under(self.last_ptr.0, self.last_ptr.1).is_none() {
            self.desktop.pointer_button_middle(down);
        }
        // the side buttons (mice report them as one of two pairs): the desktop's own windows and menus use them too
        if let 0x113..=0x116 = code {
            if down && self.desktop.pointer_nav(matches!(code, 0x114 | 0x115)) {
                self.desktop_buttons.push(code);
                return;
            }
            if let Some(k) = self.desktop_buttons.iter().position(|c| *c == code).filter(|_| !down) {
                self.desktop_buttons.remove(k);
                return;
            }
        }
        let t = self.state.time_ms();
        if let Some(ptr) = self.state.seat.get_pointer() {
            let state = if down { ButtonState::Pressed } else { ButtonState::Released };
            ptr.button(&mut self.state, &ButtonEvent { button: code, state, serial: SERIAL_COUNTER.next_serial(), time: t });
            ptr.frame(&mut self.state);
        }
    }
    pub fn pointer_button(&mut self, down: bool) {
        self.dirty = true;
        // the click that wakes a dark screen does nothing else
        if down && self.desktop.wake() {
            return;
        }
        self.desktop.note_activity();
        if self.desktop.input_captured() {
            self.desktop.pointer_button(down);
            return;
        }
        if down && !self.state.grabbed_popups.is_empty() {
            // a click outside every popup dismisses the popups that grabbed the pointer
            let on_popup = self.desktop.external_under(self.last_ptr.0, self.last_ptr.1).map(|(id, _, _)| self.state.popup_ids.values().any(|p| *p == id)).unwrap_or(false);
            if !on_popup {
                for pid in std::mem::take(&mut self.state.grabbed_popups) {
                    if let Some((_, p)) = self.state.popup_list.iter().find(|(i, _)| *i == pid) {
                        p.send_popup_done();
                    }
                }
            }
        }
        self.desktop.pointer_button(down);
        let t = self.state.time_ms();
        if let Some(ptr) = self.state.seat.get_pointer() {
            let state = if down { ButtonState::Pressed } else { ButtonState::Released };
            ptr.button(&mut self.state, &ButtonEvent { button: BTN_LEFT, state, serial: SERIAL_COUNTER.next_serial(), time: t });
            ptr.frame(&mut self.state);
        }
    }
    // ---- games / pro apps: pointer lock, relative motion, idle inhibit, cursor ----
    /// True while a client holds a pointer lock (the frontend should hide the cursor, grab the pointer and send raw
    /// motion through `pointer_motion_relative`).
    pub fn pointer_locked(&self) -> bool {
        let Some(ptr) = self.state.seat.get_pointer() else { return false };
        let Some(focus) = ptr.current_focus() else { return false };
        with_pointer_constraint(&focus, &ptr, |c| c.map(|c| c.is_active() && matches!(&*c, smithay::wayland::pointer_constraints::PointerConstraint::Locked(_))).unwrap_or(false))
    }
    /// Raw device motion in pixels. While the pointer is locked it only reaches the client (relative-pointer); otherwise
    /// it moves the pointer like absolute motion.
    pub fn pointer_motion_relative(&mut self, dx: f64, dy: f64) {
        if !self.hw_cursor {
            self.dirty = true;
        }
        self.desktop.note_activity();
        if self.desktop.input_captured() {
            let sc = self.desktop.scale as f64;
            let (x, y) = ((self.last_ptr.0 as f64 + dx / sc).clamp(0.0, self.desktop.w as f64 - 1.0), (self.last_ptr.1 as f64 + dy / sc).clamp(0.0, self.desktop.h as f64 - 1.0));
            self.pointer_move((x * sc) as f32, (y * sc) as f32);
            return;
        }
        let t = self.state.start.elapsed().as_micros() as u64;
        if let Some(ptr) = self.state.seat.get_pointer() {
            let focus = ptr.current_focus().map(|s| (s, smithay::utils::Point::<f64, smithay::utils::Logical>::from((0.0, 0.0))));
            ptr.relative_motion(&mut self.state, focus, &RelativeMotionEvent { delta: (dx / self.desktop.scale as f64, dy / self.desktop.scale as f64).into(), delta_unaccel: (dx / self.desktop.scale as f64, dy / self.desktop.scale as f64).into(), utime: t });
            ptr.frame(&mut self.state);
        }
        if !self.pointer_locked() {
            // device motion is in physical pixels; positions are logical
            let sc = self.desktop.scale as f64;
            let (x, y) = (self.last_ptr.0 as f64 + dx / sc, self.last_ptr.1 as f64 + dy / sc);
            let (x, y) = (x.clamp(0.0, self.desktop.w as f64 - 1.0), y.clamp(0.0, self.desktop.h as f64 - 1.0));
            self.pointer_move((x * sc) as f32, (y * sc) as f32);
        }
    }
    /// True while any client holds an idle inhibitor (video players, games): screen blanking must not start.
    pub fn idle_inhibited(&mut self) -> bool {
        self.state.inhibitors.retain(|s| s.alive());
        !self.state.inhibitors.is_empty()
    }
    /// What the pointer should look like right now.
    pub fn cursor_view(&self) -> CursorView {
        let (x, y) = self.pointer_position();
        // over the desktop itself the desktop chooses the shape; over an app, the app does
        let own = self.desktop.external_under(x, y).is_none();
        let view = match &self.state.cursor {
            _ if own => CursorView::Default(Some(self.desktop.cursor_shape(&self.canvas, x, y).to_string())),
            CursorImageStatus::Hidden => CursorView::Hidden,
            CursorImageStatus::Named(icon) => CursorView::Default(Some(icon.name().to_string())),
            CursorImageStatus::Surface(s) => {
                let hot = with_states(s, |st| st.data_map.get::<CursorImageSurfaceData>().map(|d| d.lock().unwrap().hotspot).unwrap_or_default());
                match self.state.pix.get(&s.id()) {
                    Some(p) => CursorView::Image { w: p.w, h: p.h, rgba: p.rgba.clone(), hot: (hot.x, hot.y), scale: p.scale },
                    None => CursorView::Default(None),
                }
            }
        };
        match view {
            CursorView::Default(name) => self.themed_cursor(name.as_deref().unwrap_or("default")).unwrap_or(CursorView::Default(name)),
            other => other,
        }
    }
    /// A shape from the chosen pointer theme (any shape but the arrow comes from Adwaita when no theme is chosen).
    fn themed_cursor(&self, shape: &str) -> Option<CursorView> {
        let theme = match self.desktop.settings.cursor_theme.as_str() {
            "" if shape == "default" => return None,
            "" => "Adwaita",
            t => t,
        };
        let size = (self.desktop.settings.cursor_size as f32 * self.scale()).round() as u32;
        let key = (theme.to_string(), shape.to_string(), size);
        let mut cache = self.cursors.borrow_mut();
        if cache.len() > 200 {
            cache.clear();
        }
        let frame = cache.entry(key).or_insert_with(|| glass_ui::cursors::load(theme, shape, size).and_then(|f| f.into_iter().next())).as_ref()?;
        Some(CursorView::Image { w: frame.w, h: frame.h, rgba: frame.rgba.clone(), hot: (frame.hot.0 as i32, frame.hot.1 as i32), scale: 1.0 })
    }
    /// Save what is on screen: the fullscreen client's own pixels on the direct path, else the composed canvas.
    pub fn save_screen_png(&self, path: &std::path::Path) -> Result<(), String> {
        match self.desktop.fullscreen_direct() {
            Some(pm) => pm.save_png(path).map_err(|e| e.to_string()),
            None => self.canvas.save_png(path),
        }
    }
    /// Log out was chosen (desktop menu): the frontend should end the session.
    pub fn quit_requested(&self) -> bool {
        self.quit
    }
    /// Tell the shell about the display (name, refresh, physical size, modes). The pixel size follows the canvas.
    pub fn set_display(&mut self, info: glass_ui::display::DisplayInfo) {
        let (w, h) = (self.desktop.display.width, self.desktop.display.height);
        self.desktop.display = glass_ui::display::DisplayInfo { width: w, height: h, ..info };
        self.dirty = true;
    }
    /// A mode switch the user asked for in Settings (the KMS backend applies it).
    pub fn take_mode_request(&mut self) -> Option<(u32, u32, u32)> {
        self.mode_request.take()
    }
    /// The UI scale in effect.
    pub fn scale(&self) -> f32 {
        self.desktop.scale
    }
    /// Apply the keyboard settings (layouts, Caps Lock / Compose behaviour, key repeat) when they changed.
    pub fn apply_keyboard_settings(&mut self) {
        let st = &self.desktop.settings;
        let want = (glass_ui::input::xkb_spec(st), st.kb_repeat_delay, st.kb_repeat_rate);
        if self.kb_applied.as_ref() == Some(&want) {
            return;
        }
        let Some(kbd) = self.state.seat.get_keyboard() else { return };
        let cfg = XkbConfig { layout: &want.0.layout, variant: &want.0.variant, options: if want.0.options.is_empty() { None } else { Some(want.0.options.clone()) }, ..XkbConfig::default() };
        match kbd.set_xkb_config(&mut self.state, cfg) {
            Ok(()) => {}
            Err(e) => {
                eprintln!("keyboard: cannot use layout '{}' ({e:?}); keeping the previous one", want.0.layout);
            }
        }
        kbd.change_repeat_info(want.2 as i32, want.1 as i32);
        self.kb_applied = Some(want);
    }
    /// Force the next frame to be drawn (used when the shell state changed outside a normal input path).
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }
    /// Right button: shell pop-ups (taskbar / launcher menus) first; otherwise the client under the pointer gets BTN_RIGHT.
    pub fn pointer_button_right(&mut self, down: bool) {
        self.dirty = true;
        if down && self.desktop.wake() {
            return;
        }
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
        !self.desktop.input_captured() && !self.desktop.note_wants_keys() && self.desktop.emoji.is_none() && self.desktop.spotlight.open.is_none() && !self.desktop.launcher_open && !self.desktop.tray_popup_open() && self.desktop.top_external().is_some()
    }
    pub fn display_handle(&self) -> &DisplayHandle {
        &self.state.dh
    }
}

#[cfg(test)]
mod callback_tests {
    use super::split_callbacks;
    #[test]
    fn a_window_nobody_sees_waits_for_its_turn() {
        let list = vec![("a", Some(1)), ("b", Some(2)), ("c", None)];
        let hidden = |o: Option<u32>| o == Some(2);
        let (send, keep) = split_callbacks(list.clone(), hidden, false);
        assert_eq!((send.iter().map(|x| x.0).collect::<Vec<_>>(), keep.iter().map(|x| x.0).collect::<Vec<_>>()), (vec!["a", "c"], vec!["b"]));
        let (send, keep) = split_callbacks(list, hidden, true);
        assert_eq!((send.len(), keep.len()), (3, 0), "its turn: everyone");
    }
}

#[cfg(test)]
mod governor_tests {
    use super::GlassGovernor;
    #[test]
    fn the_glass_gets_lighter_when_the_graphics_are_slow_and_stays_so_when_a_fuller_one_is_too() {
        let mut g = GlassGovernor::new();
        // fast graphics: nothing changes
        for _ in 0..500 {
            assert!(!g.frame(2.0, 10.0));
        }
        assert_eq!(g.tier, 0);
        // slow: after a while one step lighter, then another
        let mut steps = 0;
        for _ in 0..200 {
            steps += u32::from(g.frame(14.0, 10.0));
        }
        assert_eq!((g.tier, steps), (2, 2), "never lighter than flat");
        // fast again: a fuller one is only tried after twenty seconds (not here), and never below zero
        for _ in 0..200 {
            assert!(!g.frame(1.0, 10.0));
        }
        assert_eq!(g.tier, 2);
        g.changed = std::time::Instant::now() - std::time::Duration::from_secs(30);
        assert!(g.frame(1.0, 10.0) && g.tier == 1, "tries a fuller glass after a long calm");
        // ... and gives it up again when that is too slow, then waits a long time before another try
        let mut back = false;
        for _ in 0..100 {
            back |= g.frame(14.0, 10.0);
        }
        assert!(back && g.tier == 2);
        g.changed = std::time::Instant::now() - std::time::Duration::from_secs(30);
        assert!(!g.frame(1.0, 10.0) && g.tier == 2, "no more tries for a while");
    }
}

#[cfg(test)]
mod swipe_tests {
    use super::swipe_action;
    #[test]
    fn three_and_four_finger_swipes_change_the_desktop() {
        assert_eq!(swipe_action(3, -200.0, 10.0), Some("desktop-next"));
        assert_eq!(swipe_action(3, 200.0, -20.0), Some("desktop-previous"));
        assert_eq!(swipe_action(4, 10.0, -150.0), Some("overview"));
        assert_eq!(swipe_action(3, 0.0, 150.0), Some("show-desktop"));
        assert_eq!(swipe_action(2, -300.0, 0.0), None, "two fingers scroll");
        assert_eq!(swipe_action(3, -30.0, 10.0), None, "too short");
        assert_eq!(swipe_action(3, -100.0, 95.0), None, "no clear direction");
    }
}
