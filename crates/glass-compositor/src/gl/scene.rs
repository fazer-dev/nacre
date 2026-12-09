//! The desktop picture on the GPU: wallpaper, then the shell's layers in order (shadows and glass under each layer's
//! own pixels), with client surfaces composited from their textures where the shell placed them. The result is a
//! texture the display backends show (or tests read back).
use super::shaders;
use glass_ui::canvas::{GlassParams, Layer, Op, SurfaceQuad};
use smithay::backend::{
    allocator::Fourcc,
    renderer::{
        gles::{ffi, GlesError, GlesRenderer, GlesTexture},
        Offscreen,
    },
};
use smithay::utils::{Buffer as BufferCoord, Size};
use tiny_skia::Pixmap;

/// Draws one client surface into the scene texture: (renderer, target, quad, layer alpha, layer scale, anchor).
/// The last argument is the part of the scene being drawn again this frame (x0, y0, x1, y1): nothing outside it may change.
pub type SurfaceDraw<'a> = dyn FnMut(&mut GlesRenderer, &mut GlesTexture, &SurfaceQuad, f32, f32, (f32, f32), (i32, i32, i32, i32)) + 'a;
/// What a client surface shows now, as a number that changes whenever its pixels (or those of its subsurfaces) may have.
pub type SurfaceVersion<'a> = dyn Fn(u64) -> u64 + 'a;
/// Lays out a recorded `Cmd::Text` as glyphs (the canvas's `glyph_run`), for layers painted here.
pub type GlyphRun<'a> = dyn FnMut(&glass_ui::canvas::Cmd) -> Vec<glass_ui::canvas::Glyph> + 'a;

/// A glass pane's blurred backdrop, kept for the next frame: the same pane over the same pixels need not blur again.
struct BlurCache {
    /// Everything that lies under the pane's region, as one number (see `Beneath`).
    key: u64,
    /// The key was seen twice in a row and `half` / `quarter` hold its result.
    saved: bool,
    reg: Region,
    half: Tex,
    quarter: Tex,
}

/// What has been composed so far this frame: (screen rectangle it may have touched, what it was) for each step.
/// A pane's backdrop depends only on the steps whose rectangles reach into its region.
#[derive(Default)]
struct Beneath(Vec<(glass_ui::Rect, u64)>);

impl Beneath {
    fn push(&mut self, r: glass_ui::Rect, what: u64) {
        self.0.push((r, what));
    }
    /// One number for everything under region `reg` (with `extra`: how the pane blurs it).
    fn key(&self, reg: Region, extra: u64) -> u64 {
        let (x0, y0, x1, y1) = (reg.0 as f32, reg.1 as f32, reg.2 as f32, reg.3 as f32);
        let mut h = mix(0x9e3779b97f4a7c15, extra);
        h = mix(h, ((reg.0 as u64) << 48) ^ ((reg.1 as u64) << 32) ^ ((reg.2 as u64) << 16) ^ reg.3 as u64);
        for (r, what) in &self.0 {
            if r.x < x1 && r.right() > x0 && r.y < y1 && r.bottom() > y0 {
                h = mix(h, *what);
            }
        }
        h
    }
}

fn mix(h: u64, v: u64) -> u64 {
    (h.rotate_left(5) ^ v).wrapping_mul(0x517cc1b727220a95)
}
/// A number for anything printable (the GPU operations: a handful per frame).
fn hash_of(v: &impl std::fmt::Debug) -> u64 {
    use std::hash::Hasher;
    struct W(std::collections::hash_map::DefaultHasher);
    impl std::fmt::Write for W {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.write(s.as_bytes());
            Ok(())
        }
    }
    let mut w = W(Default::default());
    let _ = std::fmt::write(&mut w, format_args!("{v:?}"));
    w.0.finish()
}
/// `r` under a layer's transform (scale about `anchor`).
fn transformed(r: glass_ui::Rect, scale: f32, anchor: (f32, f32)) -> glass_ui::Rect {
    glass_ui::Rect::new(anchor.0 + (r.x - anchor.0) * scale, anchor.1 + (r.y - anchor.1) * scale, r.w * scale, r.h * scale)
}

#[derive(Clone, Copy)]
struct Prog {
    id: ffi::types::GLuint,
    /// rect, a, b, c, d, e, f, g
    u: [i32; 8],
}
#[derive(Clone, Copy)]
struct Tex {
    id: ffi::types::GLuint,
    fbo: ffi::types::GLuint,
    w: i32,
    h: i32,
}
#[derive(Clone, Copy, Default)]
struct Uni {
    rect: [f32; 4],
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    e: [f32; 4],
    f: [f32; 4],
    g: [f32; 4],
}
struct Programs {
    blit: Prog,
    dim: Prog,
    shadow: Prog,
    down: Prog,
    blur: Prog,
    glass: Prog,
}
struct Targets {
    scene_fbo: ffi::types::GLuint,
    backdrop: Tex,
    half: Tex,
    half2: Tex,
    quarter: Tex,
    quarter2: Tex,
}
/// A texture that is filled from CPU pixels only when they change.
#[derive(Clone, Copy)]
struct Upload {
    tex: Tex,
    fp: u64,
}

#[derive(PartialEq)]
struct BackgroundLayer {
    raster: Option<(u64, i32, i32)>,
    origin: (i32, i32),
    ops: Vec<Op>,
    alpha: f32,
    scale: f32,
    anchor: (f32, f32),
}

pub struct Scene {
    /// How much the glass does: 0 all of it, 1 without the lens's extra blur, 2 flat tinted panes (no blur at all).
    pub quality: u8,
    size: (i32, i32),
    target: GlesTexture,
    programs: Programs,
    quad: ffi::types::GLuint,
    targets: Targets,
    wallpaper: Option<Upload>,
    /// Which version of the wallpaper that is.
    wallpaper_version: u64,
    layers: Vec<Option<Upload>>,
    background: Option<Tex>,
    background_key: (u64, Vec<BackgroundLayer>),
    background_valid: bool,
    pub glass_ops: u32,
    /// Panes of the last frame whose blur was taken from the one before instead of being done again.
    pub blur_reused: u32,
    blur_cache: Vec<Option<BlurCache>>,
    /// `GLASS_BLUR_CACHE=off`: blur every pane every frame (for comparison).
    pub blur_cache_on: bool,
    /// What the last frame was made of (see `Beneath`): this frame draws again only where the two differ.
    last_items: Vec<(glass_ui::Rect, u64)>,
    /// The region drawn again this frame; everything else on the scene texture is the frame before's.
    damage: Option<Region>,
    /// What the last `render` changed on the scene texture (x0, y0, x1, y1), or None when nothing did.
    pub last_damage: Option<(i32, i32, i32, i32)>,
    /// `GLASS_DAMAGE=off`: draw the whole scene every frame (for comparison).
    pub damage_on: bool,
    /// Paints layers handed over as recorded calls (None: the shaders did not build here).
    painter: Option<super::paint::Painter>,
    /// Layers painted here in the last frame, and of those how many were unchanged (kept as they were).
    pub layers_painted: u32,
    pub layers_kept: u32,
    /// What painting them took on this side (milliseconds, the processor's part: the graphics work on their own).
    pub paint_ms: f32,
}

unsafe fn compile(gl: &ffi::Gles2, kind: u32, src: &str) -> Result<u32, String> {
    unsafe {
        let s = gl.CreateShader(kind);
        let len = src.len() as i32;
        gl.ShaderSource(s, 1, &(src.as_ptr() as *const _), &len);
        gl.CompileShader(s);
        let mut ok = 0;
        gl.GetShaderiv(s, ffi::COMPILE_STATUS, &mut ok);
        if ok == 0 {
            let mut buf = vec![0u8; 2048];
            let mut n = 0;
            gl.GetShaderInfoLog(s, buf.len() as i32, &mut n, buf.as_mut_ptr() as *mut _);
            gl.DeleteShader(s);
            return Err(String::from_utf8_lossy(&buf[..n.max(0) as usize]).into_owned());
        }
        Ok(s)
    }
}
unsafe fn program(gl: &ffi::Gles2, frag: &str) -> Result<Prog, String> {
    unsafe {
        let v = compile(gl, ffi::VERTEX_SHADER, shaders::VERTEX)?;
        let f = compile(gl, ffi::FRAGMENT_SHADER, frag)?;
        let p = gl.CreateProgram();
        gl.AttachShader(p, v);
        gl.AttachShader(p, f);
        gl.BindAttribLocation(p, 0, c"corner".as_ptr() as *const _);
        gl.LinkProgram(p);
        gl.DeleteShader(v);
        gl.DeleteShader(f);
        let mut ok = 0;
        gl.GetProgramiv(p, ffi::LINK_STATUS, &mut ok);
        if ok == 0 {
            gl.DeleteProgram(p);
            return Err("shader link failed".into());
        }
        let loc = |n: &std::ffi::CStr| gl.GetUniformLocation(p, n.as_ptr() as *const _);
        let u = [loc(c"u_rect"), loc(c"u_a"), loc(c"u_b"), loc(c"u_c"), loc(c"u_d"), loc(c"u_e"), loc(c"u_f"), loc(c"u_g")];
        gl.UseProgram(p);
        gl.Uniform1i(loc(c"tex0"), 0);
        gl.Uniform1i(loc(c"tex1"), 1);
        gl.UseProgram(0);
        Ok(Prog { id: p, u })
    }
}
unsafe fn new_tex(gl: &ffi::Gles2, w: i32, h: i32) -> u32 {
    unsafe {
        let mut t = 0;
        gl.GenTextures(1, &mut t);
        gl.BindTexture(ffi::TEXTURE_2D, t);
        gl.TexImage2D(ffi::TEXTURE_2D, 0, ffi::RGBA as i32, w, h, 0, ffi::RGBA, ffi::UNSIGNED_BYTE, std::ptr::null());
        for (k, v) in [(ffi::TEXTURE_MIN_FILTER, ffi::LINEAR), (ffi::TEXTURE_MAG_FILTER, ffi::LINEAR), (ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE), (ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE)] {
            gl.TexParameteri(ffi::TEXTURE_2D, k, v as i32);
        }
        t
    }
}
unsafe fn new_fbo(gl: &ffi::Gles2, tex: u32) -> Result<u32, String> {
    unsafe {
        let mut f = 0;
        gl.GenFramebuffers(1, &mut f);
        gl.BindFramebuffer(ffi::FRAMEBUFFER, f);
        gl.FramebufferTexture2D(ffi::FRAMEBUFFER, ffi::COLOR_ATTACHMENT0, ffi::TEXTURE_2D, tex, 0);
        let ok = gl.CheckFramebufferStatus(ffi::FRAMEBUFFER) == ffi::FRAMEBUFFER_COMPLETE;
        gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
        if !ok {
            gl.DeleteFramebuffers(1, &f);
            return Err("framebuffer incomplete".into());
        }
        Ok(f)
    }
}
unsafe fn render_target(gl: &ffi::Gles2, w: i32, h: i32) -> Result<Tex, String> {
    unsafe {
        let (w, h) = (w.max(1), h.max(1));
        let id = new_tex(gl, w, h);
        Ok(Tex { id, fbo: new_fbo(gl, id)?, w, h })
    }
}
unsafe fn delete(gl: &ffi::Gles2, t: Tex) {
    unsafe {
        if t.fbo != 0 {
            gl.DeleteFramebuffers(1, &t.fbo);
        }
        gl.DeleteTextures(1, &t.id);
    }
}

/// A fast 64-bit fingerprint of every byte (to notice that a layer did not change).
fn fingerprint(d: &[u8]) -> u64 {
    let mix = |h: u64, v: u64| (h.rotate_left(5) ^ v).wrapping_mul(0x517cc1b727220a95);
    // four independent lanes: the processor works on them side by side, several times faster than one chain
    let mut lanes = [0xcbf29ce484222325u64 ^ d.len() as u64, 0x9e3779b97f4a7c15, 0xc2b2ae3d27d4eb4f, 0x165667b19e3779f9];
    let mut blocks = d.chunks_exact(32);
    for b in &mut blocks {
        for (lane, v) in lanes.iter_mut().zip(b.chunks_exact(8)) {
            *lane = mix(*lane, u64::from_le_bytes(v.try_into().unwrap()));
        }
    }
    let h = lanes[1..].iter().fold(lanes[0], |h, &l| mix(h, l));
    blocks.remainder().iter().fold(h, |h, &b| mix(h, b as u64)) | 1
}

/// The relative luminance of an sRGB colour (what the glass shader weighs the writing's contrast with).
fn luminance(c: [u8; 3]) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// Where a layer's own pixels land on the screen.
fn raster_rect(l: &Layer, t: Tex) -> glass_ui::Rect {
    transformed(glass_ui::Rect::new(l.origin.0 as f32, l.origin.1 as f32, t.w as f32, t.h as f32), l.scale, l.anchor)
}
/// How far a shadow or dimming reaches on the screen (as the passes in `render` draw them).
fn op_reach(op: &Op, l: &Layer, screen: glass_ui::Rect) -> glass_ui::Rect {
    match op {
        Op::Shadow { rect, spread, .. } => {
            let r = transformed(*rect, l.scale, l.anchor);
            let (spread, m) = (spread * l.scale, spread * l.scale * 1.7 + 4.0);
            glass_ui::Rect::new(r.x - m, r.y + spread * 0.35 - m, r.w + 2.0 * m, r.h + 2.0 * m)
        }
        _ => screen,
    }
}

/// A pixel rectangle of the scene: x0, y0, x1, y1.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Region(i32, i32, i32, i32);

fn intersect(a: Region, b: Region) -> Option<Region> {
    let r = Region(a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    (r.2 > r.0 && r.3 > r.1).then_some(r)
}
fn union(a: Option<Region>, b: Region) -> Option<Region> {
    if b.2 <= b.0 || b.3 <= b.1 {
        return a;
    }
    Some(match a {
        Some(a) => Region(a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)),
        None => b,
    })
}
/// The whole pixels a rectangle touches.
fn region_of(r: glass_ui::Rect) -> Region {
    Region(r.x.floor() as i32, r.y.floor() as i32, r.right().ceil() as i32, r.bottom().ceil() as i32)
}

/// Where this frame differs from the last: the rectangles of the steps that are not the same at the same place in the
/// order (both lists in drawing order), grown until every glass pane that is drawn again has all of its backdrop region
/// drawn again too. None: nothing changed.
fn damage_between(last: &[(glass_ui::Rect, u64)], now: &[(glass_ui::Rect, u64)], panes: &[(glass_ui::Rect, Region, u64)], screen: Region) -> Option<Region> {
    let mut d = None;
    for k in 0..last.len().max(now.len()) {
        match (last.get(k), now.get(k)) {
            (Some(a), Some(b)) if a.1 == b.1 && region_of(a.0) == region_of(b.0) => {}
            (a, b) => {
                if std::env::var_os("GLASS_DAMAGE_DEBUG").is_some() {
                    eprintln!("damage: step {k}: {a:?} -> {b:?}");
                }
                for (r, _) in a.into_iter().chain(b) {
                    d = union(d, region_of(*r));
                }
            }
        }
    }
    let mut d = intersect(d?, screen)?;
    loop {
        let mut grown = d;
        for (r, reg, _) in panes {
            if intersect(region_of(*r), grown).is_some() {
                grown = union(Some(grown), *reg).unwrap();
            }
        }
        let grown = intersect(grown, screen)?;
        if grown == d {
            return Some(d);
        }
        d = grown;
    }
}

impl Scene {
    pub fn new(renderer: &mut GlesRenderer, size: (i32, i32)) -> Result<Scene, String> {
        let size = (size.0.max(4), size.1.max(4));
        let target: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, Size::<i32, BufferCoord>::from(size)).map_err(|e| e.to_string())?;
        let id = target.tex_id();
        let (programs, quad, targets, painter) = renderer
            .with_context(|gl| unsafe {
                let programs = Programs { blit: program(gl, shaders::BLIT)?, dim: program(gl, shaders::DIM)?, shadow: program(gl, shaders::SHADOW)?, down: program(gl, shaders::DOWN)?, blur: program(gl, if std::env::var("GLASS_BLUR").is_ok_and(|v| v == "reference") { shaders::BLUR_REFERENCE } else { shaders::BLUR })?, glass: program(gl, shaders::GLASS)? };
                let mut quad = 0;
                gl.GenBuffers(1, &mut quad);
                gl.BindBuffer(ffi::ARRAY_BUFFER, quad);
                let corners: [f32; 12] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0];
                gl.BufferData(ffi::ARRAY_BUFFER, std::mem::size_of_val(&corners) as isize, corners.as_ptr() as *const _, ffi::STATIC_DRAW);
                gl.BindBuffer(ffi::ARRAY_BUFFER, 0);
                // the picture is sampled by the display code: no mipmaps, no wrapping
                gl.BindTexture(ffi::TEXTURE_2D, id);
                for (k, v) in [(ffi::TEXTURE_MIN_FILTER, ffi::LINEAR), (ffi::TEXTURE_MAG_FILTER, ffi::LINEAR), (ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE), (ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE)] {
                    gl.TexParameteri(ffi::TEXTURE_2D, k, v as i32);
                }
                let (w, h) = size;
                let targets = Targets { scene_fbo: new_fbo(gl, id)?, backdrop: render_target(gl, w, h)?, half: render_target(gl, w / 2, h / 2)?, half2: render_target(gl, w / 2, h / 2)?, quarter: render_target(gl, w / 4, h / 4)?, quarter2: render_target(gl, w / 4, h / 4)? };
                gl.BindTexture(ffi::TEXTURE_2D, 0);
                let painter = match super::paint::Painter::new(gl) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        eprintln!("gpu: the painter's shaders failed ({e}): the desktop is painted on the processor");
                        None
                    }
                };
                Ok::<_, String>((programs, quad, targets, painter))
            })
            .map_err(|e| e.to_string())??;
        Ok(Scene { quality: 0, size, target, programs, quad, targets, wallpaper: None, wallpaper_version: 0, layers: vec![], background: None, background_key: (0, vec![]), background_valid: false, glass_ops: 0, blur_reused: 0, blur_cache: vec![], blur_cache_on: !std::env::var("GLASS_BLUR_CACHE").is_ok_and(|v| v == "off"), last_items: vec![], damage: None, last_damage: None, damage_on: !std::env::var("GLASS_DAMAGE").is_ok_and(|v| v == "off"), painter, layers_painted: 0, layers_kept: 0, paint_ms: 0.0 })
    }
    pub fn size(&self) -> (i32, i32) {
        self.size
    }
    /// Can layers be handed over as recorded calls?
    pub fn paints(&self) -> bool {
        self.painter.is_some()
    }
    /// The finished picture (row 0 is the top of the screen).
    pub fn texture(&self) -> &GlesTexture {
        &self.target
    }
    /// Free every GL object. Must be called before dropping a scene that is replaced (textures are not freed by drop).
    pub fn destroy(self, renderer: &mut GlesRenderer) {
        let Scene { programs, quad, targets, wallpaper, layers, background, blur_cache, painter, .. } = self;
        let _ = renderer.with_context(|gl| unsafe {
            for p in [programs.blit, programs.dim, programs.shadow, programs.down, programs.blur, programs.glass] {
                gl.DeleteProgram(p.id);
            }
            gl.DeleteBuffers(1, &quad);
            if let Some(p) = painter {
                p.destroy(gl);
            }
            gl.DeleteFramebuffers(1, &targets.scene_fbo);
            for t in [targets.backdrop, targets.half, targets.half2, targets.quarter, targets.quarter2] {
                delete(gl, t);
            }
            if let Some(t) = background {
                delete(gl, t);
            }
            for c in blur_cache.into_iter().flatten() {
                delete(gl, c.half);
                delete(gl, c.quarter);
            }
            for u in wallpaper.into_iter().chain(layers.into_iter().flatten()) {
                delete(gl, u.tex);
            }
        });
    }

    /// `key`: what the pixels are, when the canvas knows (then they are not read through to find out).
    unsafe fn upload(gl: &ffi::Gles2, slot: &mut Option<Upload>, pm: &Pixmap, key: Option<u64>) {
        unsafe {
            let (w, h) = (pm.width() as i32, pm.height() as i32);
            let fp = key.unwrap_or_else(|| fingerprint(pm.data()));
            if slot.is_some_and(|u| (u.tex.w, u.tex.h) != (w, h)) {
                delete(gl, slot.take().unwrap().tex);
            }
            let u = slot.get_or_insert_with(|| Upload { tex: Tex { id: new_tex(gl, w, h), fbo: 0, w, h }, fp: 0 });
            if u.fp != fp {
                gl.BindTexture(ffi::TEXTURE_2D, u.tex.id);
                gl.PixelStorei(ffi::UNPACK_ALIGNMENT, 4);
                gl.TexSubImage2D(ffi::TEXTURE_2D, 0, 0, 0, w, h, ffi::RGBA, ffi::UNSIGNED_BYTE, pm.data().as_ptr() as *const _);
                u.fp = fp;
            }
        }
    }

    /// Paint a layer handed over as recorded calls into its texture (unless the texture already shows `key`).
    #[allow(clippy::too_many_arguments)]
    unsafe fn paint(gl: &ffi::Gles2, painter: &mut super::paint::Painter, slot: &mut Option<Upload>, l: &Layer, cmds: &[glass_ui::canvas::Cmd], key: u64, scale: f32, glyphs: &mut GlyphRun<'_>, (painted, kept): (&mut u32, &mut u32)) {
        unsafe {
            let (w, h) = (l.pm.width() as i32, l.pm.height() as i32);
            if slot.is_some_and(|u| (u.tex.w, u.tex.h) != (w, h)) {
                delete(gl, slot.take().unwrap().tex);
            }
            let u = slot.get_or_insert_with(|| Upload { tex: Tex { id: new_tex(gl, w, h), fbo: 0, w, h }, fp: 0 });
            // (painted here: not the same pixels as the processor's painting of the same calls)
            let key = key ^ 0x6a09e667f3bcc909;
            if u.fp == key {
                *kept += 1;
                return;
            }
            if u.tex.fbo == 0 {
                match new_fbo(gl, u.tex.id) {
                    Ok(f) => u.tex.fbo = f,
                    Err(e) => {
                        eprintln!("gpu: a layer cannot be painted into ({e})");
                        return;
                    }
                }
            }
            painter.paint(gl, u.tex.fbo, (w, h), l.origin, scale, cmds, glyphs);
            u.fp = key;
            *painted += 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn pass(&self, gl: &ffi::Gles2, p: Prog, fbo: u32, view: (i32, i32), u: &Uni, tex: [u32; 2], blend: bool, scissor: Option<Region>) {
        // into the scene: only inside this frame's damage
        let scissor = match (fbo == self.targets.scene_fbo, self.damage) {
            (true, Some(d)) => match intersect(scissor.unwrap_or(Region(0, 0, self.size.0, self.size.1)), d) {
                Some(r) => Some(r),
                None => return,
            },
            _ => scissor,
        };
        unsafe {
            gl.BindFramebuffer(ffi::FRAMEBUFFER, fbo);
            gl.Viewport(0, 0, view.0, view.1);
            match scissor {
                Some(Region(x0, y0, x1, y1)) => {
                    gl.Enable(ffi::SCISSOR_TEST);
                    gl.Scissor(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0));
                }
                None => gl.Disable(ffi::SCISSOR_TEST),
            }
            if blend {
                gl.Enable(ffi::BLEND);
                gl.BlendFunc(ffi::ONE, ffi::ONE_MINUS_SRC_ALPHA);
            } else {
                gl.Disable(ffi::BLEND);
            }
            gl.UseProgram(p.id);
            for (loc, v) in p.u.iter().zip([&u.rect, &u.a, &u.b, &u.c, &u.d, &u.e, &u.f, &u.g]) {
                if *loc >= 0 {
                    gl.Uniform4fv(*loc, 1, v.as_ptr());
                }
            }
            gl.ActiveTexture(ffi::TEXTURE1);
            gl.BindTexture(ffi::TEXTURE_2D, tex[1]);
            gl.ActiveTexture(ffi::TEXTURE0);
            gl.BindTexture(ffi::TEXTURE_2D, tex[0]);
            gl.BindBuffer(ffi::ARRAY_BUFFER, self.quad);
            gl.EnableVertexAttribArray(0);
            gl.VertexAttribPointer(0, 2, ffi::FLOAT, ffi::FALSE, 0, std::ptr::null());
            gl.DrawArrays(ffi::TRIANGLES, 0, 6);
            gl.DisableVertexAttribArray(0);
            gl.BindBuffer(ffi::ARRAY_BUFFER, 0);
        }
    }
    /// Leave the state as the renderer expects to find it.
    unsafe fn restore(gl: &ffi::Gles2) {
        unsafe {
            gl.UseProgram(0);
            gl.ActiveTexture(ffi::TEXTURE1);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.ActiveTexture(ffi::TEXTURE0);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
            gl.Disable(ffi::SCISSOR_TEST);
            gl.Enable(ffi::BLEND);
            gl.BlendFunc(ffi::ONE, ffi::ONE_MINUS_SRC_ALPHA);
        }
    }

    /// Copy region `from_reg` of the framebuffer `from` into region `to_reg` (the same size) of texture `to`.
    unsafe fn copy_region(gl: &ffi::Gles2, from: u32, from_reg: Region, to: Tex, to_reg: Region) {
        unsafe {
            let (w, h) = ((from_reg.2 - from_reg.0).min(to_reg.2 - to_reg.0), (from_reg.3 - from_reg.1).min(to_reg.3 - to_reg.1));
            if w <= 0 || h <= 0 {
                return;
            }
            gl.BindFramebuffer(ffi::FRAMEBUFFER, from);
            gl.Disable(ffi::SCISSOR_TEST);
            gl.ActiveTexture(ffi::TEXTURE0);
            gl.BindTexture(ffi::TEXTURE_2D, to.id);
            gl.CopyTexSubImage2D(ffi::TEXTURE_2D, 0, to_reg.0, to_reg.1, from_reg.0, from_reg.1, w, h);
        }
    }

    /// The clip under the layer's transform, or None when nothing of it is on screen.
    fn clipped(&self, clip: Option<glass_ui::Rect>, scale: f32, anchor: (f32, f32)) -> Option<Option<Region>> {
        let Some(c) = clip else { return Some(None) };
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let tx = |x: f32| anchor.0 + (x - anchor.0) * scale;
        let ty = |y: f32| anchor.1 + (y - anchor.1) * scale;
        let (x0, y0) = (tx(c.x).floor().clamp(0.0, w), ty(c.y).floor().clamp(0.0, h));
        let (x1, y1) = (tx(c.right()).ceil().clamp(0.0, w), ty(c.bottom()).ceil().clamp(0.0, h));
        (x1 > x0 && y1 > y0).then_some(Some(Region(x0 as i32, y0 as i32, x1 as i32, y1 as i32)))
    }

    /// Where a pane lands on the screen and which region of the screen its look depends on, or None when it is not
    /// on the screen at all.
    fn glass_geometry(&self, g: &GlassParams, scale: f32, anchor: (f32, f32)) -> Option<(glass_ui::Rect, Region)> {
        self.clipped(g.clip, scale, anchor)?;
        let (sw, sh) = (self.size.0, self.size.1);
        let (w, h) = (sw as f32, sh as f32);
        let r = transformed(g.rect, scale, anchor);
        let bezel = g.bezel * scale.max(0.5);
        if r.right() < 0.0 || r.bottom() < 0.0 || r.x > w || r.y > h {
            return None;
        }
        // only the part of the screen this pane can see is copied and blurred: the pane, grown by how far the blur
        // and the lens reach
        let flat = self.quality >= 2 && g.opaque.is_none();
        let blurred = g.blur >= 1.0 && !flat;
        let sigma = (g.blur * 0.27).max(0.3);
        let reach_blur = if blurred { 4.0 * 16.0 * (sigma / 6.0).max(1.0) + 40.0 } else { 40.0 };
        let reach_lens = g.refraction * bezel * 1.15 * (1.0 + 1.1 * g.chromatic) + 4.0;
        // The lens samples the lightly blurred half-resolution image.
        let m = reach_blur.max(reach_lens + 12.0).ceil();
        let reg = Region(((r.x - m).floor().max(0.0) as i32) & !3, ((r.y - m).floor().max(0.0) as i32) & !3, ((r.right() + m).ceil().min(w) as i32).min(sw), ((r.bottom() + m).ceil().min(h) as i32).min(sh));
        Some((r, reg))
    }

    /// Account for a pane in `beneath` without drawing it (what `glass` adds), for layers taken from the kept
    /// background picture.
    fn note_glass(&self, beneath: &mut Beneath, g: &GlassParams, alpha: f32, scale: f32, anchor: (f32, f32)) -> Option<(glass_ui::Rect, Region, u64)> {
        let (r, reg) = self.glass_geometry(g, scale, anchor)?;
        let under = beneath.key(reg, self.quality as u64);
        beneath.push(r, mix(hash_of(&(g, alpha, scale, anchor)), under));
        Some((r, reg, under))
    }

    /// Draw a glass pane. `under` is the key of what lies under its region (from the frame's plan).
    #[allow(clippy::too_many_arguments)]
    unsafe fn glass(&mut self, gl: &ffi::Gles2, under: u64, g: &GlassParams, alpha: f32, scale: f32, anchor: (f32, f32)) {
        let Some(scissor) = self.clipped(g.clip, scale, anchor) else { return };
        let Some((r, reg)) = self.glass_geometry(g, scale, anchor) else { return };
        let slot = self.glass_ops as usize;
        self.glass_ops += 1;
        // outside this frame's damage the pane is on the scene already
        if let Some(d) = self.damage {
            if intersect(region_of(r), d).is_none() {
                return;
            }
        }
        let (sw, sh) = (self.size.0, self.size.1);
        let (w, h) = (sw as f32, sh as f32);
        let (radius, bezel) = (g.radius * scale, g.bezel * scale.max(0.5));
        // (flat panes: nothing under them is copied or blurred; the pane is its tint, as with "Opaque windows")
        let flat = self.quality >= 2 && g.opaque.is_none();
        let flat_tint = g.tint;
        let g = &GlassParams { opaque: if flat { Some([flat_tint[0], flat_tint[1], flat_tint[2], 255]) } else { g.opaque }, ..g.clone() };
        let blurred = g.blur >= 1.0 && !flat;
        let sigma = (g.blur * 0.27).max(0.3);
        let div = |k: i32| Region(reg.0 / k, reg.1 / k, (reg.2 + k - 1) / k, (reg.3 + k - 1) / k);
        let (half, half2, quarter, quarter2, backdrop) = (self.targets.half, self.targets.half2, self.targets.quarter, self.targets.quarter2, self.targets.backdrop);
        // the same pane over the same pixels as last frame: its blur is taken from then
        let cacheable = self.blur_cache_on && blurred && g.opaque.is_none();
        if self.blur_cache.len() <= slot {
            self.blur_cache.resize_with(slot + 1, || None);
        }
        let (mut save, mut reused) = (false, false);
        if cacheable {
            match self.blur_cache[slot].as_mut() {
                Some(c) if c.key == under && c.reg == reg => {
                    if c.saved {
                        reused = true;
                    } else {
                        save = true;
                    }
                }
                // a new pane or new pixels under it: blurred now, kept only if the next frame repeats them
                Some(c) => (c.key, c.reg, c.saved) = (under, reg, false),
                None => {
                    let none = Tex { id: 0, fbo: 0, w: 0, h: 0 };
                    self.blur_cache[slot] = Some(BlurCache { key: under, saved: false, reg, half: none, quarter: none });
                }
            }
            if reused {
                let c = self.blur_cache[slot].as_ref().unwrap();
                let (ch, cq) = (c.half, c.quarter);
                unsafe {
                    Self::copy_region(gl, ch.fbo, Region(0, 0, ch.w, ch.h), half, div(2));
                    Self::copy_region(gl, cq.fbo, Region(0, 0, cq.w, cq.h), quarter, div(4));
                }
                self.blur_reused += 1;
            }
        }
        if g.opaque.is_none() && !reused {
            unsafe {
                // 1. snapshot what is under the glass right now
                gl.BindFramebuffer(ffi::FRAMEBUFFER, self.targets.scene_fbo);
                gl.Disable(ffi::SCISSOR_TEST);
                gl.ActiveTexture(ffi::TEXTURE0);
                gl.BindTexture(ffi::TEXTURE_2D, backdrop.id);
                gl.CopyTexSubImage2D(ffi::TEXTURE_2D, 0, reg.0, reg.1, reg.0, reg.1, reg.2 - reg.0, reg.3 - reg.1);
                let full = |t: Tex| [0.0, 0.0, t.w as f32, t.h as f32];
                // 2. half-resolution copy, lightly blurred (what the lens bends)
                let mut u = Uni { rect: full(half), a: [1.0 / w, 1.0 / h, 0.0, 0.0], e: [half.w as f32, half.h as f32, 0.0, 0.0], ..Default::default() };
                self.pass(gl, self.programs.down, half.fbo, (half.w, half.h), &u, [backdrop.id, 0], false, Some(div(2)));
                u.a = [1.0 / half.w as f32, 0.0, 1.1, 0.0];
                if self.quality == 0 {
                    self.pass(gl, self.programs.blur, half2.fbo, (half2.w, half2.h), &u, [half.id, 0], false, Some(div(2)));
                    u.a = [0.0, 1.0 / half.h as f32, 1.1, 0.0];
                    self.pass(gl, self.programs.blur, half.fbo, (half.w, half.h), &u, [half2.id, 0], false, Some(div(2)));
                }
                // 3. quarter resolution, strongly blurred (the frosted inside)
                if blurred {
                    let mut q = Uni { rect: full(quarter), a: [1.0 / half.w as f32, 1.0 / half.h as f32, 0.0, 0.0], e: [quarter.w as f32, quarter.h as f32, 0.0, 0.0], ..Default::default() };
                    self.pass(gl, self.programs.down, quarter.fbo, (quarter.w, quarter.h), &q, [half.id, 0], false, Some(div(4)));
                    q.a = [1.0 / quarter.w as f32, 0.0, sigma, 0.0];
                    self.pass(gl, self.programs.blur, quarter2.fbo, (quarter2.w, quarter2.h), &q, [quarter.id, 0], false, Some(div(4)));
                    q.a = [0.0, 1.0 / quarter.h as f32, sigma, 0.0];
                    self.pass(gl, self.programs.blur, quarter.fbo, (quarter.w, quarter.h), &q, [quarter2.id, 0], false, Some(div(4)));
                }
                if save {
                    let (h2, q4) = (div(2), div(4));
                    let c = self.blur_cache[slot].as_mut().unwrap();
                    for (t, rg) in [(&mut c.half, h2), (&mut c.quarter, q4)] {
                        let size = (rg.2 - rg.0, rg.3 - rg.1);
                        if (t.w, t.h) != size {
                            if t.id != 0 {
                                delete(gl, *t);
                            }
                            *t = match render_target(gl, size.0, size.1) {
                                Ok(n) => n,
                                Err(_) => Tex { id: 0, fbo: 0, w: 0, h: 0 },
                            };
                        }
                    }
                    if c.half.fbo != 0 && c.quarter.fbo != 0 {
                        let (ch, cq) = (c.half, c.quarter);
                        Self::copy_region(gl, half.fbo, h2, ch, Region(0, 0, ch.w, ch.h));
                        Self::copy_region(gl, quarter.fbo, q4, cq, Region(0, 0, cq.w, cq.h));
                        self.blur_cache[slot].as_mut().unwrap().saved = true;
                    }
                }
            }
        }
        // 4. the glass itself
        let f = |v: u8| v as f32 / 255.0;
        let ug = Uni {
            rect: [r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0],
            a: [radius, bezel, g.refraction, g.chromatic],
            b: [r.x, r.y, r.w, r.h],
            c: match g.opaque {
                Some(o) => [f(o[0]), f(o[1]), f(o[2]), 1.0],
                None => [f(g.tint[0]), f(g.tint[1]), f(g.tint[2]), f(g.tint[3])],
            },
            d: [f(g.border_hi), f(g.border_lo), alpha, if g.legibility { 1.0 } else { 0.0 }],
            f: [f(g.text_dim[0]), f(g.text_dim[1]), f(g.text_dim[2]), g.specular],
            e: [w, h, g.light_angle.to_radians(), if g.opaque.is_some() { 1.0 } else { 0.0 }],
            g: [g.clarity, g.vibrancy, g.depth, luminance(g.text_dim)],
        };
        let t0 = if blurred { quarter.id } else { backdrop.id };
        unsafe { self.pass(gl, self.programs.glass, self.targets.scene_fbo, self.size, &ug, [t0, half.id], true, scissor) }
    }

    /// Compose a frame. `surfaces` draws the client surfaces the layers refer to. `version` changes when the
    /// wallpaper's pixels do: a screen-sized picture is not read through for every frame to find that out.
    /// `version_of` tells what a client surface shows (for keeping blurs of panes over it, and for drawing only what
    /// changed).
    #[allow(clippy::too_many_arguments)]
    pub fn render(&mut self, renderer: &mut GlesRenderer, (wallpaper, version): (&Pixmap, u64), layers: &[Layer], background_layers: usize, fresh: bool, surfaces: &mut SurfaceDraw<'_>, version_of: &SurfaceVersion<'_>, (glyphs, canvas_scale): (&mut GlyphRun<'_>, f32)) -> Result<(), GlesError> {
        self.glass_ops = 0;
        self.blur_reused = 0;
        self.layers_painted = 0;
        self.layers_kept = 0;
        let painting = std::time::Instant::now();
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let screen = glass_ui::Rect::new(0.0, 0.0, w, h);
        let full = Region(0, 0, self.size.0, self.size.1);
        if self.layers.len() < layers.len() {
            self.layers.resize_with(layers.len(), || None);
        }
        // 1. every changed picture to the GPU
        renderer.with_context(|gl| unsafe {
            gl.ActiveTexture(ffi::TEXTURE0);
            for (i, l) in layers.iter().enumerate() {
                // (layers composed before are on the GPU already: they are not even looked through)
                if l.surface.is_none() && l.drawn && (fresh || self.layers[i].is_none()) {
                    match (&l.cmds, l.key, self.painter.as_mut()) {
                        (Some(cmds), Some(key), Some(painter)) => {
                            Self::paint(gl, painter, &mut self.layers[i], l, cmds, key, canvas_scale, glyphs, (&mut self.layers_painted, &mut self.layers_kept));
                        }
                        _ => Self::upload(gl, &mut self.layers[i], &l.pm, l.key),
                    }
                }
            }
            if self.wallpaper.is_none() || self.wallpaper_version != version {
                Self::upload(gl, &mut self.wallpaper, wallpaper, None);
                self.wallpaper_version = version;
            }
            gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
        })?;
        self.paint_ms = painting.elapsed().as_secs_f32() * 1000.0;
        // 2. the plan: every step of the frame, where it lands and what it is; the glass panes with their backdrops
        let mut plan = Beneath::default();
        plan.push(screen, mix(1, version));
        let mut panes = vec![];
        for (i, l) in layers.iter().enumerate() {
            if let Some(q) = &l.surface {
                let mut r = transformed(q.rect, l.scale, l.anchor);
                if let Some(c) = q.clip {
                    let c = transformed(c, l.scale, l.anchor);
                    let (x0, y0) = (r.x.max(c.x), r.y.max(c.y));
                    r = glass_ui::Rect::new(x0, y0, (r.right().min(c.right()) - x0).max(0.0), (r.bottom().min(c.bottom()) - y0).max(0.0));
                }
                plan.push(r, mix(version_of(q.key), hash_of(&(q, l.alpha, l.scale, l.anchor))));
                continue;
            }
            for op in &l.ops {
                match op {
                    Op::Glass(g) => panes.extend(self.note_glass(&mut plan, g, l.alpha, l.scale, l.anchor)),
                    _ => plan.push(op_reach(op, l, screen), hash_of(&(op, l.alpha, l.scale, l.anchor))),
                }
            }
            if let Some(u) = self.layers[i].filter(|_| l.drawn) {
                plan.push(raster_rect(l, u.tex), mix(u.fp, hash_of(&(l.origin, l.alpha, l.scale, l.anchor))));
            }
        }
        // the kept background picture (wallpaper and the layers under every window)
        let count = if layers[..background_layers.min(layers.len())].iter().all(|l| l.surface.is_none()) { background_layers.min(layers.len()) } else { 0 };
        let mut cached = false;
        let mut save_background = false;
        if count > 0 {
            let key = (version, layers[..count].iter().enumerate().map(|(i, l)| BackgroundLayer {
                raster: self.layers[i].filter(|_| l.drawn).map(|u| (u.fp, u.tex.w, u.tex.h)),
                origin: l.origin, ops: l.ops.clone(), alpha: l.alpha, scale: l.scale, anchor: l.anchor,
            }).collect());
            if self.background_key == key {
                cached = self.background_valid;
                save_background = !cached;
            } else {
                // An animated wallpaper or live widget may change every frame.
                // Only copy a full-size snapshot once the background repeats.
                self.background_key = key;
                self.background_valid = false;
            }
        }
        // 3. where it differs from the last frame (all of it when the background is to be kept: that copy is whole)
        let damage = if !self.damage_on || save_background || self.last_items.is_empty() { Some(full) } else { damage_between(&self.last_items, &plan.0, &panes, full) };
        self.last_items = std::mem::take(&mut plan.0);
        self.last_damage = damage.map(|d| (d.0, d.1, d.2, d.3));
        let Some(damage) = damage else { return Ok(()) };
        self.damage = Some(damage);
        // the panes are drawn in the plan's order: in the cached background first
        let pane_count_in_background = if cached {
            layers[..count].iter().map(|l| l.ops.iter().filter(|op| matches!(op, Op::Glass(g) if self.glass_geometry(g, l.scale, l.anchor).is_some())).count()).sum()
        } else {
            0
        };
        let mut pane_keys = panes.iter().map(|p| p.2).skip(pane_count_in_background);
        self.glass_ops = pane_count_in_background as u32;
        // 4. drawing, inside the damage only
        let mut next = 0;
        let mut first = true;
        // runs of shell layers are drawn with our shaders; each client surface goes through the renderer in between
        while first || next < layers.len() {
            let end = layers[next..].iter().position(|l| l.surface.is_some()).map(|p| next + p).unwrap_or(layers.len());
            let skip_to = if first && cached && count <= end { count } else { next };
            renderer.with_context(|gl| unsafe {
                if first {
                    gl.BindFramebuffer(ffi::FRAMEBUFFER, self.targets.scene_fbo);
                    gl.Enable(ffi::SCISSOR_TEST);
                    gl.Scissor(damage.0, damage.1, damage.2 - damage.0, damage.3 - damage.1);
                    gl.ClearColor(0.0, 0.0, 0.0, 1.0);
                    gl.Clear(ffi::COLOR_BUFFER_BIT);
                    let u = Uni { rect: [0.0, 0.0, w, h], a: [1.0, 0.0, 0.0, 0.0], e: [w, h, 0.0, 0.0], ..Default::default() };
                    self.pass(gl, self.programs.blit, self.targets.scene_fbo, self.size, &u, [if cached && count <= end { self.background.unwrap().id } else { self.wallpaper.unwrap().tex.id }, 0], false, None);
                }
                for (i, l) in layers.iter().enumerate().take(end).skip(skip_to) {
                    for op in &l.ops {
                        match op {
                            Op::Shadow { rect, radius, spread, strength, clip } => {
                                let (sc, an) = (l.scale, l.anchor);
                                let Some(scissor) = self.clipped(*clip, sc, an) else { continue };
                                let rect = transformed(*rect, sc, an);
                                let (radius, spread) = (radius * sc, spread * sc);
                                let base = [rect.x, rect.y + spread * 0.35, rect.w, rect.h];
                                let m = spread * 1.7 + 4.0;
                                let u = Uni { rect: [base[0] - m, base[1] - m, base[2] + 2.0 * m, base[3] + 2.0 * m], a: [radius, spread, *strength, l.alpha], b: base, e: [w, h, 0.0, 0.0], ..Default::default() };
                                self.pass(gl, self.programs.shadow, self.targets.scene_fbo, self.size, &u, [0, 0], true, scissor);
                            }
                            Op::Dim(a) => {
                                let u = Uni { rect: [0.0, 0.0, w, h], a: [*a as f32 / 255.0 * l.alpha, 0.0, 0.0, 0.0], e: [w, h, 0.0, 0.0], ..Default::default() };
                                self.pass(gl, self.programs.dim, self.targets.scene_fbo, self.size, &u, [0, 0], true, None);
                            }
                            Op::Glass(g) => {
                                if self.glass_geometry(g, l.scale, l.anchor).is_some() {
                                    let under = pane_keys.next().unwrap_or(0);
                                    self.glass(gl, under, g, l.alpha, l.scale, l.anchor);
                                }
                            }
                        }
                    }
                    if l.drawn {
                        let t = self.layers[i].unwrap().tex;
                        let r = raster_rect(l, t);
                        let u = Uni { rect: [r.x, r.y, r.w, r.h], a: [l.alpha, 0.0, 0.0, 0.0], e: [w, h, 0.0, 0.0], ..Default::default() };
                        self.pass(gl, self.programs.blit, self.targets.scene_fbo, self.size, &u, [t.id, 0], true, None);
                    }
                    if save_background && count == i + 1 {
                        let t = self.background.get_or_insert_with(|| Tex { id: new_tex(gl, self.size.0, self.size.1), fbo: 0, w: self.size.0, h: self.size.1 });
                        gl.BindFramebuffer(ffi::FRAMEBUFFER, self.targets.scene_fbo);
                        gl.Disable(ffi::SCISSOR_TEST);
                        gl.BindTexture(ffi::TEXTURE_2D, t.id);
                        gl.CopyTexSubImage2D(ffi::TEXTURE_2D, 0, 0, 0, 0, 0, t.w, t.h);
                        self.background_valid = true;
                    }
                }
                Self::restore(gl);
            })?;
            first = false;
            if end < layers.len() {
                let l = &layers[end];
                if let Some(q) = &l.surface {
                    surfaces(renderer, &mut self.target, q, l.alpha, l.scale, l.anchor, (damage.0, damage.1, damage.2, damage.3));
                }
                next = end + 1;
            } else {
                next = layers.len();
            }
        }
        self.damage = None;
        // layers that no longer exist give their textures back
        if self.layers.len() > layers.len() + 8 {
            let gone: Vec<Upload> = self.layers.drain(layers.len()..).flatten().collect();
            renderer.with_context(|gl| unsafe {
                for u in gone {
                    delete(gl, u.tex);
                }
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::fingerprint;

    #[test]
    fn a_change_to_any_byte_changes_the_fingerprint() {
        let mut data: Vec<u8> = (0..203u32).map(|i| (i * 7) as u8).collect();
        let before = fingerprint(&data);
        for i in 0..data.len() {
            for bit in [1u8, 128] {
                data[i] ^= bit;
                assert_ne!(fingerprint(&data), before, "byte {i}");
                data[i] ^= bit;
            }
        }
        assert_eq!(fingerprint(&data), before);
        assert_ne!(fingerprint(&data[..202]), before);
        // blocks that change places
        let mut swapped = data.clone();
        swapped[..16].rotate_left(8);
        assert_ne!(fingerprint(&swapped), before);
    }
}
