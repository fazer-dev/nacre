//! The display session on the GPU (DRM/KMS with GBM): every connected screen shows its part of the composed desktop,
//! or a fullscreen client's own buffer (direct scanout, when the display engine accepts it). The pointer lives on the
//! cursor plane and is moved by a thread of its own (`pointer`), so it never waits for drawing; screens are redrawn
//! only when something changes, clients are paced by each screen's vertical blank, and screens can be plugged,
//! unplugged, rearranged and switched to other modes while running. `GLASS_CURSOR=compat` draws the pointer from the
//! main thread instead, as does a display that refuses the other way.
//!
//! One graphics card drives the screens (the primary one); screens wired to a second card are not used.
use crate::gl::{direct_elements, DirectElement, GpuState};
use crate::kms::{chrono_stamp, cursor_extent, cursor_key, draw_cursor, preferred_mode, Input, KmsOpts, set_dpms};
use crate::pointer::{self, Command, DrmPlane, Plane, ToDesktop};
use crate::{Compositor, CursorView, OutputDesc};
use glass_ui::display::{DisplayInfo, Mode as UiMode};
use glass_ui::Rect;
use smithay::{
    backend::{
        allocator::{
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
            Fourcc,
        },
        drm::{
            compositor::{DrmCompositor, FrameFlags, PrimaryPlaneElement},
            exporter::gbm::GbmFramebufferExporter,
            DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType, VrrSupport,
        },
        renderer::{
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                texture::TextureRenderElement,
                Id, Kind,
            },
            gles::{GlesRenderer, GlesTexture},
            utils::DamageBag,
            Renderer,
        },
        session::{libseat::LibSeatSession, AsErrno, Event as SessionEvent, Session},
        udev::{all_gpus, primary_gpu, UdevBackend, UdevEvent},
    },
    output::OutputModeSource,
    reexports::{
        calloop::{channel, EventLoop},
        drm::control::{connector, crtc, dumbbuffer::DumbBuffer, Device as ControlDevice, Mode},
        rustix::fs::OFlags,
    },
    render_elements,
    utils::{Buffer as BufferCoord, DeviceFd, Logical, Physical, Point, Rectangle, Scale, Size, Transform},
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

type Scanout = DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;

render_elements! {
    Element<=GlesRenderer>;
    Scene=TextureRenderElement<GlesTexture>,
    Surface=DirectElement,
    Pointer=MemoryRenderBufferRenderElement<GlesRenderer>,
}

/// One connected screen.
struct Screen {
    name: String,
    connector: connector::Handle,
    crtc: crtc::Handle,
    scanout: Scanout,
    modes: Vec<Mode>,
    mode: Mode,
    mm: (u32, u32),
    /// A frame is on its way to the screen; the next one waits for the vertical blank.
    pending: bool,
    dirty: bool,
    frames: u64,
    /// What was shown last: the pointer picture and position, and whether a client was shown directly.
    pointer_shown: (u64, i32, i32),
    direct: bool,
    vrr: VrrSupport,
    vrr_on: bool,
    /// The controller has shown a frame since it was last set up: the cursor may be put on it.
    ready: bool,
    /// Counts the times it was set up afresh.
    generation: u32,
    /// The display refused a frame: when to offer it again.
    retry: Option<Instant>,
}
impl Screen {
    fn set_up_again(&mut self) {
        self.ready = false;
        self.generation = self.generation.wrapping_add(1);
    }
}

/// A pointer picture drawn from the main thread (the fallback).
struct Sprite {
    key: u64,
    buffer: MemoryRenderBuffer,
    hot: (i32, i32),
    visible: bool,
}

struct Runner {
    comp: Compositor,
    device: DrmDevice,
    gbm: GbmDevice<DrmDeviceFd>,
    render_node: Option<DrmNode>,
    screens: Vec<Screen>,
    session: LibSeatSession,
    keys: Input,
    /// The pointer's thread, which also reads the input devices.
    thread: pointer::Pointer,
    /// The input settings it was last given.
    input_cfg: (glass_ui::input::PointerCfg, glass_ui::input::PointerCfg),
    /// The number of the last movement worked through.
    moved: u64,
    /// The main thread draws the pointer (asked for, or the display refused the cursor thread).
    soft: bool,
    cursor_size: (u32, u32),
    images: std::collections::HashMap<u32, std::sync::Arc<pointer::Image>>,
    failed: Option<String>,
    active: bool,
    quit: bool,
    hotplug: Option<Instant>,
    /// The screens are powered off.
    dark: bool,
    scene_id: Id,
    scene_damage: DamageBag<i32, BufferCoord>,
    pointers: std::collections::HashMap<u32, Sprite>,
    /// The pointer image on screen `k` changes when the screen scale does.
    outputs_sent: Vec<OutputDesc>,
    stats: (u32, u32, Duration, Option<Instant>),
}

/// Everything opened before the session starts, so a machine without a working GPU path can fall back.
pub struct Prepared {
    session: LibSeatSession,
    notifier: smithay::backend::session::libseat::LibSeatSessionNotifier,
    device: DrmDevice,
    drm_events: smithay::backend::drm::DrmDeviceNotifier,
    gpu: GpuState,
    render_node: Option<DrmNode>,
    seat: String,
    fd: DrmDeviceFd,
}

/// The render node that goes with a card (/dev/dri/card1 -> /dev/dri/renderD128).
fn render_node_of(card: &Path) -> Option<(DrmNode, PathBuf)> {
    let node = DrmNode::from_path(card).ok()?.node_with_type(NodeType::Render)?.ok()?;
    let path = node.dev_path()?;
    Some((node, path))
}

/// Open the seat, the card and its OpenGL renderer.
pub fn prepare(software_ok: bool) -> Result<Prepared, String> {
    let (mut session, notifier) = LibSeatSession::new().map_err(|e| format!("cannot open a seat session ({e:?}). Start Nacre from a text console or the display manager, not inside another desktop; logind or seatd must be running"))?;
    let seat = session.seat();
    let path: PathBuf = std::env::var_os("GLASS_DRM_DEVICE").map(PathBuf::from).or_else(|| primary_gpu(&seat).ok().flatten()).or_else(|| all_gpus(&seat).ok().and_then(|v| v.into_iter().next())).ok_or("no GPU found for this seat")?;
    println!("kms: seat {seat}, GPU {}", path.display());
    let fd = session.open(&path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NONBLOCK).map_err(|e| format!("cannot open {}: {e:?}", path.display()))?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let (device, drm_events) = DrmDevice::new(fd.clone(), true).map_err(|e| format!("drm: {e}"))?;
    let render = render_node_of(&path);
    let mut gpu = GpuState::on_device(fd.clone(), render.as_ref().map(|r| r.1.clone()).unwrap_or_else(|| path.clone()))?;
    if gpu.software && !software_ok {
        return Err("only a software OpenGL renderer is available".into());
    }
    gpu.description.push_str(" (display)");
    Ok(Prepared { session, notifier, device, drm_events, gpu, render_node: render.map(|r| r.0), seat, fd })
}

/// The connected connectors with their modes.
fn connected(device: &DrmDevice) -> Vec<(connector::Handle, connector::Info)> {
    let Ok(res) = device.resource_handles() else { return vec![] };
    res.connectors().iter().filter_map(|&c| device.get_connector(c, true).ok().map(|i| (c, i))).filter(|(_, i)| i.state() == connector::State::Connected && !i.modes().is_empty()).collect()
}
fn name_of(i: &connector::Info) -> String {
    format!("{}-{}", i.interface().as_str(), i.interface_id())
}
fn ui_mode(m: &Mode) -> UiMode {
    UiMode { w: m.size().0 as u32, h: m.size().1 as u32, hz: m.vrefresh() }
}
/// The mode asked for (nearest refresh rate), else the preferred one.
fn pick_mode(modes: &[Mode], want: Option<(u32, u32, u32)>) -> Mode {
    want.and_then(|(w, h, hz)| modes.iter().filter(|m| m.size() == (w as u16, h as u16)).min_by_key(|m| (m.vrefresh() as i64 - hz as i64).abs()).copied())
        .or_else(|| preferred_mode(modes))
        .unwrap_or(modes[0])
}

/// Take the pointer thread's cursor off a controller.
fn hide_cursor(device: &DrmDevice, crtc: crtc::Handle) {
    #[allow(deprecated)]
    let _ = device.set_cursor(crtc, None::<&DumbBuffer>);
}

impl Runner {
    /// Add newly connected screens, drop disconnected ones.
    fn scan(&mut self, want: Option<(u32, u32, Option<u32>)>) {
        let found = connected(&self.device);
        let before = self.screens.len();
        // a controller cannot be switched off while a cursor is still on it
        for s in self.screens.iter().filter(|s| !self.soft && !found.iter().any(|(c, _)| *c == s.connector)) {
            hide_cursor(&self.device, s.crtc);
        }
        self.screens.retain(|s| found.iter().any(|(c, _)| *c == s.connector));
        let mut changed = before != self.screens.len();
        for (handle, info) in found {
            let modes = info.modes().to_vec();
            if let Some(s) = self.screens.iter_mut().find(|s| s.connector == handle) {
                if s.modes != modes {
                    // the screen itself changed (a resized virtual machine window, another monitor on the same plug)
                    s.modes = modes.clone();
                    if let Some(m) = preferred_mode(&modes) {
                        if m.size() != s.mode.size() && s.scanout.use_mode(m).is_ok() {
                            println!("kms: {} now prefers {}x{}", s.name, m.size().0, m.size().1);
                            s.mode = m;
                            s.pending = false;
                            s.dirty = true;
                            s.set_up_again();
                        }
                    }
                    changed = true;
                }
                continue;
            }
            let name = name_of(&info);
            let saved = self.comp.desktop.settings.monitors.iter().find(|m| m.name == name).and_then(|m| m.mode);
            let want = saved.or_else(|| want.map(|(w, h, r)| (w, h, r.unwrap_or(1000))));
            let mode = pick_mode(&modes, want);
            match self.open_screen(handle, &info, mode) {
                Ok(s) => {
                    println!("kms: {} {}x{}@{}Hz{}", s.name, mode.size().0, mode.size().1, mode.vrefresh(), if s.vrr != VrrSupport::NotSupported { " (adaptive sync available)" } else { "" });
                    self.screens.push(s);
                    changed = true;
                }
                Err(e) => eprintln!("kms: cannot use {name}: {e}"),
            }
        }
        if changed {
            self.outputs_sent.clear();
            self.comp.mark_dirty();
        }
    }
    fn open_screen(&mut self, handle: connector::Handle, info: &connector::Info, mode: Mode) -> Result<Screen, String> {
        let res = self.device.resource_handles().map_err(|e| e.to_string())?;
        let used: Vec<crtc::Handle> = self.screens.iter().map(|s| s.crtc).collect();
        let current = info.current_encoder().and_then(|e| self.device.get_encoder(e).ok()).and_then(|e| e.crtc());
        let candidates = current.into_iter().chain(info.encoders().iter().filter_map(|&e| self.device.get_encoder(e).ok()).flat_map(|e| res.filter_crtcs(e.possible_crtcs())));
        let mut last = "no free display controller (CRTC)".to_string();
        for crtc in candidates.filter(|c| !used.contains(c)).collect::<Vec<_>>() {
            let surface = match self.device.create_surface(crtc, mode, &[handle]) {
                Ok(s) => s,
                Err(e) => {
                    last = e.to_string();
                    continue;
                }
            };
            let renderer_formats = self.comp.gpu().map(|g| g.renderer.egl_context().dmabuf_render_formats().iter().copied().collect::<Vec<_>>()).unwrap_or_default();
            let (w, h) = mode.size();
            let source = OutputModeSource::Static { size: Size::<i32, Physical>::from((w as i32, h as i32)), scale: Scale::from(1.0), transform: Transform::Normal };
            let cursor = self.device.cursor_size();
            // the cursor plane is the pointer thread's: it is kept from the frame composer
            let planes = (!self.soft).then(|| {
                let mut p = surface.planes().clone();
                p.cursor.clear();
                p
            });
            let scanout = DrmCompositor::new(source, surface, planes, GbmAllocator::new(self.gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT), GbmFramebufferExporter::new(self.gbm.clone(), self.render_node), [Fourcc::Argb8888, Fourcc::Xrgb8888], renderer_formats, cursor, Some(self.gbm.clone()));
            match scanout {
                Ok(scanout) => {
                    let vrr = scanout.vrr_supported(handle).unwrap_or(VrrSupport::NotSupported);
                    return Ok(Screen { name: name_of(info), connector: handle, crtc, scanout, modes: info.modes().to_vec(), mode, mm: info.size().unwrap_or((0, 0)), pending: false, dirty: true, frames: 0, pointer_shown: (0, 0, 0), direct: false, vrr, vrr_on: false, ready: false, generation: 0, retry: None });
                }
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    }
    /// Resolution choices from Settings (and a single-screen mode request).
    fn apply_modes(&mut self) {
        let request = self.comp.take_mode_request();
        for (k, s) in self.screens.iter_mut().enumerate() {
            let saved = self.comp.desktop.settings.monitors.iter().find(|m| m.name == s.name).and_then(|m| m.mode);
            let want = match request {
                Some(r) if k == 0 => Some(r),
                _ => saved,
            };
            let Some(want) = want else { continue };
            let m = pick_mode(&s.modes, Some(want));
            if m == s.scanout.pending_mode() || (m.size(), m.vrefresh()) == (s.mode.size(), s.mode.vrefresh()) {
                continue;
            }
            match s.scanout.use_mode(m) {
                Ok(()) => {
                    println!("kms: {} switched to {}x{}@{}Hz", s.name, m.size().0, m.size().1, m.vrefresh());
                    s.mode = m;
                    s.dirty = true;
                    s.set_up_again();
                    self.outputs_sent.clear();
                }
                Err(e) => self.comp.desktop.notify("Display", &format!("{}: cannot switch mode: {e}", s.name)).then_some(()).unwrap_or(()),
            }
        }
    }
    /// Keep the shell's screens, the picture size and the wl_outputs in step with the connected screens.
    fn sync_layout(&mut self) {
        let infos: Vec<DisplayInfo> = self.screens.iter().map(|s| DisplayInfo { name: s.name.clone(), width: s.mode.size().0 as u32, height: s.mode.size().1 as u32, refresh_mhz: s.mode.vrefresh() * 1000, mm: (s.mm.0 > 0).then_some(s.mm), modes: s.modes.iter().map(ui_mode).collect(), host_scale: None }).collect();
        let Some(first) = infos.first().cloned() else { return };
        self.comp.desktop.set_monitors(infos.clone());
        if infos.len() == 1 && self.comp.desktop.display != first {
            self.comp.set_display(first.clone());
        }
        let canvas = self.comp.desktop.screen_layout().map(|l| l.canvas()).unwrap_or((first.width, first.height));
        if (canvas.0 as f32, canvas.1 as f32) != (self.comp.canvas.width(), self.comp.canvas.height()) {
            self.comp.resize(canvas.0, canvas.1);
            self.screens.iter_mut().for_each(|s| s.dirty = true);
        }
        // wl_outputs (once the shell has laid the screens out)
        let screens = self.comp.desktop.screens();
        let descs: Vec<OutputDesc> = infos.iter().map(|d| {
            let (pos, scale) = screens.iter().find(|s| s.name == d.name).map(|s| ((s.rect.x as i32, s.rect.y as i32), s.scale)).unwrap_or(((0, 0), self.comp.scale()));
            OutputDesc { name: d.name.clone(), size: (d.width, d.height), refresh_mhz: d.refresh_mhz, mm: d.mm.unwrap_or((0, 0)), position: pos, scale }
        }).collect();
        if descs != self.outputs_sent {
            self.comp.set_outputs(&descs);
            self.outputs_sent = descs;
            self.screens.iter_mut().for_each(|s| s.dirty = true);
        }
    }
    /// The part of the desktop screen `k` shows, in logical units. None: switched off in Settings.
    fn area(&self, k: usize) -> Option<Rect> {
        let name = &self.screens[k].name;
        if self.screens.len() == 1 {
            return Some(Rect::new(0.0, 0.0, self.comp.desktop.w, self.comp.desktop.h));
        }
        self.comp.desktop.screens().into_iter().find(|s| &s.name == name).map(|s| s.rect)
    }
    /// The fullscreen client screen `k` can show as it is.
    fn direct_client(&self, k: usize) -> Option<u32> {
        let area = self.area(k)?;
        if self.screens.len() == 1 {
            let screen = self.comp.desktop.primary();
            return self.comp.desktop.direct_on(screen);
        }
        self.comp.desktop.direct_on(area)
    }
    /// Where the pointer picture goes on screen `k`, if the pointer is there.
    fn pointer_for(&mut self, k: usize, area: Rect) -> (u64, i32, i32) {
        let (x, y) = self.comp.pointer_position();
        if !area.contains(x, y) {
            return (0, 0, 0);
        }
        let w = self.screens[k].mode.size().0 as f32;
        let sc = w / area.w.max(1.0);
        let view = self.comp.cursor_view();
        let key = cursor_key(&view, sc);
        let entry = self.pointers.get(&(k as u32));
        if entry.is_none_or(|p| p.key != key) {
            let (size, hot) = cursor_extent(&view, sc);
            let (cw, ch) = (size.0.max(1), size.1.max(1));
            let mut data = vec![0u8; (cw * ch * 4) as usize];
            draw_cursor(&mut data, (cw * 4) as usize, cw as usize, ch as usize, (hot.0 as f32, hot.1 as f32), &view, sc);
            let buffer = MemoryRenderBuffer::from_slice(&data, Fourcc::Argb8888, (cw as i32, ch as i32), 1, Transform::Normal, None);
            self.pointers.insert(k as u32, Sprite { key, buffer, hot, visible: !matches!(view, CursorView::Hidden) });
        }
        let p = &self.pointers[&(k as u32)];
        (p.key, ((x - area.x) * sc) as i32 - p.hot.0, ((y - area.y) * sc) as i32 - p.hot.1)
    }
    /// Tell the pointer thread where the pointer is, what it looks like and which screens can show it.
    fn publish_pointer(&mut self) {
        let held = self.comp.pointer_locked() && !self.comp.desktop.input_captured();
        let d = &self.comp.desktop;
        let layout = pointer::Layout { size: (d.w, d.h), canvas: (self.comp.canvas.width(), self.comp.canvas.height()), scale: d.scale, screens: d.pointer_screens(), held };
        let at = self.comp.pointer_position();
        let mut screens = vec![];
        if !self.soft {
            let view = self.comp.cursor_view();
            for k in 0..self.screens.len() {
                let Some(area) = self.area(k) else { continue };
                let s = &self.screens[k];
                let id: u32 = s.crtc.into();
                let px = s.mode.size().0 as f32 / area.w.max(1.0);
                let ready = s.ready && self.active && !self.dark;
                let generation = s.generation;
                let key = cursor_key(&view, px);
                let image = match self.images.get(&id).filter(|i| i.key == key) {
                    Some(i) => i.clone(),
                    None => {
                        let (w, h) = self.cursor_size;
                        let (_, hot) = cursor_extent(&view, px);
                        let mut pixels = vec![0u8; (w * h * 4) as usize];
                        draw_cursor(&mut pixels, (w * 4) as usize, w as usize, h as usize, (hot.0 as f32, hot.1 as f32), &view, px);
                        let i = std::sync::Arc::new(pointer::Image { key, size: (w, h), pixels, hot, visible: !matches!(view, CursorView::Hidden) });
                        self.images.insert(id, i.clone());
                        i
                    }
                };
                screens.push(pointer::Screen { id, area, px, ready, generation, image: Some(image) });
            }
        }
        self.thread.publish(self.moved, at, layout, screens);
    }
    /// Changed mouse / touchpad settings go to the thread that holds the devices.
    fn send_input_settings(&mut self) {
        let st = &self.comp.desktop.settings;
        let (mouse, pad) = (glass_ui::input::mouse_cfg(st), glass_ui::input::touchpad_cfg(st));
        if mouse != self.input_cfg.0 || pad != self.input_cfg.1 {
            self.input_cfg = (mouse.clone(), pad.clone());
            self.thread.send(Command::Configure(mouse, pad));
        }
    }
    fn from_pointer(&mut self, message: ToDesktop) {
        match message {
            ToDesktop::Input(number, ev) => {
                let size = (self.comp.canvas.width() as u32, self.comp.canvas.height() as u32);
                if self.keys.apply(&mut self.comp, &mut self.session, ev, size) {
                    self.quit = true;
                }
                if number != 0 {
                    self.moved = number;
                }
            }
            ToDesktop::Open { path, flags, reply } => {
                let opened = self.session.open(&path, OFlags::from_bits_truncate(flags as u32)).map_err(|e| e.as_errno().unwrap_or(1));
                let _ = reply.send(opened);
            }
            ToDesktop::Close(fd) => {
                let _ = self.session.close(fd);
            }
            ToDesktop::NoPlane(e) => {
                eprintln!("kms: the display refused the pointer thread's cursor ({e}); the desktop draws the pointer");
                self.soft = true;
                self.screens.iter_mut().for_each(|s| s.dirty = true);
            }
            ToDesktop::Failed(e) => {
                self.failed = Some(e);
                self.quit = true;
            }
        }
    }
    /// Draw screen `k` and queue it for the next vertical blank.
    fn draw(&mut self, k: usize, direct: Option<u32>) {
        let Some(area) = self.area(k) else {
            // switched off: show black
            self.present(k, vec![], false);
            return;
        };
        let pointer = if self.soft { self.pointer_for(k, area) } else { (0, 0, 0) };
        let surface = direct.and_then(|id| self.comp.client_surface(id));
        let scene = self.comp.gpu().and_then(|g| g.scene.as_ref().map(|s| (s.texture().clone(), s.size())));
        let (dw, dh) = (self.screens[k].mode.size().0 as i32, self.screens[k].mode.size().1 as i32);
        let sc = dw as f64 / area.w.max(1.0) as f64;
        let canvas_scale = self.comp.scale() as f64;
        let scene_id = self.scene_id.clone();
        let snapshot = self.scene_damage.snapshot();
        let Some(gpu) = self.comp.gpu() else { return };
        let mut elements: Vec<Element> = vec![];
        // front to back: the pointer first
        if pointer.0 != 0 {
            if let Some(p) = self.pointers.get(&(k as u32)).filter(|p| p.visible) {
                let at: Point<f64, Physical> = (pointer.1 as f64, pointer.2 as f64).into();
                match MemoryRenderBufferRenderElement::from_buffer(&mut gpu.renderer, at, &p.buffer, None, None, None, Kind::Cursor) {
                    Ok(e) => elements.push(Element::Pointer(e)),
                    Err(e) => eprintln!("kms: pointer: {e}"),
                }
            }
        }
        match surface {
            Some((root, origin)) => {
                elements.extend(direct_elements(&mut gpu.renderer, &root, origin, sc).into_iter().map(Element::Surface));
            }
            None => {
                if let Some((texture, size)) = scene {
                    // this screen's part of the composed desktop
                    let src: Rectangle<f64, Logical> = Rectangle::new((area.x as f64 * canvas_scale, area.y as f64 * canvas_scale).into(), ((area.w as f64 * canvas_scale).min(size.0 as f64), (area.h as f64 * canvas_scale).min(size.1 as f64)).into());
                    let opaque = vec![Rectangle::<i32, BufferCoord>::from_size(size.into())];
                    let e = TextureRenderElement::from_texture_with_damage(scene_id, gpu.renderer.context_id(), (0.0, 0.0), texture, 1, Transform::Normal, None, Some(src), Some((dw, dh).into()), Some(opaque), snapshot, Kind::Unspecified);
                    elements.push(Element::Scene(e));
                }
            }
        }
        self.screens[k].pointer_shown = pointer;
        let is_direct = direct.is_some();
        self.present(k, elements, is_direct);
    }
    fn present(&mut self, k: usize, elements: Vec<Element>, direct: bool) {
        let vrr_wanted = direct && self.comp.desktop.settings.vrr;
        let s = &mut self.screens[k];
        // variable refresh while one app owns the screen
        if s.vrr != VrrSupport::NotSupported && s.vrr_on != vrr_wanted && s.scanout.use_vrr(vrr_wanted).is_ok() {
            s.vrr_on = vrr_wanted;
        }
        let Some(gpu) = self.comp.gpu() else { return };
        let s = &mut self.screens[k];
        s.dirty = false;
        s.direct = direct;
        let started = Instant::now();
        let mut moved = false;
        let result = s.scanout.render_frame(&mut gpu.renderer, &elements, [0.0, 0.0, 0.0, 1.0], FrameFlags::DEFAULT);
        match result {
            Ok(frame) => {
                if frame.needs_sync() {
                    if let PrimaryPlaneElement::Swapchain(ref e) = frame.primary_element {
                        let _ = e.sync.wait();
                    }
                }
                if !frame.is_empty {
                    match s.scanout.queue_frame(()) {
                        Ok(()) => {
                            s.pending = true;
                            moved = true;
                        }
                        // it may be busy with the pointer for a moment: the picture must not be lost
                        Err(e) => {
                            eprintln!("kms: {}: queueing a frame failed: {e}", s.name);
                            s.retry = Some(Instant::now() + Duration::from_millis(8));
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!("kms: {}: drawing failed: {e}", s.name);
                s.dirty = true;
            }
        }
        self.comp.times.add(crate::times::Phase::Present, started.elapsed());
        let hz = self.screens[k].mode.vrefresh() as f32;
        self.comp.gpu_frame_done(started.elapsed(), hz);
        if moved {
            self.comp.pointer_shown();
        }
    }
    fn vblank(&mut self, crtc: crtc::Handle) {
        let Some(s) = self.screens.iter_mut().find(|s| s.crtc == crtc) else { return };
        if let Err(e) = s.scanout.frame_submitted() {
            eprintln!("kms: {}: {e}", s.name);
        }
        s.pending = false;
        s.ready = true;
        s.frames += 1;
        let frames = s.frames;
        self.comp.presented(frames);
        self.comp.send_frame_callbacks();
    }
}

/// Run the desktop on the display with the GPU. `setup` runs once the GPU is ready and before any client connects
/// (Xwayland, services). Returns when the session ends.
pub fn run(prepared: Prepared, opts: KmsOpts, mut comp: Compositor, setup: impl FnOnce(&mut Compositor)) -> Result<(), String> {
    let Prepared { session, notifier, device, drm_events, gpu, render_node, seat, fd } = prepared;
    println!("renderer: GPU {}", gpu.description);
    let gbm = gpu.gbm.clone().ok_or("the display needs a GBM device")?;
    comp.desktop.renderer_info = format!("GPU ({}), direct scanout capable", gpu.description);
    comp.enable_gpu(gpu);
    comp.external_pacing = true;
    // the pointer is on its own plane
    comp.hw_cursor = true;
    setup(&mut comp);
    let soft = std::env::var("GLASS_CURSOR").is_ok_and(|v| v == "compat");
    let cursor_size = device.cursor_size();
    let cursor_size = (cursor_size.w, cursor_size.h);
    let plane = (!soft).then(|| Box::new(DrmPlane::new(fd, cursor_size)) as Box<dyn Plane>);
    let cfg = (glass_ui::input::mouse_cfg(&comp.desktop.settings), glass_ui::input::touchpad_cfg(&comp.desktop.settings));
    let input_cfg = cfg.clone();
    let (thread, from_pointer) = pointer::Pointer::start(plane, cfg, pointer::libinput_source(seat.clone()))?;
    if soft {
        println!("kms: pointer drawn by the desktop (GLASS_CURSOR=compat)");
    } else {
        println!("kms: pointer on its own thread, {}x{} cursor", cursor_size.0, cursor_size.1);
    }
    let active = session.is_active();
    let mut r = Runner { comp, device, gbm, render_node, screens: vec![], session, keys: Input::default(), thread, input_cfg, moved: 0, soft, cursor_size, images: Default::default(), failed: None, active, quit: false, hotplug: None, dark: false, scene_id: Id::new(), scene_damage: DamageBag::default(), pointers: Default::default(), outputs_sent: vec![], stats: (0, 0, Duration::ZERO, None) };
    r.scan(opts.mode);
    if r.screens.is_empty() {
        return Err("no connected display with a usable controller was found".into());
    }
    r.sync_layout();
    let mut el: EventLoop<Runner> = EventLoop::try_new().map_err(|e| format!("event loop: {e}"))?;
    let h = el.handle();
    h.insert_source(from_pointer, |ev, _, r: &mut Runner| match ev {
        channel::Event::Msg(m) => r.from_pointer(m),
        // without it there is no input at all: end in a way that starts the desktop again
        channel::Event::Closed => assert!(r.quit, "kms: the pointer thread ended"),
    })
    .map_err(|e| format!("input source: {e}"))?;
    h.insert_source(notifier, |ev, _, r: &mut Runner| match ev {
        SessionEvent::PauseSession => {
            r.thread.send(Command::Suspend);
            r.device.pause();
            r.active = false;
            r.screens.iter_mut().for_each(Screen::set_up_again);
        }
        SessionEvent::ActivateSession => {
            r.thread.send(Command::Resume);
            if let Err(e) = r.device.activate(false) {
                eprintln!("kms: could not take the display back: {e}");
            }
            for s in r.screens.iter_mut() {
                // the other session left the controller in its own state: set everything up again
                if let Err(e) = s.scanout.reset_state() {
                    eprintln!("kms: {}: {e}", s.name);
                }
                s.pending = false;
                s.dirty = true;
                s.set_up_again();
            }
            r.active = true;
            r.hotplug = Some(Instant::now());
            r.comp.mark_dirty();
        }
    })
    .map_err(|e| format!("session source: {e}"))?;
    h.insert_source(drm_events, |ev, _, r: &mut Runner| match ev {
        DrmEvent::VBlank(crtc) => r.vblank(crtc),
        DrmEvent::Error(e) => eprintln!("kms: {e}"),
    })
    .map_err(|e| format!("drm source: {e}"))?;
    match UdevBackend::new(&seat) {
        Ok(udev) => {
            h.insert_source(udev, |ev, _, r: &mut Runner| {
                if let UdevEvent::Changed { .. } = ev {
                    r.hotplug = Some(Instant::now());
                }
            })
            .map_err(|e| format!("udev source: {e}"))?;
        }
        Err(e) => eprintln!("kms: cannot watch for display changes ({e})"),
    }
    // an idle desktop sleeps until a client or a helper has something to say
    for fd in r.comp.wake_fds() {
        let _ = h.insert_source(smithay::reexports::calloop::generic::Generic::new(fd, smithay::reexports::calloop::Interest::READ, smithay::reexports::calloop::Mode::Level), |_, _, _| Ok(smithay::reexports::calloop::PostAction::Continue));
    }
    let mut child = None;
    let end = opts.seconds.map(|s| Instant::now() + Duration::from_secs_f64(s));
    let mut last = Instant::now();
    let mut since_draw = 0.0f32;
    // the last desktop frame was part of an animation (its successor steps by whole refreshes)
    let mut animating = false;
    // the night light colours last given to the screens, and which screens they went to
    let mut tinted: Option<(Option<[f32; 3]>, Vec<(crtc::Handle, (u16, u16))>)> = None;
    let mut idle_callbacks = Instant::now();
    let mut spawned = false;
    let mut first_shown = false;
    let mut want_screenshot = false;
    let mut shot_kind = crate::ShotKind::Whole;
    while !r.quit && end.map(|e| Instant::now() < e).unwrap_or(true) {
        for s in r.screens.iter_mut().filter(|s| s.retry.is_some_and(|t| Instant::now() >= t)) {
            (s.retry, s.dirty) = (None, true);
            r.scene_damage.add([Rectangle::from_size((r.comp.canvas.width() as i32, r.comp.canvas.height() as i32).into())]);
        }
        // wake on input and vertical blank; the short timeout also serves Wayland clients and Xwayland
        let busy = r.screens.iter().any(|s| s.dirty && !s.pending);
        el.dispatch(Some(r.comp.sleep_for(busy)), &mut r).map_err(|e| format!("loop: {e}"))?;
        r.comp.note_turn();
        r.comp.pump();
        if r.comp.quit_requested() {
            break;
        }
        // before anything slow: the input just worked through is accounted for
        r.publish_pointer();
        let now = Instant::now();
        since_draw += (now - last).as_secs_f32() * 1000.0;
        last = now;
        if !r.active {
            // whoever had the screens meanwhile may have changed their colours
            tinted = tinted.map(|(f, _)| (f, vec![]));
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        if r.hotplug.is_some_and(|t| t.elapsed() > Duration::from_millis(200)) {
            r.hotplug = None;
            r.scan(opts.mode);
        }
        r.send_input_settings();
        r.apply_modes();
        r.sync_layout();
        let want = r.comp.desktop.night_now();
        if want.is_some() || tinted.as_ref().is_some_and(|t| t.0.is_some()) {
            let now = (want, r.screens.iter().map(|s| (s.crtc, s.mode.size())).collect::<Vec<_>>());
            if tinted.as_ref() != Some(&now) {
                let crtcs: Vec<crtc::Handle> = r.screens.iter().map(|s| s.crtc).collect();
                r.comp.set_screen_tint(&r.device, &crtcs, want);
                tinted = Some(now);
            }
        }
        if let Some(k) = r.comp.take_screenshot_request() {
            (want_screenshot, shot_kind) = (true, k);
        }
        let off = r.comp.desktop.screen_off();
        if off != r.dark {
            for s in r.screens.iter_mut() {
                set_dpms(&r.device, s.connector, !off);
                if !off {
                    // set the screen up afresh: its state changed behind the renderer's back
                    if let Err(e) = s.scanout.reset_state() {
                        eprintln!("kms: {}: {e}", s.name);
                    }
                    (s.dirty, s.pending) = (true, false);
                }
                s.set_up_again();
            }
            r.dark = off;
            r.comp.mark_dirty();
        }
        if off {
            // nothing is drawn; the desktop's clocks go on, so it can put the computer to sleep
            if since_draw >= 200.0 {
                since_draw = 0.0;
                let _ = r.comp.render_scene(50.0);
                drop(r.comp.take_layers());
            }
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        // only while someone is actually watching (reading the picture back costs time)
        let sharing = r.comp.desktop.screen_wanted();
        let recording_on = r.comp.recording();
        let recording = r.comp.recording_due();
        // draw the desktop when no frame is queued on at least one screen (so it is never more than one frame ahead)
        if r.screens.iter().any(|s| !s.pending) {
            let direct: Vec<Option<u32>> = (0..r.screens.len()).map(|k| if sharing || want_screenshot || recording_on { None } else { r.direct_client(k) }).collect();
            let compose = sharing || want_screenshot || recording_on || direct.iter().any(Option::is_none);
            let started = Instant::now();
            let period = r.screens.iter().map(|s| s.mode.vrefresh()).filter(|&hz| hz > 0).max().map_or(0.0, |hz| 1000.0 / hz as f32);
            let dt = crate::times::paced_dt(since_draw, period, animating);
            if let Some(a) = r.comp.render_gpu_with(dt, compose) {
                animating = a;
                since_draw = 0.0;
                if compose {
                    // only what changed on the composed picture goes to the screens
                    let changed = r.comp.gpu().and_then(|g| g.scene.as_ref()).map(|s| s.last_damage);
                    match changed {
                        Some(Some((x0, y0, x1, y1))) => r.scene_damage.add([Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into())]),
                        Some(None) => {}
                        None => {
                            let (w, h) = (r.comp.canvas.width() as i32, r.comp.canvas.height() as i32);
                            r.scene_damage.add([Rectangle::from_size((w, h).into())]);
                        }
                    }
                }
                r.screens.iter_mut().for_each(|s| s.dirty = true);
                r.stats.0 += 1;
                r.stats.2 += started.elapsed();
                if !sharing {
                    // the sharing service needs to know the screen's size before anyone asks for it
                    let (w, h) = (r.comp.canvas.width() as u32, r.comp.canvas.height() as u32);
                    r.comp.desktop.offer_screen_frame(w, h, &[]);
                }
                if sharing || want_screenshot || recording {
                    match r.comp.read_gpu_frame() {
                        Ok(frame) => {
                            let (w, h) = (r.comp.canvas.width() as u32, r.comp.canvas.height() as u32);
                            if sharing {
                                r.comp.desktop.offer_screen_frame(w, h, &frame);
                            }
                            if recording {
                                r.comp.record_frame(w, h, &frame);
                            }
                            if std::mem::take(&mut want_screenshot) {
                                r.comp.deliver_shot(shot_kind, w, h, &frame);
                            }
                        }
                        Err(e) => eprintln!("kms: reading the screen failed: {e}"),
                    }
                }
            }
            // decide per screen again: the shell may have just opened something over a direct client
            for k in 0..r.screens.len() {
                let d = if sharing || recording_on { None } else { r.direct_client(k) };
                let area = r.area(k);
                let pointer = area.filter(|_| r.soft).map(|a| r.pointer_for(k, a)).unwrap_or((0, 0, 0));
                let s = &r.screens[k];
                if s.pending || !(s.dirty || pointer != s.pointer_shown) {
                    continue;
                }
                // a screen that must leave direct scanout needs the composed picture first
                if d.is_none() && s.direct && !compose {
                    r.comp.mark_dirty();
                    r.screens[k].direct = false;
                    continue;
                }
                r.draw(k, d);
            }
        }
        // a new picture can mean another pointer shape
        r.publish_pointer();
        // clients waiting for a callback while nothing is queued (hidden windows, unchanged content)
        if r.comp.frame_callbacks_waiting() && r.screens.iter().all(|s| !s.pending && !s.dirty) && idle_callbacks.elapsed() >= Duration::from_millis(16) {
            idle_callbacks = Instant::now();
            r.comp.send_frame_callbacks();
        }
        r.comp.update_surface_outputs();
        r.comp.roll_times();
        if !first_shown && r.screens.iter().any(|s| s.frames > 0) {
            first_shown = true;
            crate::startup::mark("first picture shown");
        }
        if r.stats.3.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(5) {
            let shown: u64 = r.screens.iter().map(|s| s.frames).sum();
            if r.stats.0 > 0 {
                println!("kms: {} desktop frames in 5 s ({:.1} ms each to compose), {} screen updates in total, {} screen(s) direct", r.stats.0, r.stats.2.as_secs_f32() * 1000.0 / r.stats.0 as f32, shown, r.screens.iter().filter(|s| s.direct).count());
            }
            r.stats = (0, 0, Duration::ZERO, None);
        }
        if !spawned && !opts.spawn.is_empty() && r.screens.iter().any(|s| s.frames > 0) {
            spawned = true;
            let mut cmd = std::process::Command::new(&opts.spawn[0]);
            glass_shell::links::apply_env(&mut cmd);
            cmd.args(&opts.spawn[1..]).env("WAYLAND_DISPLAY", &r.comp.socket_name).env_remove("DISPLAY").envs(r.comp.x_display().map(|n| ("DISPLAY", format!(":{n}"))));
            child = cmd.spawn().ok();
        }
        if opts.exit_with_child && child.as_mut().is_some_and(|c| c.try_wait().ok().flatten().is_some()) {
            break;
        }
    }
    if let Some(p) = &opts.screenshot {
        let (w, h) = (r.comp.canvas.width() as u32, r.comp.canvas.height() as u32);
        r.comp.mark_dirty();
        r.comp.render_gpu(16.0);
        match r.comp.read_gpu_frame() {
            Ok(frame) => save_screenshot(&mut r.comp, w, h, &frame, Some(p)),
            Err(e) => eprintln!("kms: screenshot failed: {e}"),
        }
    }
    if let Some(mut c) = child {
        let _ = c.kill();
    }
    println!("kms: {} frames shown", r.screens.iter().map(|s| s.frames).sum::<u64>());
    let crtcs: Vec<crtc::Handle> = r.screens.iter().map(|s| s.crtc).collect();
    r.thread.stop();
    if !r.soft {
        // leave no pointer behind for whoever has the screen next
        crtcs.iter().for_each(|&crtc| hide_cursor(&r.device, crtc));
    }
    if tinted.is_some_and(|t| t.0.is_some()) {
        let crtcs: Vec<crtc::Handle> = r.screens.iter().map(|s| s.crtc).collect();
        r.comp.set_screen_tint(&r.device, &crtcs, None);
    }
    r.failed.map_or(Ok(()), Err)
}

fn save_screenshot(comp: &mut Compositor, w: u32, h: u32, frame: &[u8], to: Option<&Path>) {
    let dir = glass_shell::desktop::pictures_dir();
    let p = to.map(Path::to_path_buf).unwrap_or_else(|| {
        let _ = std::fs::create_dir_all(&dir);
        dir.join(format!("Nacre-{}.png", chrono_stamp()))
    });
    let Some(mut pm) = tiny_skia::Pixmap::new(w, h) else { return };
    if pm.data().len() != frame.len() {
        return;
    }
    pm.data_mut().copy_from_slice(frame);
    match pm.save_png(&p) {
        Ok(()) => {
            println!("kms: screenshot {}", p.display());
            if to.is_none() {
                comp.desktop.notify("Screenshot saved", &p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
            }
        }
        Err(e) => eprintln!("kms: screenshot failed: {e}"),
    }
}
