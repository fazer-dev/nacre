//! The desktop's own drawing painted on the graphics chip: a layer's recorded calls (`glass_ui::canvas::Cmd`) drawn
//! into the layer's texture. Shapes are distance fields (rounded boxes, circles, outlines, lines, gradients), text comes
//! from a glyph atlas filled from the canvas's own glyphs, pictures are textures. Paths with no shader of their own
//! (polygons, polylines, scaled pictures) are painted on the processor into a small patch and drawn as a picture.
//! Clips work as on the processor: every clip rectangle, the innermost rounded one rounded; text only by the last
//! clip's rectangle.
use glass_ui::canvas::{rrect_path, Cmd, Glyph};
use glass_ui::Rect;
use smithay::backend::renderer::gles::ffi;
use std::collections::HashMap;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

const VERTEX: &str = "#version 100
attribute vec4 a_pos;
attribute vec4 a_shape;
attribute vec4 a_col;
attribute vec4 a_col2;
attribute vec4 a_clip;
attribute vec4 a_rclip;
attribute vec4 a_misc;
uniform vec2 u_size;
varying vec4 v_pos;
varying vec4 v_shape;
varying vec4 v_col;
varying vec4 v_col2;
varying vec4 v_clip;
varying vec4 v_rclip;
varying vec4 v_misc;
void main() {
    v_pos = a_pos; v_shape = a_shape; v_col = a_col; v_col2 = a_col2; v_clip = a_clip; v_rclip = a_rclip; v_misc = a_misc;
    gl_Position = vec4(a_pos.x / u_size.x * 2.0 - 1.0, a_pos.y / u_size.y * 2.0 - 1.0, 0.0, 1.0);
}";

const FRAGMENT: &str = "#version 100
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
varying vec4 v_pos;
varying vec4 v_shape;
varying vec4 v_col;
varying vec4 v_col2;
varying vec4 v_clip;
varying vec4 v_rclip;
varying vec4 v_misc;
uniform sampler2D atlas;
uniform sampler2D picture;
float sd_rrect(vec2 p, vec2 size, float r) {
    vec2 h = size * 0.5;
    r = clamp(r, 0.0, min(h.x, h.y));
    vec2 q = abs(p - h) - (h - vec2(r));
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
}
void main() {
    vec2 fc = gl_FragCoord.xy;
    if (fc.x < v_clip.x || fc.y < v_clip.y || fc.x > v_clip.z || fc.y > v_clip.w) discard;
    float clipcov = 1.0;
    if (v_misc.y > 0.0) {
        clipcov = clamp(0.5 - sd_rrect(fc - v_rclip.xy, v_rclip.zw - v_rclip.xy, v_misc.y), 0.0, 1.0);
    }
    float kind = v_misc.x;
    vec2 l = v_pos.zw;
    if (kind > 2.5) {
        // a picture (premultiplied), its corners rounded by shape.z
        vec4 t = texture2D(picture, v_misc.zw);
        float c = v_shape.z > 0.0 ? clamp(0.5 - sd_rrect(l, v_shape.xy, v_shape.z), 0.0, 1.0) : 1.0;
        gl_FragColor = t * (c * clipcov);
        return;
    }
    float cov;
    vec4 col = v_col;
    if (kind < 0.5) {
        // a rounded box: filled, or outlined (shape.w = line width), with a vertical gradient from col to col2
        float d = sd_rrect(l, v_shape.xy, v_shape.z);
        cov = v_shape.w > 0.0 ? clamp(v_shape.w * 0.5 + 0.5 - abs(d), 0.0, 1.0) : clamp(0.5 - d, 0.0, 1.0);
        col = mix(v_col, v_col2, clamp(l.y / max(v_shape.y, 1.0), 0.0, 1.0));
    } else if (kind < 1.5) {
        // a line with round ends: from the local origin along shape.xy, half width shape.z
        vec2 ba = v_shape.xy;
        float t = clamp(dot(l, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
        cov = clamp(v_shape.z + 0.5 - length(l - ba * t), 0.0, 1.0);
    } else {
        // a glyph's coverage
        cov = texture2D(atlas, v_misc.zw).a;
    }
    gl_FragColor = vec4(col.rgb * col.a, col.a) * (cov * clipcov);
}";

/// Floats per vertex: seven vec4 attributes.
const STRIDE: usize = 28;
const ATLAS: i32 = 2048;

#[derive(Clone, Copy)]
struct Clip {
    /// Every clip rectangle intersected (layer pixels).
    rect: [f32; 4],
    /// The innermost rounded clip and its radius (0: none).
    round: [f32; 4],
    radius: f32,
    /// The last clip's rectangle alone (text).
    last: [f32; 4],
}

struct Picture {
    tex: u32,
    w: i32,
    h: i32,
    used: u64,
}

pub struct Painter {
    program: u32,
    u_size: i32,
    vbo: u32,
    atlas: u32,
    /// Where each glyph is in the atlas (x, y), and the shelf being filled (x, y, its height).
    glyphs: HashMap<u64, (i32, i32)>,
    shelf: (i32, i32, i32),
    pictures: HashMap<u64, Picture>,
    frame: u64,
    verts: Vec<f32>,
    /// Calls painted / pictures uploaded in the last `paint`.
    pub drawn: u32,
    pub uploads: u32,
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

const ATTRIBUTES: [&std::ffi::CStr; 7] = [c"a_pos", c"a_shape", c"a_col", c"a_col2", c"a_clip", c"a_rclip", c"a_misc"];

fn fingerprint(d: &[u8]) -> u64 {
    let mut lanes = [0xcbf29ce484222325u64 ^ d.len() as u64, 0x9e3779b97f4a7c15, 0xc2b2ae3d27d4eb4f, 0x165667b19e3779f9];
    let mix = |h: u64, v: u64| (h.rotate_left(5) ^ v).wrapping_mul(0x517cc1b727220a95);
    let mut blocks = d.chunks_exact(32);
    for b in &mut blocks {
        for (lane, v) in lanes.iter_mut().zip(b.chunks_exact(8)) {
            *lane = mix(*lane, u64::from_le_bytes(v.try_into().unwrap()));
        }
    }
    let h = lanes[1..].iter().fold(lanes[0], |h, &l| mix(h, l));
    blocks.remainder().iter().fold(h, |h, &b| mix(h, b as u64))
}

fn straight(c: [u8; 4]) -> [f32; 4] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0]
}

impl Painter {
    pub fn new(gl: &ffi::Gles2) -> Result<Painter, String> {
        unsafe {
            let v = compile(gl, ffi::VERTEX_SHADER, VERTEX)?;
            let f = compile(gl, ffi::FRAGMENT_SHADER, FRAGMENT)?;
            let p = gl.CreateProgram();
            gl.AttachShader(p, v);
            gl.AttachShader(p, f);
            for (i, n) in ATTRIBUTES.iter().enumerate() {
                gl.BindAttribLocation(p, i as u32, n.as_ptr() as *const _);
            }
            gl.LinkProgram(p);
            gl.DeleteShader(v);
            gl.DeleteShader(f);
            let mut ok = 0;
            gl.GetProgramiv(p, ffi::LINK_STATUS, &mut ok);
            if ok == 0 {
                gl.DeleteProgram(p);
                return Err("painter: shader link failed".into());
            }
            gl.UseProgram(p);
            gl.Uniform1i(gl.GetUniformLocation(p, c"atlas".as_ptr() as *const _), 0);
            gl.Uniform1i(gl.GetUniformLocation(p, c"picture".as_ptr() as *const _), 1);
            let u_size = gl.GetUniformLocation(p, c"u_size".as_ptr() as *const _);
            gl.UseProgram(0);
            let mut vbo = 0;
            gl.GenBuffers(1, &mut vbo);
            let mut atlas = 0;
            gl.GenTextures(1, &mut atlas);
            gl.BindTexture(ffi::TEXTURE_2D, atlas);
            gl.TexImage2D(ffi::TEXTURE_2D, 0, ffi::ALPHA as i32, ATLAS, ATLAS, 0, ffi::ALPHA, ffi::UNSIGNED_BYTE, std::ptr::null());
            Self::nearest(gl);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            Ok(Painter { program: p, u_size, vbo, atlas, glyphs: HashMap::new(), shelf: (0, 0, 0), pictures: HashMap::new(), frame: 0, verts: vec![], drawn: 0, uploads: 0 })
        }
    }
    unsafe fn nearest(gl: &ffi::Gles2) {
        unsafe {
            for (k, v) in [(ffi::TEXTURE_MIN_FILTER, ffi::NEAREST), (ffi::TEXTURE_MAG_FILTER, ffi::NEAREST), (ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE), (ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE)] {
                gl.TexParameteri(ffi::TEXTURE_2D, k, v as i32);
            }
        }
    }
    pub fn destroy(self, gl: &ffi::Gles2) {
        unsafe {
            gl.DeleteProgram(self.program);
            gl.DeleteBuffers(1, &self.vbo);
            gl.DeleteTextures(1, &self.atlas);
            for p in self.pictures.into_values() {
                gl.DeleteTextures(1, &p.tex);
            }
        }
    }

    /// A glyph's place in the atlas (uploaded when new). None when it does not fit even in an empty atlas.
    unsafe fn glyph(&mut self, gl: &ffi::Gles2, g: &Glyph, mask: &[u8]) -> Option<(i32, i32)> {
        if let Some(&at) = self.glyphs.get(&g.id) {
            return Some(at);
        }
        let (w, h) = (g.w as i32 + 1, g.h as i32 + 1);
        if w > ATLAS || h > ATLAS {
            return None;
        }
        let (mut x, mut y, mut sh) = self.shelf;
        if x + w > ATLAS {
            (x, y, sh) = (0, y + sh, 0);
        }
        if y + h > ATLAS {
            // full: start over (glyphs are uploaded again as they are needed)
            self.glyphs.clear();
            (x, y, sh) = (0, 0, 0);
        }
        unsafe {
            gl.BindTexture(ffi::TEXTURE_2D, self.atlas);
            gl.PixelStorei(ffi::UNPACK_ALIGNMENT, 1);
            gl.TexSubImage2D(ffi::TEXTURE_2D, 0, x, y, g.w as i32, g.h as i32, ffi::ALPHA, ffi::UNSIGNED_BYTE, mask.as_ptr() as *const _);
            gl.PixelStorei(ffi::UNPACK_ALIGNMENT, 4);
        }
        self.shelf = (x + w, y, sh.max(h));
        self.glyphs.insert(g.id, (x, y));
        self.uploads += 1;
        Some((x, y))
    }

    /// A picture's texture (uploaded when new; kept while it is used).
    unsafe fn picture(&mut self, gl: &ffi::Gles2, pm: &Pixmap) -> (u32, i32, i32) {
        let key = fingerprint(pm.data()) ^ ((pm.width() as u64) << 40 | pm.height() as u64);
        let frame = self.frame;
        if let Some(p) = self.pictures.get_mut(&key) {
            p.used = frame;
            return (p.tex, p.w, p.h);
        }
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let mut t = 0;
        unsafe {
            gl.GenTextures(1, &mut t);
            gl.BindTexture(ffi::TEXTURE_2D, t);
            gl.PixelStorei(ffi::UNPACK_ALIGNMENT, 4);
            gl.TexImage2D(ffi::TEXTURE_2D, 0, ffi::RGBA as i32, w, h, 0, ffi::RGBA, ffi::UNSIGNED_BYTE, pm.data().as_ptr() as *const _);
            Self::nearest(gl);
            // (unit 0 holds the glyph atlas while painting)
            gl.BindTexture(ffi::TEXTURE_2D, self.atlas);
        }
        self.uploads += 1;
        self.pictures.insert(key, Picture { tex: t, w, h, used: frame });
        (t, w, h)
    }

    #[allow(clippy::too_many_arguments)]
    fn quad(&mut self, r: [f32; 4], local0: [f32; 2], shape: [f32; 4], col: [f32; 4], col2: [f32; 4], clip: [f32; 4], rclip: [f32; 4], misc: [f32; 2], uv: [f32; 4]) {
        let [x0, y0, x1, y1] = r;
        for (cx, cy, u, v) in [(x0, y0, uv[0], uv[1]), (x1, y0, uv[2], uv[1]), (x0, y1, uv[0], uv[3]), (x0, y1, uv[0], uv[3]), (x1, y0, uv[2], uv[1]), (x1, y1, uv[2], uv[3])] {
            self.verts.extend_from_slice(&[cx, cy, cx - local0[0], cy - local0[1]]);
            self.verts.extend_from_slice(&shape);
            self.verts.extend_from_slice(&col);
            self.verts.extend_from_slice(&col2);
            self.verts.extend_from_slice(&clip);
            self.verts.extend_from_slice(&rclip);
            self.verts.extend_from_slice(&[misc[0], misc[1], u, v]);
        }
    }

    unsafe fn flush(&mut self, gl: &ffi::Gles2) {
        if self.verts.is_empty() {
            return;
        }
        unsafe {
            gl.BindBuffer(ffi::ARRAY_BUFFER, self.vbo);
            gl.BufferData(ffi::ARRAY_BUFFER, (self.verts.len() * 4) as isize, self.verts.as_ptr() as *const _, ffi::STREAM_DRAW);
            for i in 0..ATTRIBUTES.len() {
                gl.EnableVertexAttribArray(i as u32);
                gl.VertexAttribPointer(i as u32, 4, ffi::FLOAT, ffi::FALSE, (STRIDE * 4) as i32, (i * 16) as *const _);
            }
            gl.DrawArrays(ffi::TRIANGLES, 0, (self.verts.len() / STRIDE) as i32);
            for i in 0..ATTRIBUTES.len() {
                gl.DisableVertexAttribArray(i as u32);
            }
            gl.BindBuffer(ffi::ARRAY_BUFFER, 0);
        }
        self.verts.clear();
    }

    /// Paint `cmds` into framebuffer `fbo` (a layer of `size` pixels whose top-left is screen pixel `origin`).
    /// `scale` is the canvas's (for `ImageK`, recorded in logical units); `glyphs` lays out text.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn paint(&mut self, gl: &ffi::Gles2, fbo: u32, size: (i32, i32), origin: (i32, i32), scale: f32, cmds: &[Cmd], glyphs: &mut dyn FnMut(&Cmd) -> Vec<Glyph>) {
        self.frame += 1;
        self.drawn = 0;
        self.uploads = 0;
        let (w, h) = (size.0 as f32, size.1 as f32);
        let (ox, oy) = (origin.0 as f32, origin.1 as f32);
        let whole = [0.0, 0.0, w, h];
        let mut clip = Clip { rect: whole, round: whole, radius: 0.0, last: whole };
        unsafe {
            gl.BindFramebuffer(ffi::FRAMEBUFFER, fbo);
            gl.Viewport(0, 0, size.0, size.1);
            gl.Disable(ffi::SCISSOR_TEST);
            gl.ClearColor(0.0, 0.0, 0.0, 0.0);
            gl.Clear(ffi::COLOR_BUFFER_BIT);
            gl.Enable(ffi::BLEND);
            gl.BlendFunc(ffi::ONE, ffi::ONE_MINUS_SRC_ALPHA);
            gl.UseProgram(self.program);
            gl.Uniform2f(self.u_size, w, h);
            gl.ActiveTexture(ffi::TEXTURE0);
            gl.BindTexture(ffi::TEXTURE_2D, self.atlas);
        }
        let rel = |r: Rect| Rect::new(r.x - ox, r.y - oy, r.w, r.h);
        for c in cmds {
            self.drawn += 1;
            let (cr, rr, rad) = (clip.rect, clip.round, clip.radius);
            match c {
                Cmd::Clip(stack) => {
                    let mut rect = whole;
                    let (mut round, mut radius) = (whole, 0.0);
                    for &(x0, y0, x1, y1, r) in stack {
                        let (x0, y0, x1, y1) = (x0 as f32 - ox, y0 as f32 - oy, x1 as f32 - ox, y1 as f32 - oy);
                        rect = [rect[0].max(x0), rect[1].max(y0), rect[2].min(x1), rect[3].min(y1)];
                        if r > 0.0 {
                            (round, radius) = ([x0, y0, x1, y1], r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0));
                        }
                    }
                    let last = stack.last().map(|&(x0, y0, x1, y1, _)| [x0 as f32 - ox, y0 as f32 - oy, x1 as f32 - ox, y1 as f32 - oy]).unwrap_or(whole);
                    clip = Clip { rect, round, radius, last };
                }
                Cmd::FillRRect { r, rad: k, c } => self.rrect(rel(*r), *k, 0.0, straight(*c), straight(*c), cr, rr, rad),
                Cmd::StrokeRRect { r, rad: k, w: lw, c } => self.rrect(rel(*r), *k, *lw, straight(*c), straight(*c), cr, rr, rad),
                Cmd::VGradient { r, rad: k, top, bottom } => self.rrect(rel(*r), *k, 0.0, straight(*top), straight(*bottom), cr, rr, rad),
                Cmd::Circle { cx, cy, r, c } => self.rrect(Rect::new(cx - r - ox, cy - r - oy, 2.0 * r, 2.0 * r), *r, 0.0, straight(*c), straight(*c), cr, rr, rad),
                Cmd::Line { x0, y0, x1, y1, w: lw, c } => {
                    let (ax, ay, bx, by) = (x0 - ox, y0 - oy, x1 - ox, y1 - oy);
                    let m = lw / 2.0 + 1.0;
                    let b = [ax.min(bx) - m, ay.min(by) - m, ax.max(bx) + m, ay.max(by) + m];
                    self.quad(b, [ax, ay], [bx - ax, by - ay, lw / 2.0, 0.0], straight(*c), straight(*c), cr, rr, [1.0, rad], [0.0; 4]);
                }
                Cmd::Text { c: colour, .. } => {
                    let col = straight(*colour);
                    let last = clip.last;
                    for g in glyphs(c) {
                        let (gx, gy) = (g.x as f32 - ox, g.y as f32 - oy);
                        if gx >= w || gy >= h || gx + g.w as f32 <= 0.0 || gy + g.h as f32 <= 0.0 {
                            continue;
                        }
                        if let Some(mask) = &g.mask {
                            let Some((ax, ay)) = (unsafe { self.glyph(gl, &g, mask) }) else { continue };
                            let k = 1.0 / ATLAS as f32;
                            let uv = [ax as f32 * k, ay as f32 * k, (ax + g.w as i32) as f32 * k, (ay + g.h as i32) as f32 * k];
                            self.quad([gx, gy, gx + g.w as f32, gy + g.h as f32], [gx, gy], [0.0; 4], col, col, last, whole, [2.0, 0.0], uv);
                        } else if let Some(pm) = &g.picture {
                            // a picture glyph, faded by the text's alpha
                            let mut faded = pm.clone();
                            if colour[3] < 255 {
                                faded.data_mut().iter_mut().for_each(|v| *v = (*v as u32 * colour[3] as u32 / 255) as u8);
                            }
                            unsafe { self.image(gl, &faded, gx, gy, 0.0, last, whole, 0.0) };
                        }
                    }
                }
                Cmd::Image { x, y, img } => unsafe { self.image(gl, img, *x as f32 - ox, *y as f32 - oy, 0.0, cr, rr, rad) },
                Cmd::ImageRounded { x, y, img, rad: k } => unsafe { self.image(gl, img, *x as f32 - ox, *y as f32 - oy, *k, cr, rr, rad) },
                Cmd::ImageK { x, y, img, k, rad: corner } => {
                    let (px, py) = (x * scale - ox, y * scale - oy);
                    if (k - 1.0).abs() < 1e-3 && (px - px.round()).abs() < 1e-2 && (py - py.round()).abs() < 1e-2 {
                        unsafe { self.image(gl, img, px.round(), py.round(), corner * scale, cr, rr, rad) };
                    } else {
                        // scaled: painted on the processor as on the canvas, then drawn as a picture
                        let (iw, ih) = (img.width() as f32 * k, img.height() as f32 * k);
                        let (bx, by) = (px.floor(), py.floor());
                        if let Some(mut patch) = Pixmap::new((iw + px - bx).ceil().max(1.0) as u32, (ih + py - by).ceil().max(1.0) as u32) {
                            let mut paint = Paint::default();
                            let quality = if (k - 1.0).abs() < 1e-3 { tiny_skia::FilterQuality::Nearest } else { tiny_skia::FilterQuality::Bicubic };
                            paint.shader = tiny_skia::Pattern::new(img.as_ref().as_ref(), tiny_skia::SpreadMode::Pad, quality, 1.0, Transform::from_translate(px - bx, py - by).pre_scale(*k, *k));
                            paint.anti_alias = true;
                            let r = Rect::new(px - bx, py - by, iw, ih);
                            if *corner > 0.0 {
                                patch.fill_path(&rrect_path(r, corner * scale), &paint, FillRule::Winding, Transform::identity(), None);
                            } else if let Some(rect) = tiny_skia::Rect::from_xywh(r.x, r.y, r.w, r.h) {
                                patch.fill_rect(rect, &paint, Transform::identity(), None);
                            }
                            unsafe { self.image(gl, &patch, bx, by, 0.0, cr, rr, rad) };
                        }
                    }
                }
                Cmd::ImageFit { r, img } => {
                    let s = (r.w / img.width() as f32).min(r.h / img.height() as f32);
                    if !(s.is_finite() && s > 0.0) {
                        continue;
                    }
                    let (iw, ih) = (img.width() as f32 * s, img.height() as f32 * s);
                    let (x, y) = (r.x + (r.w - iw) / 2.0 - ox, r.y + (r.h - ih) / 2.0 - oy);
                    let (bx, by) = (x.floor(), y.floor());
                    if let Some(mut patch) = Pixmap::new((iw + x - bx).ceil().max(1.0) as u32, (ih + y - by).ceil().max(1.0) as u32) {
                        let mut paint = Paint::default();
                        paint.shader = tiny_skia::Pattern::new(img.as_ref().as_ref(), tiny_skia::SpreadMode::Pad, tiny_skia::FilterQuality::Bicubic, 1.0, Transform::from_translate(x - bx, y - by).pre_scale(s, s));
                        paint.anti_alias = true;
                        if let Some(rect) = tiny_skia::Rect::from_xywh(x - bx, y - by, iw, ih) {
                            patch.fill_rect(rect, &paint, Transform::identity(), None);
                        }
                        unsafe { self.image(gl, &patch, bx, by, 0.0, cr, rr, rad) };
                    }
                }
                Cmd::FillPoly { pts, c } => unsafe { self.path_patch(gl, pts, None, *c, (ox, oy), cr, rr, rad) },
                Cmd::Polyline { pts, w: lw, c } => unsafe { self.path_patch(gl, pts, Some(*lw), *c, (ox, oy), cr, rr, rad) },
                // (layers with these are painted on the processor: see `Cmd::gpu_ok`)
                Cmd::BlurBackdrop { .. } => {}
            }
        }
        unsafe {
            self.flush(gl);
            gl.UseProgram(0);
            gl.ActiveTexture(ffi::TEXTURE1);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.ActiveTexture(ffi::TEXTURE0);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
        }
        // pictures not used for a while give their textures back
        if self.pictures.len() > 96 {
            let old: Vec<u64> = self.pictures.iter().filter(|(_, p)| p.used + 600 < self.frame).map(|(k, _)| *k).collect();
            for k in old {
                if let Some(p) = self.pictures.remove(&k) {
                    unsafe { gl.DeleteTextures(1, &p.tex) };
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rrect(&mut self, r: Rect, rad: f32, line: f32, c: [f32; 4], c2: [f32; 4], clip: [f32; 4], round: [f32; 4], clip_rad: f32) {
        let m = line / 2.0 + 1.5;
        let b = [r.x - m, r.y - m, r.right() + m, r.bottom() + m];
        self.quad(b, [r.x, r.y], [r.w, r.h, rad, line], c, c2, clip, round, [0.0, clip_rad], [0.0; 4]);
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn image(&mut self, gl: &ffi::Gles2, pm: &Pixmap, x: f32, y: f32, corner: f32, clip: [f32; 4], round: [f32; 4], clip_rad: f32) {
        unsafe {
            let (tex, w, h) = self.picture(gl, pm);
            self.flush(gl);
            gl.ActiveTexture(ffi::TEXTURE1);
            gl.BindTexture(ffi::TEXTURE_2D, tex);
            gl.ActiveTexture(ffi::TEXTURE0);
            let (w, h) = (w as f32, h as f32);
            self.quad([x, y, x + w, y + h], [x, y], [w, h, corner, 0.0], [1.0; 4], [1.0; 4], clip, round, [3.0, clip_rad], [0.0, 0.0, 1.0, 1.0]);
            self.flush(gl);
        }
    }

    /// A polygon (filled) or polyline (`line` wide, round joins and ends) painted on the processor into a patch.
    #[allow(clippy::too_many_arguments)]
    unsafe fn path_patch(&mut self, gl: &ffi::Gles2, pts: &[(f32, f32)], line: Option<f32>, c: [u8; 4], (ox, oy): (f32, f32), clip: [f32; 4], round: [f32; 4], clip_rad: f32) {
        if pts.is_empty() {
            return;
        }
        let m = line.map_or(1.0, |w| w / 2.0 + 1.0);
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in pts {
            (x0, y0, x1, y1) = (x0.min(x - ox), y0.min(y - oy), x1.max(x - ox), y1.max(y - oy));
        }
        let (bx, by) = ((x0 - m).floor(), (y0 - m).floor());
        let Some(mut patch) = Pixmap::new(((x1 + m).ceil() - bx).max(1.0) as u32, ((y1 + m).ceil() - by).max(1.0) as u32) else { return };
        let mut pb = PathBuilder::new();
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if line.is_none() {
            pb.close();
        }
        let Some(path) = pb.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
        paint.anti_alias = true;
        // the same transform as the canvas's (screen to layer), then to the patch
        let t = Transform::from_translate(-ox, -oy).post_translate(-bx, -by);
        match line {
            None => patch.fill_path(&path, &paint, FillRule::Winding, t, None),
            Some(w) => patch.stroke_path(&path, &paint, &Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() }, t, None),
        }
        unsafe { self.image(gl, &patch, bx, by, 0.0, clip, round, clip_rad) };
    }
}
