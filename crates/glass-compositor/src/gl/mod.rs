//! The GPU compositor: an OpenGL ES renderer (EGL on a GBM device), the glass scene, and client surfaces drawn straight
//! from their buffers (dmabuf: no copies).
pub mod paint;
pub mod scene;
pub mod shaders;

use crate::surfaces::tree_bottom_up;
use glass_ui::canvas::SurfaceQuad;
use scene::Scene;
use smithay::{
    backend::{
        allocator::{dmabuf::Dmabuf, gbm::GbmDevice, Fourcc},
        drm::DrmDeviceFd,
        egl::{native::EGLSurfacelessDisplay, EGLContext, EGLDisplay},
        renderer::{
            damage::OutputDamageTracker,
            element::{surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement}, utils::RescaleRenderElement, Kind},
            gles::{ffi, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType},
            utils::{import_surface_tree, with_renderer_surface_state},
            Bind, ExportMem, Frame, ImportDma, Offscreen, Renderer,
        },
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Buffer as BufferCoord, DeviceFd, Logical, Physical, Point, Rectangle, Size, Transform},
};
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

/// One surface of a client that a screen shows directly.
pub type DirectElement = RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>;

/// A client's surfaces as a screen shows them when the client fills it: `origin` is where the visible content starts in
/// the root surface, `scale` the screen's pixels per logical unit.
///
/// The display backend sizes elements by its own scale, which is 1 (it works in screen pixels), so each surface is laid
/// out in units and then enlarged: size and position together.
pub fn direct_elements(renderer: &mut GlesRenderer, root: &WlSurface, origin: (i32, i32), scale: f64) -> Vec<DirectElement> {
    let at: Point<i32, Physical> = (-origin.0, -origin.1).into();
    let surfaces: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = render_elements_from_surface_tree(renderer, root, at, 1.0, 1.0, Kind::Unspecified);
    surfaces.into_iter().map(|e| RescaleRenderElement::from_element(e, (0, 0).into(), scale)).collect()
}

/// A window or pop-up the shell may place in the scene.
#[derive(Clone)]
pub struct SurfaceRef {
    pub surface: WlSurface,
    /// Where the visible content starts inside the root surface, and its size (logical): the xdg window geometry.
    pub origin: (i32, i32),
    pub size: (i32, i32),
}

pub struct GpuState {
    pub renderer: GlesRenderer,
    /// The device buffers are allocated on and clients should render on (None: the surfaceless software renderer of
    /// tests on machines without a render node).
    pub gbm: Option<GbmDevice<DrmDeviceFd>>,
    pub node: PathBuf,
    /// e.g. "NVIDIA GeForce RTX 3060/PCIe/SSE2 · OpenGL ES 3.2 NVIDIA 620.73"
    pub description: String,
    pub software: bool,
    /// How much the glass does (see `Scene::quality`).
    pub quality: u8,
    surface_program: GlesTexProgram,
    pub scene: Option<Scene>,
}

/// The render nodes of this machine (`GLASS_RENDER_NODE` picks one).
pub fn render_nodes() -> Vec<PathBuf> {
    if let Some(n) = std::env::var_os("GLASS_RENDER_NODE") {
        return vec![n.into()];
    }
    let mut v: Vec<PathBuf> = std::fs::read_dir("/dev/dri").into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("renderD"))).collect();
    v.sort();
    v
}

impl GpuState {
    /// A renderer on a render node (no display needed).
    pub fn open_node(node: &Path) -> Result<GpuState, String> {
        let file = std::fs::OpenOptions::new().read(true).write(true).open(node).map_err(|e| format!("{}: {e}", node.display()))?;
        let fd = DrmDeviceFd::new(DeviceFd::from(OwnedFd::from(file)));
        Self::on_device(fd, node.to_path_buf())
    }
    /// A renderer on an already opened DRM device (the display backend's card, or a render node).
    pub fn on_device(fd: DrmDeviceFd, node: PathBuf) -> Result<GpuState, String> {
        let gbm = GbmDevice::new(fd).map_err(|e| format!("{}: no GBM device ({e})", node.display()))?;
        // SAFETY: the GBM device outlives the display (both are kept in this struct)
        let display = unsafe { EGLDisplay::new(gbm.clone()) }.map_err(|e| format!("EGL: {e}"))?;
        Self::on_display(display, Some(gbm), node)
    }
    /// Mesa's software renderer without any device (tests on machines without /dev/dri: `GLASS_GPU=software`). It
    /// composes like a real GPU but cannot show anything or take client buffers by dmabuf.
    pub fn software() -> Result<GpuState, String> {
        // SAFETY: the surfaceless platform needs no native object to outlive it
        let display = unsafe { EGLDisplay::new(EGLSurfacelessDisplay) }.map_err(|e| format!("EGL (surfaceless): {e}"))?;
        Self::on_display(display, None, PathBuf::new())
    }
    fn on_display(display: EGLDisplay, gbm: Option<GbmDevice<DrmDeviceFd>>, node: PathBuf) -> Result<GpuState, String> {
        let context = EGLContext::new(&display).map_err(|e| format!("EGL context: {e}"))?;
        // SAFETY: the context is current only on this thread
        let mut renderer = unsafe { GlesRenderer::new(context) }.map_err(|e| format!("OpenGL ES: {e}"))?;
        let (name, version) = renderer
            .with_context(|gl| unsafe {
                let s = |k| {
                    let p = gl.GetString(k);
                    if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p as *const _).to_string_lossy().into_owned() }
                };
                (s(ffi::RENDERER), s(ffi::VERSION))
            })
            .map_err(|e| e.to_string())?;
        let software = ["llvmpipe", "softpipe", "swrast"].iter().any(|s| name.to_lowercase().contains(s));
        let surface_program = renderer.compile_custom_texture_shader(shaders::SURFACE, &[UniformName::new("shape", UniformType::_4f), UniformName::new("radius", UniformType::_1f)]).map_err(|e| format!("surface shader: {e}"))?;
        Ok(GpuState { renderer, gbm, node, description: format!("{name} · {version}"), software, quality: u8::from(software), surface_program, scene: None })
    }
    /// The first render node that works. `software_ok`: accept a software renderer (llvmpipe).
    pub fn open_any(software_ok: bool) -> Result<GpuState, String> {
        let mut why = vec![];
        for n in render_nodes() {
            match Self::open_node(&n) {
                Ok(g) if g.software && !software_ok => why.push(format!("{}: only a software renderer", n.display())),
                Ok(g) => return Ok(g),
                Err(e) => why.push(e),
            }
        }
        if software_ok && std::env::var("GLASS_GPU").is_ok_and(|v| v == "software") {
            return Self::software().map_err(|e| format!("{}; {e}", why.join("; ")));
        }
        Err(if why.is_empty() { "no render node in /dev/dri".into() } else { why.join("; ") })
    }
    /// Can the desktop hand its layers over as recorded calls (painted here)? Known once a frame was composed.
    pub fn paints(&self) -> bool {
        self.scene.as_ref().is_some_and(|s| s.paints())
    }
    /// Another handle on the device (for explicit sync).
    pub fn device_fd(&self) -> Option<DrmDeviceFd> {
        use std::os::fd::AsFd;
        self.gbm.as_ref()?.as_fd().try_clone_to_owned().ok().map(|f| DrmDeviceFd::new(DeviceFd::from(f)))
    }
    /// The device number of the render node (what clients are told to render on).
    pub fn device_id(&self) -> Option<u64> {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&self.node).ok().map(|m| m.rdev())
    }
    pub fn dmabuf_formats(&self) -> Vec<smithay::backend::allocator::Format> {
        self.renderer.dmabuf_formats().into_iter().collect()
    }
    pub fn can_import(&mut self, d: &Dmabuf) -> bool {
        self.renderer.import_dmabuf(d, None).is_ok()
    }

    /// Compose the shell's layers into the scene texture (size `w` x `h`), drawing client surfaces from `surfaces`.
    #[allow(clippy::too_many_arguments)]
    pub fn compose(&mut self, size: (u32, u32), wallpaper: (&tiny_skia::Pixmap, u64), layers: &[glass_ui::canvas::Layer], background_layers: usize, fresh: bool, surfaces: &HashMap<u64, SurfaceRef>, glyphs: (&mut scene::GlyphRun<'_>, f32)) -> Result<(), String> {
        let size = (size.0 as i32, size.1 as i32);
        if self.scene.as_ref().map(|s| s.size()) != Some((size.0.max(4), size.1.max(4))) {
            if let Some(old) = self.scene.take() {
                old.destroy(&mut self.renderer);
            }
            self.scene = Some(Scene::new(&mut self.renderer, size)?);
        }
        let scene = self.scene.as_mut().unwrap();
        scene.quality = self.quality;
        let program = self.surface_program.clone();
        let full = scene.size();
        let mut draw = |r: &mut GlesRenderer, target: &mut GlesTexture, q: &SurfaceQuad, alpha: f32, scale: f32, anchor: (f32, f32), damage: (i32, i32, i32, i32)| {
            let Some(s) = surfaces.get(&q.key) else { return };
            if let Err(e) = draw_surface(r, &program, target, full, damage, s, q, alpha, scale, anchor) {
                eprintln!("gpu: drawing a client surface failed: {e}");
            }
        };
        let version_of = |key: u64| surfaces.get(&key).map(surface_version).unwrap_or(0);
        scene.render(&mut self.renderer, wallpaper, layers, background_layers, fresh, &mut draw, &version_of, glyphs).map_err(|e| e.to_string())
    }
    /// What a screen of `size` pixels shows of a client placed on it directly, as tightly packed RGBA (tests). Like the
    /// display backend, the screen itself counts one pixel per unit: the elements carry the scale.
    pub fn read_direct(&mut self, root: &WlSurface, origin: (i32, i32), scale: f64, size: (u32, u32)) -> Result<Vec<u8>, String> {
        let (w, h) = (size.0 as i32, size.1 as i32);
        let elements = direct_elements(&mut self.renderer, root, origin, scale);
        let mut target: GlesTexture = self.renderer.create_buffer(Fourcc::Abgr8888, Size::<i32, BufferCoord>::from((w, h))).map_err(|e| e.to_string())?;
        let mut bound = self.renderer.bind(&mut target).map_err(|e| e.to_string())?;
        OutputDamageTracker::new((w, h), 1.0, Transform::Normal).render_output(&mut self.renderer, &mut bound, 0, &elements, [0.0, 0.0, 0.0, 1.0]).map_err(|e| e.to_string())?;
        let map = self.renderer.copy_framebuffer(&bound, Rectangle::from_size(Size::<i32, BufferCoord>::from((w, h))), Fourcc::Abgr8888).map_err(|e| e.to_string())?;
        drop(bound);
        Ok(self.renderer.map_texture(&map).map_err(|e| e.to_string())?.to_vec())
    }
    /// The composed picture as tightly packed RGBA (screenshots, screen sharing, tests).
    pub fn read_scene(&mut self) -> Result<Vec<u8>, String> {
        let scene = self.scene.as_ref().ok_or("nothing has been drawn yet")?;
        let (w, h) = scene.size();
        let mut tex = scene.texture().clone();
        let target = self.renderer.bind(&mut tex).map_err(|e| e.to_string())?;
        let map = self.renderer.copy_framebuffer(&target, Rectangle::from_size(Size::<i32, BufferCoord>::from((w, h))), Fourcc::Abgr8888).map_err(|e| e.to_string())?;
        drop(target);
        Ok(self.renderer.map_texture(&map).map_err(|e| e.to_string())?.to_vec())
    }
}

/// A number that changes whenever a window's surfaces get new content or move within the window.
fn surface_version(s: &SurfaceRef) -> u64 {
    let mut h = ((s.origin.0 as u64) << 32 ^ s.origin.1 as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ ((s.size.0 as u64) << 32 ^ s.size.1 as u64);
    for (surf, (ox, oy)) in tree_bottom_up(&s.surface) {
        let commit = with_renderer_surface_state(&surf, |st| st.current_commit().distance(Some(Default::default())).unwrap_or(0) as u64).unwrap_or(0);
        for v in [smithay::reexports::wayland_server::Resource::id(&surf).protocol_id() as u64, commit, (ox as u64) << 32 ^ oy as u64] {
            h = (h.rotate_left(5) ^ v).wrapping_mul(0x517cc1b727220a95);
        }
    }
    h
}

/// One window (its surface tree) into the scene at `q.rect`, under the layer's transform.
#[allow(clippy::too_many_arguments)]
fn draw_surface(r: &mut GlesRenderer, program: &GlesTexProgram, target: &mut GlesTexture, scene: (i32, i32), damage: (i32, i32, i32, i32), s: &SurfaceRef, q: &SurfaceQuad, alpha: f32, scale: f32, anchor: (f32, f32)) -> Result<(), String> {
    import_surface_tree(r, &s.surface).map_err(|e| e.to_string())?;
    let context = r.context_id();
    let tx = |x: f32| anchor.0 + (x - anchor.0) * scale;
    let ty = |y: f32| anchor.1 + (y - anchor.1) * scale;
    // the window's shape on screen, and what of it may be drawn
    let shape = (tx(q.rect.x), ty(q.rect.y), q.rect.w * scale, q.rect.h * scale);
    let mut limit = (shape.0.floor(), shape.1.floor(), (shape.0 + shape.2).ceil(), (shape.1 + shape.3).ceil());
    if let Some(c) = q.clip {
        limit = (limit.0.max(tx(c.x).floor()), limit.1.max(ty(c.y).floor()), limit.2.min(tx(c.right()).ceil()), limit.3.min(ty(c.bottom()).ceil()));
    }
    limit = (limit.0.max(0.0), limit.1.max(0.0), limit.2.min(scene.0 as f32), limit.3.min(scene.1 as f32));
    // only the part of the scene drawn again this frame
    limit = (limit.0.max(damage.0 as f32), limit.1.max(damage.1 as f32), limit.2.min(damage.2 as f32), limit.3.min(damage.3 as f32));
    if limit.2 <= limit.0 || limit.3 <= limit.1 || s.size.0 <= 0 || s.size.1 <= 0 {
        return Ok(());
    }
    // physical pixels per logical unit of the content
    let (kx, ky) = (shape.2 / s.size.0 as f32, shape.3 / s.size.1 as f32);
    struct Part {
        tex: GlesTexture,
        src: Rectangle<f64, BufferCoord>,
        dst: Rectangle<i32, Physical>,
        transform: Transform,
    }
    let mut parts = vec![];
    for (surf, (ox, oy)) in tree_bottom_up(&s.surface) {
        let part = with_renderer_surface_state(&surf, |st| {
            let tex = st.texture::<GlesTexture>(context.clone())?.clone();
            let view = st.view()?;
            let size = st.buffer_size()?;
            let src = view.src.to_buffer(st.buffer_scale() as f64, st.buffer_transform(), &size.to_f64());
            let at: Point<i32, Logical> = (ox + view.offset.x - s.origin.0, oy + view.offset.y - s.origin.1).into();
            let (x0, y0) = (shape.0 + at.x as f32 * kx, shape.1 + at.y as f32 * ky);
            let (x1, y1) = (shape.0 + (at.x + view.dst.w) as f32 * kx, shape.1 + (at.y + view.dst.h) as f32 * ky);
            let dst = Rectangle::<i32, Physical>::new((x0.round() as i32, y0.round() as i32).into(), ((x1.round() - x0.round()) as i32, (y1.round() - y0.round()) as i32).into());
            Some(Part { tex, src, dst, transform: st.buffer_transform() })
        })
        .flatten();
        parts.extend(part);
    }
    if parts.is_empty() {
        return Ok(());
    }
    let mut bound = r.bind(target).map_err(|e| e.to_string())?;
    let mut frame = r.render(&mut bound, Size::<i32, Physical>::from(scene), Transform::Normal).map_err(|e| e.to_string())?;
    let clip = Rectangle::<i32, Physical>::new((limit.0 as i32, limit.1 as i32).into(), ((limit.2 - limit.0) as i32, (limit.3 - limit.1) as i32).into());
    let uniforms = [Uniform::new("shape", (shape.0, shape.1, shape.2, shape.3)), Uniform::new("radius", q.radius * scale)];
    for p in &parts {
        let Some(mut seen) = p.dst.intersection(clip) else { continue };
        // damage is given relative to the destination
        seen.loc -= p.dst.loc;
        frame.render_texture_from_to(&p.tex, p.src, p.dst, &[seen], &[], p.transform, alpha, Some(program), &uniforms).map_err(|e| e.to_string())?;
    }
    let _sync = frame.finish().map_err(|e| e.to_string())?;
    Ok(())
}
