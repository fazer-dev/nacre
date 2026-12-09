//! CPU canvas: rounded shapes, glass material (blurred backdrop), shadows, text.
use crate::tokens::{Rgba, Tokens};
use crate::Rect;
use std::collections::HashMap;
use tiny_skia::*;

/// A style of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Face {
    #[default]
    Regular,
    Medium,
    Bold,
    Italic,
    BoldItalic,
    /// Every character the same width (code).
    Mono,
    MonoBold,
    /// An installed family chosen for one thing (see `Canvas::custom_face`).
    Custom(u8),
}
/// The font files of the faces beyond regular and medium (Noto, else DejaVu), loaded when first used.
const FACE_FILES: [[&str; 2]; 5] = [
    ["/usr/share/fonts/noto/NotoSans-Bold.ttf", "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf"],
    ["/usr/share/fonts/noto/NotoSans-Italic.ttf", "/usr/share/fonts/TTF/DejaVuSans-Oblique.ttf"],
    ["/usr/share/fonts/noto/NotoSans-BoldItalic.ttf", "/usr/share/fonts/TTF/DejaVuSans-BoldOblique.ttf"],
    ["/usr/share/fonts/noto/NotoSansMono-Regular.ttf", "/usr/share/fonts/TTF/DejaVuSansMono.ttf"],
    ["/usr/share/fonts/noto/NotoSansMono-Bold.ttf", "/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf"],
];

/// A different lettering for the interface's regular and medium text, for one part of the screen (a widget).
#[derive(Clone, Copy)]
struct Lettering {
    regular: Face,
    medium: Face,
    scale: f32,
}

/// One painting call of a layer, recorded (GPU path) and painted when the layer ends. Coordinates are screen pixels,
/// already scaled; text has its size and face resolved (lettering and text scale applied).
#[derive(Clone)]
pub enum Cmd {
    /// The clip stack from here on.
    Clip(Vec<(i32, i32, i32, i32, f32)>),
    Image { x: i32, y: i32, img: std::sync::Arc<Pixmap> },
    ImageFit { r: Rect, img: std::sync::Arc<Pixmap> },
    ImageRounded { x: i32, y: i32, img: std::sync::Arc<Pixmap>, rad: f32 },
    /// `draw_image_k`, in its own (logical) units.
    ImageK { x: f32, y: f32, img: std::sync::Arc<Pixmap>, k: f32, rad: f32 },
    FillRRect { r: Rect, rad: f32, c: Rgba },
    StrokeRRect { r: Rect, rad: f32, w: f32, c: Rgba },
    FillPoly { pts: Vec<(f32, f32)>, c: Rgba },
    Polyline { pts: Vec<(f32, f32)>, w: f32, c: Rgba },
    Circle { cx: f32, cy: f32, r: f32, c: Rgba },
    Line { x0: f32, y0: f32, x1: f32, y1: f32, w: f32, c: Rgba },
    VGradient { r: Rect, rad: f32, top: Rgba, bottom: Rgba },
    BlurBackdrop { r: Rect, rad: f32, blur: f32 },
    Text { x: f32, y: f32, s: String, size: f32, face: Face, c: Rgba },
}

impl Cmd {
    /// A graphics chip can paint it (`BlurBackdrop` reads the layer's own pixels and is painted on the processor).
    pub fn gpu_ok(&self) -> bool {
        !matches!(self, Cmd::BlurBackdrop { .. })
    }
}

/// One glyph of a line of text, placed in screen pixels: a coverage mask (painted in the text's colour) or a picture
/// (emoji, its own colours). `id` names the bitmap: the same id is the same bitmap.
pub struct Glyph {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub id: u64,
    pub mask: Option<Vec<u8>>,
    pub picture: Option<Pixmap>,
}

/// One glyph of a shaped line, relative to the line's start on the baseline.
enum Item {
    Mask { x: f32, y: f32, w: usize, h: usize, data: Vec<u8> },
    Picture { x: f32, y: f32, pm: Pixmap },
}
struct Line {
    items: Vec<Item>,
    width: f32,
}

pub struct Fonts {
    faces: [Option<Option<fontdue::Font>>; 5],
    /// Families chosen for single things, by `Face::Custom` number.
    custom: Vec<(String, Option<fontdue::Font>)>,
    pub regular: fontdue::Font,
    pub medium: fontdue::Font,
    /// The built-in fonts, used for any character the chosen family does not have (arrows, symbols, other scripts).
    pub fallback: fontdue::Font,
    pub fallback_medium: fontdue::Font,
    /// For arrows and other symbols the text fonts do not have.
    pub symbols: Option<fontdue::Font>,
    pub family: String,
}
fn load_font(paths: &[&str]) -> Option<fontdue::Font> {
    for p in paths {
        if let Ok(b) = std::fs::read(p) {
            if let Ok(f) = fontdue::Font::from_bytes(b, fontdue::FontSettings::default()) {
                return Some(f);
            }
        }
    }
    None
}
impl Fonts {
    pub fn load() -> Fonts {
        let reg = load_font(&[
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ])
        .expect("no usable system font found (looked for Noto Sans, DejaVu Sans)");
        let med = load_font(&[
            "/usr/share/fonts/noto/NotoSans-Medium.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ])
        .unwrap_or_else(|| load_font(&["/usr/share/fonts/TTF/DejaVuSans.ttf"]).unwrap());
        let symbols = load_font(&["/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/dejavu/DejaVuSans.ttf"]);
        Fonts { faces: Default::default(), custom: vec![], fallback: reg.clone(), fallback_medium: med.clone(), regular: reg, medium: med, symbols, family: String::new() }
    }
    /// Switch to an installed family (empty or unknown = the built-in one). Returns whether the family is in use.
    pub fn use_family(&mut self, name: &str) -> bool {
        if name.is_empty() {
            self.regular = self.fallback.clone();
            self.medium = self.fallback_medium.clone();
            self.family.clear();
            return true;
        }
        let Some(f) = crate::fonts::find(name) else { return false };
        let rd = |p: &std::path::Path| std::fs::read(p).ok().and_then(|b| fontdue::Font::from_bytes(b, fontdue::FontSettings::default()).ok());
        let Some(reg) = rd(&f.regular) else { return false };
        self.medium = f.medium.as_deref().and_then(rd).unwrap_or_else(|| reg.clone());
        self.regular = reg;
        self.family = f.name;
        true
    }
}

/// Parameters of one glass surface, recorded for the GPU renderer (same fields the CPU `glass()` reads).
#[derive(Clone, Debug, PartialEq)]
pub struct GlassParams {
    pub rect: Rect,
    pub radius: f32,
    pub tint: Rgba,
    pub blur: f32,
    pub refraction: f32,
    pub chromatic: f32,
    pub bezel: f32,
    pub border_hi: u8,
    pub border_lo: u8,
    pub legibility: bool,
    pub text_dim: [u8; 3],
    pub opaque: Option<Rgba>,
    pub specular: f32,
    pub light_angle: f32,
    pub clarity: f32,
    pub vibrancy: f32,
    pub depth: f32,
    /// The clip in force when it was drawn (screen pixels): glass inside a scrolling area stays inside it.
    pub clip: Option<Rect>,
}

/// A GPU operation drawn beneath a layer's own pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Shadow { rect: Rect, radius: f32, spread: f32, strength: f32, clip: Option<Rect> },
    Glass(GlassParams),
    /// Full-screen darkening (launcher scrim).
    Dim(u8),
}

/// A client's surface drawn by the GPU compositor straight from its texture (physical pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceQuad {
    /// Which client surface; the compositor knows the textures.
    pub key: u64,
    /// Where its content goes (before the layer's transform).
    pub rect: Rect,
    /// Corner rounding of `rect`.
    pub radius: f32,
    /// The clip in force: nothing is drawn outside it.
    pub clip: Option<Rect>,
}

/// One drawable surface: GPU ops first, then the CPU-drawn pixels (`pm`, premultiplied RGBA) placed at `origin`.
/// A layer with `surface` holds no pixels of its own: it is that client surface at this place in the stack.
pub struct Layer {
    pub surface: Option<SurfaceQuad>,
    pub origin: (i32, i32),
    pub pm: Pixmap,
    pub ops: Vec<Op>,
    pub alpha: f32,
    /// GPU only: scale about `anchor` (screen coordinates) applied to the layer's ops and pixels.
    pub scale: f32,
    pub anchor: (f32, f32),
    /// True once anything was drawn into `pm` (empty layers skip the upload and blit).
    pub drawn: bool,
    bounds: Rect,
    /// What the pixels are, as a number (recorded painting only): the same key means the same pixels, so a renderer
    /// that still holds a picture with this key need not look at `pm` at all.
    pub key: Option<u64>,
    /// The recorded painting, for a renderer that paints it itself (see `Canvas::gpu_paint`); `pm` is then blank.
    pub cmds: Option<std::sync::Arc<Vec<Cmd>>>,
}

pub struct Canvas {
    pub pm: Pixmap,
    /// Recording mode: drawing goes to layers for the GPU renderer instead of one finished image.
    pub recording: bool,
    pub layers: Vec<Layer>,
    /// Completed wallpaper and widget layers underneath the windows.
    pub background_layers: usize,
    cur: Option<Layer>,
    /// Something was drawn into the current layer (conservatively: a drawing that fell outside it counts too).
    touched: bool,
    origin: (f32, f32),
    /// Shape clip for the innermost clip rect (text clips use the integer rect directly).
    mask: Option<Mask>,
    pub fonts: Fonts,
    /// For the layout check (`GLASS_TEXT_AUDIT=report.txt`): where text is showing, on the screen.
    audit: Option<Vec<(Rect, String)>>,
    glyphs: HashMap<(char, u32, Face), (fontdue::Metrics, Vec<u8>)>,
    lettering: Option<Lettering>,
    /// Where the pointer should change over what was drawn: (area, shape), later ones on top; "" covers what is below.
    cursor_areas: Vec<(Rect, &'static str)>,
    /// Shaped lines, for text that needs other fonts.
    lines: HashMap<(String, u32, Face), std::rc::Rc<Line>>,
    clip: Vec<(i32, i32, i32, i32, f32)>,
    /// Global text-size multiplier (accessibility setting).
    pub text_scale: f32,
    /// UI scale: public drawing calls take logical units and draw `scale` physical pixels per unit.
    scale: f32,
    /// Recolour app icons with this colour when set (the colour tint option).
    pub icon_tint: Option<[u8; 3]>,
    /// The icon style (see `icons::style`).
    pub icon_style: u8,
    /// Layer buffers kept for the next frame (see [`Canvas::recycle`]).
    pool: Vec<Pixmap>,
    /// Recording mode: painting calls are kept as a list per layer and painted when the layer ends (`GLASS_DEFER=off`:
    /// painted at once, as before).
    pub defer: bool,
    cmds: Vec<Cmd>,
    /// Painting calls in `cmds` (not counting clips).
    painted: usize,
    replaying: bool,
    /// Painted layers of the frame before, by key: a layer recorded the same way again takes one of these instead of
    /// being painted (`GLASS_REUSE=off`: always painted).
    kept: HashMap<u64, Pixmap>,
    pub reuse: bool,
    /// Changes whenever the same calls could paint other pixels (another font family).
    fonts_gen: u64,
    /// Layers painted / taken from the frame before, this frame.
    pub layers_painted: u32,
    pub layers_reused: u32,
    /// Layers whose painting is left to the renderer (in `Layer::cmds`), when it can paint every call in them
    /// (`GLASS_RASTER=cpu`: never).
    pub gpu_paint: bool,
    pub layers_handed: u32,
}

/// `src` (premultiplied) over a row of premultiplied pixels, when `inv` = 255 − its alpha.
fn blend_over(row: &mut [u8], src: [u8; 4], inv: u16) {
    // 16-bit words hold two channels each, so that the processor's ordinary vector instructions do this a wide step at a time
    let words = [u16::from(src[0]) | u16::from(src[1]) << 8, u16::from(src[2]) | u16::from(src[3]) << 8];
    #[inline(always)]
    fn go(row: &mut [u8], words: [u16; 2], inv: u16) {
        let div255 = |x: u16| (x + 128 + ((x + 128) >> 8)) >> 8;
        // SAFETY: any bytes are valid u16s, and `align_to` hands out the aligned middle correctly
        let (head, mid, tail) = unsafe { row.align_to_mut::<u16>() };
        if !head.is_empty() || !tail.is_empty() {
            // (never, for a pixmap's own memory: byte by byte, to be safe)
            for (i, d) in row.iter_mut().enumerate() {
                let s = if i % 2 == 0 { words[(i / 2) % 2] & 0xff } else { words[(i / 2) % 2] >> 8 };
                *d = (s + div255(u16::from(*d) * inv)).min(255) as u8;
            }
            return;
        }
        for pair in mid.chunks_exact_mut(2) {
            for k in 0..2 {
                let v = pair[k];
                pair[k] = (div255((v & 0xff) * inv) | div255((v >> 8) * inv) << 8) + words[k];
            }
        }
    }
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx2")]
        unsafe fn wide(row: &mut [u8], words: [u16; 2], inv: u16) {
            go(row, words, inv)
        }
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has AVX2 (just asked)
            return unsafe { wide(row, words, inv) };
        }
    }
    go(row, words, inv)
}

pub fn rrect_path(r: Rect, rad: f32) -> Path {
    let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    let k = 0.5523 * rad;
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rad, y0);
    pb.line_to(x1 - rad, y0);
    pb.cubic_to(x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
    pb.line_to(x1, y1 - rad);
    pb.cubic_to(x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
    pb.line_to(x0 + rad, y1);
    pb.cubic_to(x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
    pb.line_to(x0, y0 + rad);
    pb.cubic_to(x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
    pb.close();
    pb.finish().unwrap_or_else(|| PathBuilder::from_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap()))
}
fn col(c: Rgba) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], c[3])
}
fn paint_color(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(col(c));
    p.anti_alias = true;
    p
}

fn face_number(f: Face) -> u64 {
    match f {
        Face::Regular => 0,
        Face::Medium => 1,
        Face::Bold => 2,
        Face::Italic => 3,
        Face::BoldItalic => 4,
        Face::Mono => 5,
        Face::MonoBold => 6,
        Face::Custom(i) => 100 + i as u64,
    }
}

/// A fast running hash for recorded painting calls.
struct Hash64(u64);
impl Hash64 {
    fn u(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517cc1b727220a95);
    }
    fn f(&mut self, v: f32) {
        self.u(v.to_bits() as u64);
    }
    fn c(&mut self, c: Rgba) {
        self.u(u32::from_le_bytes(c) as u64);
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u(b.len() as u64);
        let mut chunks = b.chunks_exact(8);
        for c in &mut chunks {
            self.u(u64::from_le_bytes(c.try_into().unwrap()));
        }
        for &x in chunks.remainder() {
            self.u(x as u64);
        }
    }
    fn img(&mut self, p: &Pixmap) {
        self.u((p.width() as u64) << 32 | p.height() as u64);
        // four lanes side by side, as the scene's fingerprint does
        let d = p.data();
        let mut lanes = [self.0, 0x9e3779b97f4a7c15, 0xc2b2ae3d27d4eb4f, 0x165667b19e3779f9];
        let mut blocks = d.chunks_exact(32);
        for b in &mut blocks {
            for (lane, v) in lanes.iter_mut().zip(b.chunks_exact(8)) {
                *lane = (lane.rotate_left(5) ^ u64::from_le_bytes(v.try_into().unwrap())).wrapping_mul(0x517cc1b727220a95);
            }
        }
        for l in lanes {
            self.u(l);
        }
        self.bytes(blocks.remainder());
    }
}

// Wide comparisons keep scans of transparent window-sized layers cheap.
fn has_pixels(pm: &Pixmap) -> bool {
    let mut blocks = pm.data().chunks_exact(64);
    blocks.any(|block| block != [0; 64]) || blocks.remainder().iter().any(|&byte| byte != 0)
}

impl Canvas {
    /// Painting calls are recorded now instead of painted (see `defer`).
    fn deferring(&self) -> bool {
        self.defer && self.recording && self.cur.is_some() && !self.replaying
    }
    fn record(&mut self, c: Cmd) {
        self.touched = true;
        self.painted += 1;
        self.cmds.push(c);
    }
    /// The current layer holds paint (recorded or painted).
    fn layer_has_paint(&self) -> bool {
        self.painted > 0 || has_pixels(&self.pm)
    }
    /// Paint the current layer's recorded calls into its pixels (the layer's pixmap and origin are in place).
    fn replay(&mut self) {
        let cmds = std::mem::take(&mut self.cmds);
        self.painted = 0;
        if cmds.iter().all(|c| matches!(c, Cmd::Clip(_))) {
            return;
        }
        let kept = std::mem::take(&mut self.clip);
        self.replaying = true;
        for c in cmds {
            match c {
                Cmd::Clip(v) => {
                    self.clip = v;
                    self.rebuild_mask();
                }
                Cmd::Image { x, y, img } => self.draw_image_p(x, y, &img),
                Cmd::ImageFit { r, img } => self.draw_image_fit_p(r, &img),
                Cmd::ImageRounded { x, y, img, rad } => self.draw_image_rounded_p(x, y, &img, rad),
                Cmd::ImageK { x, y, img, k, rad } => self.draw_image_k(x, y, &img, k, rad),
                Cmd::FillRRect { r, rad, c } => self.fill_rrect_p(r, rad, c),
                Cmd::StrokeRRect { r, rad, w, c } => self.stroke_rrect_p(r, rad, w, c),
                Cmd::FillPoly { pts, c } => self.fill_poly_p(&pts, c),
                Cmd::Polyline { pts, w, c } => self.polyline_p(&pts, w, c),
                Cmd::Circle { cx, cy, r, c } => self.fill_circle_p(cx, cy, r, c),
                Cmd::Line { x0, y0, x1, y1, w, c } => self.line_p(x0, y0, x1, y1, w, c),
                Cmd::VGradient { r, rad, top, bottom } => self.vgradient_rrect_p(r, rad, top, bottom),
                Cmd::BlurBackdrop { r, rad, blur } => self.blur_backdrop_p(r, rad, blur),
                Cmd::Text { x, y, s, size, face, c } => {
                    self.text_resolved(x, y, &s, size, face, c);
                }
            }
        }
        self.replaying = false;
        self.clip = kept;
        self.rebuild_mask();
    }
    /// The current layer's recorded calls as one number, relative to the layer's origin (a layer moved by whole pixels
    /// with the same content has the same key), with its size and the fonts in use.
    fn list_key(&self) -> u64 {
        let mut h = Hash64(0x243f6a8885a308d3);
        let (ox, oy) = (self.origin.0, self.origin.1);
        let (oxi, oyi) = (ox as i32, oy as i32);
        h.u(self.pm.width() as u64);
        h.u(self.pm.height() as u64);
        h.u(self.fonts_gen);
        h.u(ox.fract().to_bits() as u64);
        h.u(oy.fract().to_bits() as u64);
        let pt = |h: &mut Hash64, x: f32, y: f32| {
            h.f(x - ox);
            h.f(y - oy);
        };
        let rect = |h: &mut Hash64, r: &Rect| {
            h.f(r.x - ox);
            h.f(r.y - oy);
            h.f(r.w);
            h.f(r.h);
        };
        for c in &self.cmds {
            match c {
                Cmd::Clip(v) => {
                    h.u(1);
                    for &(a, b, c2, d, r) in v {
                        h.u(((a - oxi) as u32 as u64) << 32 | (b - oyi) as u32 as u64);
                        h.u(((c2 - oxi) as u32 as u64) << 32 | (d - oyi) as u32 as u64);
                        h.f(r);
                    }
                }
                Cmd::Image { x, y, img } => {
                    h.u(2);
                    h.u(((x - oxi) as u32 as u64) << 32 | (y - oyi) as u32 as u64);
                    h.img(img);
                }
                Cmd::ImageFit { r, img } => {
                    h.u(3);
                    rect(&mut h, r);
                    h.img(img);
                }
                Cmd::ImageRounded { x, y, img, rad } => {
                    h.u(4);
                    h.u(((x - oxi) as u32 as u64) << 32 | (y - oyi) as u32 as u64);
                    h.f(*rad);
                    h.img(img);
                }
                Cmd::ImageK { x, y, img, k, rad } => {
                    // in logical units: where it lands relative to the origin
                    h.u(5);
                    h.f(x * self.scale - ox);
                    h.f(y * self.scale - oy);
                    h.f(*k);
                    h.f(*rad);
                    h.f(self.scale);
                    h.img(img);
                }
                Cmd::FillRRect { r, rad, c } => {
                    h.u(6);
                    rect(&mut h, r);
                    h.f(*rad);
                    h.c(*c);
                }
                Cmd::StrokeRRect { r, rad, w, c } => {
                    h.u(7);
                    rect(&mut h, r);
                    h.f(*rad);
                    h.f(*w);
                    h.c(*c);
                }
                Cmd::FillPoly { pts, c } => {
                    h.u(8);
                    pts.iter().for_each(|p| pt(&mut h, p.0, p.1));
                    h.c(*c);
                }
                Cmd::Polyline { pts, w, c } => {
                    h.u(9);
                    pts.iter().for_each(|p| pt(&mut h, p.0, p.1));
                    h.f(*w);
                    h.c(*c);
                }
                Cmd::Circle { cx, cy, r, c } => {
                    h.u(10);
                    pt(&mut h, *cx, *cy);
                    h.f(*r);
                    h.c(*c);
                }
                Cmd::Line { x0, y0, x1, y1, w, c } => {
                    h.u(11);
                    pt(&mut h, *x0, *y0);
                    pt(&mut h, *x1, *y1);
                    h.f(*w);
                    h.c(*c);
                }
                Cmd::VGradient { r, rad, top, bottom } => {
                    h.u(12);
                    rect(&mut h, r);
                    h.f(*rad);
                    h.c(*top);
                    h.c(*bottom);
                }
                Cmd::BlurBackdrop { r, rad, blur } => {
                    h.u(13);
                    rect(&mut h, r);
                    h.f(*rad);
                    h.f(*blur);
                }
                Cmd::Text { x, y, s, size, face, c } => {
                    h.u(14);
                    pt(&mut h, *x, *y);
                    h.f(*size);
                    h.u(face_number(*face));
                    h.c(*c);
                    h.bytes(s.as_bytes());
                }
            }
        }
        h.0 | 1
    }
    pub fn new(w: u32, h: u32) -> Canvas {
        Canvas { pm: Pixmap::new(w, h).unwrap(), recording: false, layers: vec![], background_layers: 0, cur: None, touched: false, origin: (0.0, 0.0), mask: None, fonts: Fonts::load(), glyphs: HashMap::new(), lettering: None, cursor_areas: vec![], lines: HashMap::new(), clip: vec![], text_scale: 1.0, scale: 1.0, icon_tint: None, icon_style: 0, pool: vec![], audit: std::env::var_os("GLASS_TEXT_AUDIT").map(|_| vec![]), defer: !std::env::var("GLASS_DEFER").is_ok_and(|v| v == "off"), cmds: vec![], painted: 0, replaying: false, kept: HashMap::new(), reuse: !std::env::var("GLASS_REUSE").is_ok_and(|v| v == "off"), fonts_gen: 0, layers_painted: 0, layers_reused: 0, gpu_paint: false, layers_handed: 0 }
    }
    pub fn width(&self) -> f32 {
        self.pm.width() as f32
    }
    pub fn height(&self) -> f32 {
        self.pm.height() as f32
    }
    /// Make the whole picture see-through.
    pub fn clear(&mut self) {
        self.cursor_areas.clear();
        self.pm.fill(Color::TRANSPARENT);
        if let Some(a) = self.audit.as_mut() {
            a.clear();
        }
    }
    /// A control (a button, a field) that begins in the middle of writing already there runs over it.
    fn audit_control(&mut self, r: Rect) {
        let k = self.scale;
        // only the part inside the clip is painted (rows scrolled under a header are not over it)
        let r = match self.clip.last() {
            Some(&(a, b, c, d, _)) => Rect::new(r.x.max(a as f32), r.y.max(b as f32), (r.right().min(c as f32) - r.x.max(a as f32)).max(0.0), (r.bottom().min(d as f32) - r.y.max(b as f32)).max(0.0)),
            None => r,
        };
        if let Some(a) = self.audit.as_mut() {
            if !(14.0 * k..=64.0 * k).contains(&r.h) || r.w < 40.0 * k {
                return;
            }
            for (t, s) in a.iter_mut() {
                let across = (r.bottom().min(t.bottom()) - r.y.max(t.y)).max(0.0) > t.h * 0.5;
                if across && r.x > t.x + 4.0 && r.x < t.right() - 4.0 && r.right() > t.right() - 1.0 && !s.starts_with('\u{2}') {
                    s.insert(0, '\u{2}');
                }
            }
        }
    }
    /// Something solid was painted: text under it is no longer showing.
    fn audit_cover(&mut self, r: Rect) {
        if let Some(a) = self.audit.as_mut() {
            a.retain(|(t, _)| !r.contains(t.x + t.w / 2.0, t.y + t.h / 2.0));
        }
    }
    fn audit_text(&mut self, x: f32, y: f32, s: &str, size: f32, width: f32, alpha: u8) {
        let (ox, oy) = self.origin;
        let (w, h) = (self.pm.width() as f32, self.pm.height() as f32);
        let clip = self.clip.last().map(|&(a, b, c2, d, _)| (a as f32, b as f32, c2 as f32, d as f32));
        let Some(a) = self.audit.as_mut() else { return };
        if alpha < 90 || s.trim().is_empty() {
            return;
        }
        // indentation made of spaces shows nothing
        let indent = (s.len() - s.trim_start_matches(' ').len()) as f32 * size * 0.26;
        let r = Rect::new(x + ox + indent, y + oy - size * 0.72, (width - indent).max(0.0), size * 0.92);
        let (x0, y0, x1, y1) = clip.unwrap_or((0.0, 0.0, w, h));
        let seen = Rect::new(r.x.max(x0), r.y.max(y0), (r.right().min(x1) - r.x.max(x0)).max(0.0), (r.bottom().min(y1) - r.y.max(y0)).max(0.0));
        if seen.w < 1.0 || seen.h < size * 0.5 {
            return;
        }
        // running off the picture itself (not just scrolled out of a list) is a layout fault
        let cut = clip.is_none() && (r.right() > w + 2.0 || r.x < -2.0);
        a.push((seen, if cut { format!("\u{1}{s}") } else { s.to_string() }));
    }
    /// Keep track of text from now on, for [`Canvas::text_faults`].
    pub fn start_audit(&mut self) {
        self.audit = Some(vec![]);
    }
    /// Pairs of texts lying over each other, and texts cut off at the picture's edge.
    pub fn text_faults(&self) -> Vec<String> {
        let Some(a) = &self.audit else { return vec![] };
        let mut out = vec![];
        for (i, (r, s)) in a.iter().enumerate() {
            if let Some(s) = s.strip_prefix('\u{1}') {
                out.push(format!("cut off: {s:?} at {:.0},{:.0}", r.x, r.y));
            }
            if let Some(s) = s.strip_prefix('\u{2}') {
                out.push(format!("runs under a control: {s:?} at {:.0},{:.0}", r.x, r.y));
            }
            for (q, t) in &a[i + 1..] {
                let w = (r.right().min(q.right()) - r.x.max(q.x)).max(0.0);
                let h = (r.bottom().min(q.bottom()) - r.y.max(q.y)).max(0.0);
                // the same words drawn twice in one place (a shadow, a bolder pass) are one text
                let twice = s == t && (r.x - q.x).abs() < 3.0 && (r.y - q.y).abs() < 3.0;
                if w > 2.0 && h > 3.0 && w * h > 0.12 * (r.w * r.h).min(q.w * q.h) && !twice {
                    out.push(format!("overlap: {s:?} and {t:?} at {:.0},{:.0}", r.x.max(q.x), r.y.max(q.y)));
                }
            }
        }
        out
    }
    pub fn resize(&mut self, w: u32, h: u32) {
        if w > 0 && h > 0 && (w != self.pm.width() || h != self.pm.height()) {
            self.pm = Pixmap::new(w, h).unwrap();
        }
    }

    fn xf(&self) -> Transform {
        Transform::from_translate(-self.origin.0, -self.origin.1)
    }

    // ---- recording mode (GPU path) ----
    /// Start recording a frame: previous layers are dropped.
    pub fn begin_recording(&mut self) {
        self.recording = true;
        self.layers_painted = 0;
        self.layers_reused = 0;
        self.layers_handed = 0;
        self.layers.clear();
        self.background_layers = 0;
        self.cur = None;
        self.origin = (0.0, 0.0);
    }
    /// Begin a layer covering `bounds` (screen coordinates) with opacity `alpha`; drawing goes to it until `end_layer`.
    fn begin_layer_p(&mut self, bounds: Rect, alpha: f32) {
        if !self.recording {
            return;
        }
        self.end_layer();
        let (x0, y0) = (bounds.x.floor() as i32, bounds.y.floor() as i32);
        let (w, h) = ((bounds.right().ceil() as i32 - x0).max(1) as u32, (bounds.bottom().ceil() as i32 - y0).max(1) as u32);
        let pm = match self.pool.iter().position(|p| p.width() == w && p.height() == h) {
            Some(i) => {
                let mut p = self.pool.swap_remove(i);
                p.data_mut().fill(0);
                p
            }
            None => Pixmap::new(w, h).unwrap(),
        };
        let mut layer = Layer { surface: None, origin: (x0, y0), pm, ops: vec![], alpha, scale: 1.0, anchor: (0.0, 0.0), drawn: false, bounds, key: None, cmds: None };
        std::mem::swap(&mut self.pm, &mut layer.pm);
        self.origin = (x0 as f32, y0 as f32);
        self.cur = Some(layer);
        self.touched = false;
        self.cmds.clear();
        self.painted = 0;
        if self.deferring() {
            // the mask is built when the layer is painted
            self.mask = None;
            self.cmds.push(Cmd::Clip(self.clip.clone()));
        } else {
            self.rebuild_mask();
        }
    }
    /// Hand back the layers of a finished frame: their buffers are used again, which spares the system fresh memory (and
    /// its page faults) every frame.
    pub fn recycle(&mut self, layers: Vec<Layer>) {
        // painted layers stay for the next frame (only the last frame's: older ones go to the pool)
        let older: Vec<Pixmap> = self.kept.drain().map(|(_, pm)| pm).collect();
        self.pool.extend(older);
        let mut rest = vec![];
        for l in layers.into_iter().filter(|l| l.surface.is_none()) {
            match l.key {
                // (a layer handed over as calls holds no pixels: nothing to keep)
                Some(k) if self.reuse && l.drawn && l.cmds.is_none() => {
                    if let Some(old) = self.kept.insert(k, l.pm) {
                        rest.push(old);
                    }
                }
                _ => rest.push(l.pm),
            }
        }
        self.pool.extend(rest);
        let excess = self.pool.len().saturating_sub(24);
        self.pool.drain(..excess);
    }
    pub fn end_layer(&mut self) {
        let mut key = None;
        let mut handed = None;
        if self.cur.is_some() && !self.cmds.is_empty() {
            if self.painted > 0 && self.gpu_paint && self.cmds.iter().all(Cmd::gpu_ok) {
                // the renderer paints it (and keeps it while the key stays the same)
                key = Some(self.list_key());
                handed = Some(std::sync::Arc::new(std::mem::take(&mut self.cmds)));
                self.painted = 0;
                self.layers_handed += 1;
            } else if self.painted > 0 {
                let k = self.list_key();
                key = Some(k);
                // recorded the same way as a layer of the frame before: its pixels are those
                if let Some(pm) = self.reuse.then(|| self.kept.remove(&k)).flatten() {
                    let blank = std::mem::replace(&mut self.pm, pm);
                    self.pool.push(blank);
                    self.cmds.clear();
                    self.painted = 0;
                    self.layers_reused += 1;
                } else {
                    self.replay();
                    self.layers_painted += 1;
                }
            } else {
                self.cmds.clear();
            }
        }
        if let Some(mut l) = self.cur.take() {
            l.key = key;
            l.cmds = handed;
            std::mem::swap(&mut self.pm, &mut l.pm);
            // (anything but a drawing call that touched it is looked for; both ways are safe: a layer taken for drawn
            // only costs a little more to put on the screen)
            l.drawn = std::mem::take(&mut self.touched) || has_pixels(&l.pm);
            self.layers.push(l);
            self.origin = (0.0, 0.0);
            self.rebuild_mask();
        }
    }
    /// Put a client surface here in the stack (recording mode): what was drawn so far goes beneath it, what follows on top.
    fn external_p(&mut self, key: u64, rect: Rect, radius: f32) {
        if !self.recording {
            return;
        }
        let Some((bounds, alpha, scale, anchor)) = self.cur.as_ref().map(|l| (l.bounds, l.alpha, l.scale, l.anchor)) else { return };
        let clip = self.clip_rect();
        self.end_layer();
        self.layers.push(Layer { surface: Some(SurfaceQuad { key, rect, radius, clip }), origin: (0, 0), pm: Pixmap::new(1, 1).unwrap(), ops: vec![], alpha, scale, anchor, drawn: false, bounds, key: None, cmds: None });
        self.begin_layer_p(bounds, alpha);
        self.set_layer_transform_p(scale, anchor);
    }
    /// Scale the current layer about `anchor` (GPU renderer only; later glass surfaces in the layer inherit it).
    fn set_layer_transform_p(&mut self, scale: f32, anchor: (f32, f32)) {
        if let Some(l) = self.cur.as_mut() {
            l.scale = scale;
            l.anchor = anchor;
        }
    }
    fn push_op(&mut self, op: Op) {
        if let Some(l) = self.cur.as_mut() {
            l.ops.push(op);
        }
    }
    /// Darken the whole screen (launcher scrim).
    fn dim_p(&mut self, alpha: u8) {
        self.touched = true;
        if self.recording {
            self.push_op(Op::Dim(alpha));
        } else {
            let (w, h) = (self.pm.width() as f32, self.pm.height() as f32);
            self.fill_rrect_p(Rect::new(0.0, 0.0, w, h), 0.0, [0, 0, 0, alpha]);
        }
    }
    /// Put an RGBA image at screen position (x, y) (works in both modes).
    fn draw_image_p(&mut self, x: i32, y: i32, img: &Pixmap) {
        if self.deferring() {
            return self.record(Cmd::Image { x, y, img: std::sync::Arc::new(img.clone()) });
        }
        self.touched = true;
        let (ox, oy) = (self.origin.0 as i32, self.origin.1 as i32);
        self.pm.draw_pixmap(x - ox, y - oy, img.as_ref(), &PixmapPaint::default(), Transform::identity(), self.mask.as_ref());
    }

    /// Draw `img` scaled to fit inside `r` (aspect preserved, centred, smooth filtering).
    fn draw_image_fit_p(&mut self, r: Rect, img: &Pixmap) {
        if self.deferring() {
            return self.record(Cmd::ImageFit { r, img: std::sync::Arc::new(img.clone()) });
        }
        self.touched = true;
        let s = (r.w / img.width() as f32).min(r.h / img.height() as f32);
        if !(s.is_finite() && s > 0.0) {
            return;
        }
        let (w, h) = (img.width() as f32 * s, img.height() as f32 * s);
        let (x, y) = (r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0);
        let mut paint = Paint::default();
        paint.shader = tiny_skia::Pattern::new(img.as_ref(), SpreadMode::Pad, tiny_skia::FilterQuality::Bicubic, 1.0, Transform::from_translate(x, y).pre_scale(s, s));
        paint.anti_alias = true;
        if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) {
            self.pm.fill_rect(rect, &paint, self.xf(), self.mask.as_ref());
        }
    }
    /// Like `draw_image`, but clipped to a rounded rectangle the size of the image (anti-aliased corners).
    fn draw_image_rounded_p(&mut self, x: i32, y: i32, img: &Pixmap, rad: f32) {
        if self.deferring() {
            return self.record(Cmd::ImageRounded { x, y, img: std::sync::Arc::new(img.clone()), rad });
        }
        self.touched = true;
        let (ox, oy) = (self.origin.0 as i32, self.origin.1 as i32);
        let (w, h) = (self.pm.width(), self.pm.height());
        let Some(mut m) = Mask::new(w, h) else { return };
        let r = Rect::new((x - ox) as f32, (y - oy) as f32, img.width() as f32, img.height() as f32);
        m.fill_path(&rrect_path(r, rad), FillRule::Winding, true, Transform::identity());
        if let Some(&(a, b, cc, d, _)) = self.clip.last() {
            if let Some(cr) = tiny_skia::Rect::from_ltrb((a - ox) as f32, (b - oy) as f32, (cc - ox) as f32, (d - oy) as f32) {
                m.intersect_path(&PathBuilder::from_rect(cr), FillRule::Winding, false, Transform::identity());
            }
        }
        self.pm.draw_pixmap(x - ox, y - oy, img.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&m));
    }

    fn fill_rrect_p(&mut self, r: Rect, rad: f32, c: Rgba) {
        self.touched = true;
        if !self.replaying {
            if c[3] >= 8 {
                self.audit_control(r);
            }
            if c[3] >= 100 {
                self.audit_cover(r);
            }
        }
        if self.deferring() {
            return self.record(Cmd::FillRRect { r, rad, c });
        }
        if self.fill_rrect_fast(r, rad, c) {
            return;
        }
        self.pm.fill_path(&rrect_path(r, rad), &paint_color(c), FillRule::Winding, self.xf(), self.mask.as_ref());
    }
    /// A big see-through box: its middle (all of it but the rounded ends and the sides' last pixels) is blended in a
    /// straight loop, several times faster than the general path fill, and only the ends and edges take the path fill.
    /// False (nothing drawn) when the box is small or solid. Under rounded clips the rows near their ends take the path fill.
    fn fill_rrect_fast(&mut self, r: Rect, rad: f32, c: Rgba) -> bool {
        let a = c[3] as u16;
        if a == 0 || a == 255 || r.w * r.h < 2_500.0 {
            return false;
        }
        let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        let (ox, oy) = (self.origin.0, self.origin.1);
        let (x0, y0, x1, y1) = (r.x - ox, r.y - oy, r.right() - ox, r.bottom() - oy);
        let (mut top, mut bot) = ((y0 + rad).ceil(), (y1 - rad).floor());
        // a rounded clip only cuts into its corners: the rows at its ends are left to the path fill
        for &(_, b0, _, d0, kr) in &self.clip {
            if kr > 0.0 {
                top = top.max((b0 - oy as i32) as f32 + kr.ceil());
                bot = bot.min((d0 - oy as i32) as f32 - kr.ceil());
            }
        }
        if bot - top < 8.0 || x1 - x0 < 8.0 {
            return false;
        }
        let k = 0.5523 * rad;
        let paint = paint_color(c);
        let (mask, id) = (self.mask.as_ref(), Transform::identity());
        let mut pb = PathBuilder::new();
        pb.move_to(x0, top);
        pb.line_to(x0, y0 + rad);
        pb.cubic_to(x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
        pb.line_to(x1 - rad, y0);
        pb.cubic_to(x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
        pb.line_to(x1, top);
        pb.close();
        if let Some(p) = pb.finish() {
            self.pm.fill_path(&p, &paint, FillRule::Winding, id, mask);
        }
        let mut pb = PathBuilder::new();
        pb.move_to(x1, bot);
        pb.line_to(x1, y1 - rad);
        pb.cubic_to(x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
        pb.line_to(x0 + rad, y1);
        pb.cubic_to(x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
        pb.line_to(x0, bot);
        pb.close();
        if let Some(p) = pb.finish() {
            self.pm.fill_path(&p, &paint, FillRule::Winding, id, mask);
        }
        // the sides' last pixels, when the edges fall between pixels
        for (l, rr) in [(x0, x0.ceil()), (x1.floor(), x1)] {
            if rr > l {
                if let Some(rect) = tiny_skia::Rect::from_ltrb(l, top, rr, bot) {
                    self.pm.fill_path(&PathBuilder::from_rect(rect), &paint, FillRule::Winding, id, mask);
                }
            }
        }
        // the middle, inside every clip
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let mut area = (0, 0, w, h);
        for &(a0, b0, c0, d0, _) in &self.clip {
            area = (area.0.max(a0 - ox as i32), area.1.max(b0 - oy as i32), area.2.min(c0 - ox as i32), area.3.min(d0 - oy as i32));
        }
        let (xa, xb) = ((x0.ceil() as i32).max(area.0), (x1.floor() as i32).min(area.2));
        let (ya, yb) = ((top as i32).max(area.1), (bot as i32).min(area.3));
        if xa < xb && ya < yb {
            // premultiplied source, and how much of what is underneath stays
            let s = [c[0], c[1], c[2]].map(|v| ((v as u16 * a + 127) / 255) as u8);
            let src = [s[0], s[1], s[2], c[3]];
            let inv = 255 - a;
            let data = self.pm.data_mut();
            for y in ya..yb {
                blend_over(&mut data[(y * w + xa) as usize * 4..(y * w + xb) as usize * 4], src, inv);
            }
        }
        true
    }
    fn stroke_rrect_p(&mut self, r: Rect, rad: f32, w: f32, c: Rgba) {
        if self.deferring() {
            return self.record(Cmd::StrokeRRect { r, rad, w, c });
        }
        self.touched = true;
        let s = Stroke { width: w, ..Default::default() };
        self.pm.stroke_path(&rrect_path(r, rad), &paint_color(c), &s, self.xf(), self.mask.as_ref());
    }
    /// Filled polygon (screen coordinates).
    fn fill_poly_p(&mut self, pts: &[(f32, f32)], c: Rgba) {
        if self.deferring() {
            return self.record(Cmd::FillPoly { pts: pts.to_vec(), c });
        }
        self.touched = true;
        let mut pb = PathBuilder::new();
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        pb.close();
        if let Some(p) = pb.finish() {
            self.pm.fill_path(&p, &paint_color(c), FillRule::Winding, self.xf(), self.mask.as_ref());
        }
    }
    /// Open polyline with round joins/caps.
    fn polyline_p(&mut self, pts: &[(f32, f32)], w: f32, c: Rgba) {
        if self.deferring() {
            return self.record(Cmd::Polyline { pts: pts.to_vec(), w, c });
        }
        self.touched = true;
        let mut pb = PathBuilder::new();
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if let Some(p) = pb.finish() {
            let s = Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            self.pm.stroke_path(&p, &paint_color(c), &s, self.xf(), self.mask.as_ref());
        }
    }
    fn fill_circle_p(&mut self, cx: f32, cy: f32, r: f32, c: Rgba) {
        if self.deferring() {
            return self.record(Cmd::Circle { cx, cy, r, c });
        }
        self.touched = true;
        if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
            self.pm.fill_path(&p, &paint_color(c), FillRule::Winding, self.xf(), self.mask.as_ref());
        }
    }
    fn line_p(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, c: Rgba) {
        if self.deferring() {
            return self.record(Cmd::Line { x0, y0, x1, y1, w, c });
        }
        self.touched = true;
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(p) = pb.finish() {
            let s = Stroke { width: w, line_cap: LineCap::Round, ..Default::default() };
            self.pm.stroke_path(&p, &paint_color(c), &s, self.xf(), self.mask.as_ref());
        }
    }
    fn vgradient_rrect_p(&mut self, r: Rect, rad: f32, top: Rgba, bottom: Rgba) {
        if self.deferring() {
            return self.record(Cmd::VGradient { r, rad, top, bottom });
        }
        self.touched = true;
        let sh = LinearGradient::new(
            Point::from_xy(r.x, r.y),
            Point::from_xy(r.x, r.bottom()),
            vec![GradientStop::new(0.0, col(top)), GradientStop::new(1.0, col(bottom))],
            SpreadMode::Pad,
            // (in the path's own coordinates: the path's transform moves both into the layer)
            Transform::identity(),
        );
        if let Some(sh) = sh {
            let mut p = Paint::default();
            p.shader = sh;
            p.anti_alias = true;
            self.pm.fill_path(&rrect_path(r, rad), &p, FillRule::Winding, self.xf(), self.mask.as_ref());
        }
    }
    fn soft_shadow_p(&mut self, r: Rect, rad: f32, spread: f32, strength: f32) {
        if self.recording {
            let clip = self.clip_rect();
            self.push_op(Op::Shadow { rect: r, radius: rad, spread, strength, clip });
            return;
        }
        let layers = 8;
        for i in 0..layers {
            let t = i as f32 / layers as f32;
            let g = r.inset(-spread * (1.0 - t) * 1.0);
            let a = (strength * (0.35 / layers as f32) * 255.0 * (0.4 + t)) as u8;
            self.fill_rrect_p(Rect::new(g.x, g.y + spread * 0.35, g.w, g.h), rad + spread * (1.0 - t), [0, 0, 0, a.max(1)]);
        }
    }

    /// Blur the pixels currently under `r` and write them back clipped to a rounded rect.
    fn blur_backdrop_p(&mut self, r: Rect, rad: f32, blur: f32) {
        if self.deferring() {
            return self.record(Cmd::BlurBackdrop { r, rad, blur });
        }
        self.touched = true;
        let f = 4.0f32;
        let x0 = r.x.floor().max(0.0);
        let y0 = r.y.floor().max(0.0);
        let x1 = r.right().ceil().min(self.width());
        let y1 = r.bottom().ceil().min(self.height());
        if x1 - x0 < 2.0 || y1 - y0 < 2.0 || blur < 1.0 {
            return;
        }
        let sw = (((x1 - x0) / f).ceil() as u32).max(1);
        let sh = (((y1 - y0) / f).ceil() as u32).max(1);
        let Some(mut small) = Pixmap::new(sw, sh) else { return };
        let down = PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() };
        // Averaging downscale: draw the region scaled down (bilinear) in two halving-ish steps.
        small.draw_pixmap(0, 0, self.pm.as_ref(), &down, Transform::from_row(1.0 / f, 0.0, 0.0, 1.0 / f, -x0 / f, -y0 / f), None);
        box_blur(small.data_mut(), sw as usize, sh as usize, ((blur / f).round() as usize).max(1), 3);
        let pat = Pattern::new(small.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, Transform::from_row(f, 0.0, 0.0, f, x0, y0));
        let mut p = Paint::default();
        p.shader = pat;
        p.anti_alias = true;
        self.pm.fill_path(&rrect_path(r, rad), &p, FillRule::Winding, Transform::identity(), None);
    }

    /// The liquid-glass material: blurred backdrop + tint + top-lit edge + specular sheen.
    fn glass_p(&mut self, r: Rect, rad: f32, t: &Tokens) {
        self.glass_with_p(r, rad, t, None);
    }
    /// Nacre with an optional tint override (the top bar uses a lighter tint).
    fn glass_with_p(&mut self, r: Rect, rad: f32, t: &Tokens, tint: Option<Rgba>) {
        self.audit_cover(r);
        if self.recording {
            // a glass surface starts a fresh layer: everything drawn after it sits on top of it
            let (bounds, alpha, scale, anchor) = match &self.cur {
                Some(l) => (l.bounds, l.alpha, l.scale, l.anchor),
                None => return,
            };
            // GPU operations already in this layer precede the new pane.
            // Only raster content needs a boundary to keep it beneath the glass.
            if self.layer_has_paint() {
                self.end_layer();
                self.begin_layer_p(bounds, alpha);
                self.set_layer_transform_p(scale, anchor);
            }
            let clip = self.clip_rect();
            self.push_op(Op::Glass(GlassParams {
                clip,
                rect: r,
                radius: rad,
                tint: tint.unwrap_or(t.glass_tint),
                blur: t.blur_radius,
                refraction: t.refraction,
                chromatic: t.chromatic,
                bezel: t.bezel,
                // a tint override means a flat bar (top bar): no edge line, no lens bezel
                border_hi: if tint.is_some() { 0 } else { t.glass_border_hi[3] },
                border_lo: if tint.is_some() { 0 } else { t.glass_border_lo[3] },
                legibility: t.legibility && !t.high_contrast && tint.is_none(),
                text_dim: [t.text_dim[0], t.text_dim[1], t.text_dim[2]],
                opaque: if t.opaque { Some(t.opaque_surface) } else { None },
                specular: t.specular,
                light_angle: t.light_angle,
                clarity: t.clarity,
                vibrancy: t.vibrancy,
                depth: t.depth,
            }));
            if !t.dark && tint.is_none() {
                self.stroke_rrect_p(r.inset(0.5), rad, 1.0, t.wash(70));
            }
            return;
        }
        let mut t = t.clone();
        if let Some(tint) = tint {
            t.glass_tint = tint;
            t.legibility = false;
        }
        let t = &t;
        if t.opaque {
            // a solid surface with depth: a soft light from the top, a crisp edge in the palette's own colour and a
            // one-pixel highlight just inside the top edge
            self.fill_rrect_p(r, rad, t.opaque_surface);
            self.vgradient_rrect_p(r, rad, t.wash(if t.dark { 12 } else { 10 }), t.wash(0));
            self.stroke_rrect_p(r.inset(0.5), rad, 1.0, t.opaque_edge);
            let hi = if t.dark { [255, 255, 255, 20] } else { [255, 255, 255, 230] };
            let inset = (rad * 0.6).max(2.0);
            if r.w > 2.0 * inset + 2.0 {
                self.fill_rrect_p(Rect::new(r.x + inset, r.y + 1.0, r.w - 2.0 * inset, 1.0), 0.0, hi);
            }
            return;
        }
        let optics = t.refraction > 0.001 && t.bezel >= 2.0;
        let grab = if optics { Some(self.grab(r)) } else { None };
        self.blur_backdrop_p(r, rad, t.blur_radius);
        if let Some(g) = grab {
            self.refract_band(g, r, rad, t);
        }
        let mut tint = t.glass_tint;
        if t.legibility {
            tint[3] = self.legible_alpha(r, t);
        }
        self.fill_rrect_p(r, rad, tint);
        // sheen: faint white gradient fading downward
        self.vgradient_rrect_p(r, rad, [255, 255, 255, 14], [255, 255, 255, 0]);
        // edge: lit from the top
        let sh = LinearGradient::new(
            Point::from_xy(r.x, r.y),
            Point::from_xy(r.x, r.bottom()),
            vec![GradientStop::new(0.0, col(t.glass_border_hi)), GradientStop::new(1.0, col(t.glass_border_lo))],
            SpreadMode::Pad,
            Transform::identity(),
        );
        if let Some(sh) = sh {
            let mut p = Paint::default();
            p.shader = sh;
            p.anti_alias = true;
            let s = Stroke { width: 1.0, ..Default::default() };
            self.pm.stroke_path(&rrect_path(r.inset(0.5), rad), &p, &s, Transform::identity(), None);
        }
        if optics {
            self.rim_light(r, rad, t);
        }
        if !t.dark {
            self.stroke_rrect_p(r.inset(0.5), rad, 1.0, t.wash(70));
        }
    }

    /// Smallest tint alpha (>= the configured one) that keeps `text_dim` at WCAG AA (5.4:1 target: margin for the rim light and sheen) over the
    /// brightest part (90th percentile) of the backdrop under `r`. Dark/busy-but-dim backdrops keep the user's alpha.
    fn legible_alpha(&self, r: Rect, t: &Tokens) -> u8 {
        use crate::a11y::{contrast, luminance, mix};
        let (pw, ph) = (self.pm.width() as i32, self.pm.height() as i32);
        let (x0, y0) = ((r.x as i32 + 3).max(0), (r.y as i32 + 3).max(0));
        let (x1, y1) = (((r.right() as i32) - 3).min(pw), ((r.bottom() as i32) - 3).min(ph));
        let mut samples: Vec<(f32, [u8; 3])> = vec![];
        let d = self.pm.data();
        let mut y = y0;
        while y < y1 {
            let mut x = x0;
            while x < x1 {
                let i = ((y * pw + x) * 4) as usize;
                let rgb = [d[i], d[i + 1], d[i + 2]];
                samples.push((luminance(rgb), rgb));
                x += 3;
            }
            y += 3;
        }
        let base = t.glass_tint[3];
        if samples.is_empty() {
            return base;
        }
        samples.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let text_is_light = luminance([t.text_dim[0], t.text_dim[1], t.text_dim[2]]) > 0.4;
        // light text fails on the brightest sampled pixel, dark text on the darkest: no text may land on a failing spot
        let worst = if text_is_light { samples[samples.len() - 1].1 } else { samples[0].1 };
        let tint = [t.glass_tint[0], t.glass_tint[1], t.glass_tint[2]];
        let text = [t.text_dim[0], t.text_dim[1], t.text_dim[2]];
        // the sheen adds up to 34/255 white at the top edge; include it so the top rows are covered too
        let ok = |a: u8| contrast(text, mix(mix(worst, tint, a as f32 / 255.0), [255, 255, 255], 14.0 / 255.0)) >= 4.6;
        if ok(base) {
            return base;
        }
        if !ok(255) {
            return 255;
        }
        let (mut lo, mut hi) = (base, 255u8);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if ok(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi
    }

    /// Copy of the pixels under `r` (clamped to the canvas), used as the refraction source.
    fn grab(&self, r: Rect) -> Grab {
        let x0 = r.x.floor().max(0.0) as i32;
        let y0 = r.y.floor().max(0.0) as i32;
        let x1 = (r.right().ceil() as i32).min(self.pm.width() as i32);
        let y1 = (r.bottom().ceil() as i32).min(self.pm.height() as i32);
        let (w, h) = ((x1 - x0).max(0) as usize, (y1 - y0).max(0) as usize);
        let mut data = Vec::with_capacity(w * h * 4);
        let pw = self.pm.width() as usize;
        for y in 0..h {
            let i = ((y0 as usize + y) * pw + x0 as usize) * 4;
            data.extend_from_slice(&self.pm.data()[i..i + w * 4]);
        }
        Grab { x0, y0, w, h, data }
    }

    /// Liquid-glass refraction: inside a bezel band along the edge, show the backdrop bent along the
    /// inward normal (lens distortion). R/G/B are displaced by different amounts (chromatic aberration).
    fn refract_band(&mut self, g: Grab, r: Rect, rad: f32, t: &Tokens) {
        self.touched = true;
        if g.w < 4 || g.h < 4 {
            return;
        }
        // Soften the source (thick-glass look) at half resolution: ~4x cheaper than blurring at full size.
        let (fw, fh) = (g.w, g.h);
        let mut g = downsample2(&g);
        box_blur(&mut g.data, g.w, g.h, 1, 2);
        let (ox, oy) = (g.x0, g.y0);
        let b = t.bezel;
        let skip = r.inset(b + 2.0);
        let pw = self.pm.width() as usize;
        let k = [1.0 + 0.8 * t.chromatic, 1.0, 1.0 - 0.8 * t.chromatic]; // R, G, B displacement scale
        for y in 0..fh {
            let py = (oy as usize + y) as f32 + 0.5;
            // Inside the skip rect only the left and right strips can be in the bezel.
            let row_inside = py >= skip.y && py < skip.bottom();
            let (lo_end, hi_start) = if row_inside {
                (((skip.x - ox as f32).max(0.0) as usize).min(fw), ((skip.right() - ox as f32).max(0.0) as usize).min(fw))
            } else {
                (fw, fw)
            };
            for x in (0..lo_end).chain(hi_start..fw) {
                let px = (ox as usize + x) as f32 + 0.5;
                let (d, nx, ny) = rrect_sdf(px, py, r, rad);
                if d < 0.0 || d >= b {
                    continue;
                }
                let w = 1.0 - d / b; // 1 at the rim, 0 at the inner edge of the bezel
                let disp = t.refraction * b * 0.9 * w * w;
                let sm = w * w * (3.0 - 2.0 * w); // smoothstep: no visible contour where the bezel meets the interior
                let mix = (sm * (0.8 + 0.2 * t.refraction)).min(0.95);
                let i = ((oy as usize + y) * pw + ox as usize + x) * 4;
                let dst = self.pm.data_mut();
                for ch in 0..3 {
                    let sx = (px - ox as f32 - nx * disp * k[ch]) * 0.5;
                    let sy = (py - oy as f32 - ny * disp * k[ch]) * 0.5;
                    let sv = sample_bilinear(&g, sx, sy, ch);
                    dst[i + ch] = (dst[i + ch] as f32 * (1.0 - mix) + sv * mix) as u8;
                }
            }
        }
    }

    /// Specular rim: bright where the edge normal faces the light (top-left), faint elsewhere.
    fn rim_light(&mut self, r: Rect, rad: f32, t: &Tokens) {
        self.touched = true;
        let b = (t.bezel * 0.5).max(2.0);
        let skip = r.inset(b + 2.0);
        let (x0, y0) = (r.x.floor().max(0.0) as i32, r.y.floor().max(0.0) as i32);
        let (x1, y1) = ((r.right().ceil() as i32).min(self.pm.width() as i32), (r.bottom().ceil() as i32).min(self.pm.height() as i32));
        let pw = self.pm.width() as usize;
        let ang = t.light_angle.to_radians();
        let l = (ang.cos(), ang.sin());
        let ln = 1.0f32;
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                if skip.contains(px, py) {
                    continue;
                }
                let (d, nx, ny) = rrect_sdf(px, py, r, rad);
                if d < 0.0 || d >= b {
                    continue;
                }
                let f = 1.0 - d / b;
                let facing = ((nx * l.0 + ny * l.1) / ln).max(0.0);
                // (and a fainter highlight on the far side's rim, the light caught from inside the glass)
                let away = (-(nx * l.0 + ny * l.1) / ln).max(0.0);
                let back = (-(d * d) / (2.0 * 1.6 * 1.6)).exp() * away * away * t.specular * 0.38;
                let a = (f * f * f * (0.025 + 1.1 * t.specular * facing * facing * t.refraction) + back).min(0.8);
                let i = (y as usize * pw + x as usize) * 4;
                let dst = self.pm.data_mut();
                for ch in 0..3 {
                    dst[i + ch] = (dst[i + ch] as f32 + (255.0 - dst[i + ch] as f32) * a) as u8;
                }
            }
        }
    }

    // ---- text ----
    fn clip_rect(&self) -> Option<Rect> {
        self.clip.last().map(|&(a, b, c, d, _)| Rect::new(a as f32, b as f32, (c - a).max(0) as f32, (d - b).max(0) as f32))
    }
    fn push_clip_p(&mut self, r: Rect) {
        self.push_clip_rounded_p(r, 0.0);
    }
    /// Clip to a rounded rectangle (anti-aliased corners); nested clips intersect.
    fn push_clip_rounded_p(&mut self, r: Rect, rad: f32) {
        let mut c = (r.x.floor() as i32, r.y.floor() as i32, r.right().ceil() as i32, r.bottom().ceil() as i32, rad);
        if rad <= 0.0 {
            if let Some(&(a, b, cc, d, _)) = self.clip.last() {
                // a plain rect only needs to be bounded by the previous rect; the previous rounding is kept by the stack
                c = (c.0.max(a), c.1.max(b), c.2.min(cc), c.3.min(d), 0.0);
            }
        }
        self.clip.push(c);
        self.clip_changed();
    }
    pub fn pop_clip(&mut self) {
        self.clip.pop();
        self.clip_changed();
    }
    fn clip_changed(&mut self) {
        if self.deferring() {
            // (two clip changes in a row: only the last counts)
            if matches!(self.cmds.last(), Some(Cmd::Clip(_))) {
                self.cmds.pop();
            }
            self.cmds.push(Cmd::Clip(self.clip.clone()));
        } else {
            self.rebuild_mask();
        }
    }
    /// The coverage mask of the current clips. Built directly (rows of full coverage, then the rounded corners): clips are
    /// pushed many times a frame, and rasterizing a path over a whole window for each was a large part of its cost.
    fn rebuild_mask(&mut self) {
        self.mask = None;
        if self.clip.is_empty() {
            return;
        }
        let (ox, oy) = (self.origin.0 as i32, self.origin.1 as i32);
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let Some(mut m) = Mask::new(w as u32, h as u32) else { return };
        let (mut xa, mut ya, mut xb, mut yb) = (0, 0, w, h);
        for &(x0, y0, x1, y1, _) in &self.clip {
            (xa, ya, xb, yb) = (xa.max(x0 - ox), ya.max(y0 - oy), xb.min(x1 - ox), yb.min(y1 - oy));
        }
        if xa < xb && ya < yb {
            let data = m.data_mut();
            for y in ya..yb {
                data[(y * w + xa) as usize..(y * w + xb) as usize].fill(255);
            }
            for &(x0, y0, x1, y1, rad) in &self.clip {
                let (x0, y0, x1, y1) = (x0 - ox, y0 - oy, x1 - ox, y1 - oy);
                let rad = rad.min((x1 - x0) as f32 / 2.0).min((y1 - y0) as f32 / 2.0);
                if rad <= 0.0 {
                    continue;
                }
                let n = rad.ceil() as i32;
                for (cx, cy, bx, by) in [(x0 as f32 + rad, y0 as f32 + rad, x0, y0), (x1 as f32 - rad, y0 as f32 + rad, x1 - n, y0), (x0 as f32 + rad, y1 as f32 - rad, x0, y1 - n), (x1 as f32 - rad, y1 as f32 - rad, x1 - n, y1 - n)] {
                    for y in by.max(ya)..(by + n).min(yb) {
                        for x in bx.max(xa)..(bx + n).min(xb) {
                            let (dx, dy) = ((x as f32 + 0.5 - cx).abs(), (y as f32 + 0.5 - cy).abs());
                            // only the quarter beyond the corner's centre is rounded
                            let outside = (x as f32 + 0.5 < cx) == (bx == x0) && (y as f32 + 0.5 < cy) == (by == y0);
                            if outside {
                                let cov = ((rad - dx.hypot(dy) + 0.5).clamp(0.0, 1.0) * 255.0) as u32;
                                let p = &mut data[(y * w + x) as usize];
                                *p = (*p as u32 * cov / 255) as u8;
                            }
                        }
                    }
                }
            }
        }
        self.mask = Some(m);
    }
    /// A face drawing with an installed family; the interface's own medium face when the family cannot be loaded.
    pub fn custom_face(&mut self, family: &str) -> Face {
        self.family_face(family, false).unwrap_or(Face::Medium)
    }
    /// The family's regular (or medium) file as a face, if it can be loaded.
    fn family_face(&mut self, family: &str, medium: bool) -> Option<Face> {
        if family.is_empty() {
            return None;
        }
        let key = if medium { format!("{family}\u{1}medium") } else { family.to_string() };
        if let Some(i) = self.fonts.custom.iter().position(|(n, _)| *n == key) {
            return self.fonts.custom[i].1.is_some().then_some(Face::Custom(i as u8));
        }
        if self.fonts.custom.len() >= 64 {
            self.fonts_gen += 1;
            self.fonts.custom.clear();
            self.glyphs.clear();
            self.lines.clear();
        }
        let font = crate::fonts::find(family).and_then(|f| std::fs::read(if medium { f.medium.unwrap_or(f.regular) } else { f.regular }).ok()).and_then(|b| fontdue::Font::from_bytes(b, fontdue::FontSettings::default()).ok());
        let found = font.is_some();
        self.fonts.custom.push((key, font));
        found.then_some(Face::Custom(self.fonts.custom.len() as u8 - 1))
    }
    /// Show `shape` (a CSS cursor name such as "pointer" or "text") over this area; "" hides the areas under it.
    pub fn cursor_area(&mut self, r: Rect, shape: &'static str) {
        let r = match self.clip.last() {
            Some(&(x0, y0, x1, y1, _)) => {
                let k = self.scale;
                let (x, y) = (r.x.max(x0 as f32 / k), r.y.max(y0 as f32 / k));
                Rect::new(x, y, (r.right().min(x1 as f32 / k) - x).max(0.0), (r.bottom().min(y1 as f32 / k) - y).max(0.0))
            }
            None => r,
        };
        if r.w > 0.0 && r.h > 0.0 && self.cursor_areas.len() < 4000 {
            self.cursor_areas.push((r, shape));
        }
    }
    /// The shape asked for at this point by what was drawn last.
    pub fn cursor_at(&self, x: f32, y: f32) -> &'static str {
        self.cursor_areas.iter().rev().find(|a| a.0.contains(x, y)).map(|a| a.1).filter(|s| !s.is_empty()).unwrap_or("default")
    }
    /// A fingerprint of which areas hold this point: when it is the same for two points, going between them is unlikely
    /// to change the picture.
    pub fn areas_at(&self, x: f32, y: f32) -> u64 {
        self.cursor_areas.iter().enumerate().filter(|(_, a)| a.0.contains(x, y)).fold(0, |h, (i, _)| h.wrapping_mul(1_000_003) ^ (i as u64 + 1))
    }
    /// Forget the areas: called when a new picture is started.
    pub fn clear_cursor_areas(&mut self) {
        self.cursor_areas.clear();
    }
    /// Until `end_lettering`, draw regular and medium text in `family` ("" = the interface's), `scale` times the size,
    /// and everything in the heavier weight when `bold`.
    pub fn begin_lettering(&mut self, family: &str, scale: f32, bold: bool) {
        // both faces are loaded first, so that loading the second cannot move the first
        let _ = (self.family_face(family, false), self.family_face(family, true));
        let medium = self.family_face(family, true).unwrap_or(Face::Medium);
        let regular = if bold { medium } else { self.family_face(family, false).unwrap_or(Face::Regular) };
        self.lettering = Some(Lettering { regular, medium, scale: if scale.is_finite() { scale.clamp(0.5, 2.0) } else { 1.0 } });
    }
    pub fn end_lettering(&mut self) {
        self.lettering = None;
    }
    /// The size factor in force: layouts that fit text to a box divide by it.
    pub fn lettering_scale(&self) -> f32 {
        self.lettering.map_or(1.0, |l| l.scale)
    }
    fn lettered(&self, size: f32, face: Face) -> (f32, Face) {
        match self.lettering {
            Some(l) => (size * l.scale, match face {
                Face::Regular => l.regular,
                Face::Medium => l.medium,
                other => other,
            }),
            None => (size, face),
        }
    }
    fn font(&mut self, face: Face, ch: char) -> &fontdue::Font {
        if let Face::Custom(i) = face {
            if self.fonts.custom.get(i as usize).and_then(|f| f.1.as_ref()).is_some_and(|f| f.lookup_glyph_index(ch) != 0 || ch == ' ') {
                return self.fonts.custom[i as usize].1.as_ref().expect("just checked");
            }
            return self.font(Face::Medium, ch);
        }
        let extra = match face {
            Face::Custom(_) => None,
            Face::Regular | Face::Medium => None,
            Face::Bold => Some(0),
            Face::Italic => Some(1),
            Face::BoldItalic => Some(2),
            Face::Mono => Some(3),
            Face::MonoBold => Some(4),
        };
        if let Some(k) = extra {
            if self.fonts.faces[k].is_none() {
                self.fonts.faces[k] = Some(load_font(&FACE_FILES[k]));
            }
            if self.fonts.faces[k].as_ref().and_then(|f| f.as_ref()).is_some_and(|f| f.lookup_glyph_index(ch) != 0 || ch == ' ') {
                return self.fonts.faces[k].as_ref().and_then(|f| f.as_ref()).expect("just checked");
            }
        }
        let medium = matches!(face, Face::Medium | Face::Bold | Face::BoldItalic | Face::MonoBold);
        let (main, back) = if medium { (&self.fonts.medium, &self.fonts.fallback_medium) } else { (&self.fonts.regular, &self.fonts.fallback) };
        if main.lookup_glyph_index(ch) != 0 || ch == ' ' {
            return main;
        }
        if back.lookup_glyph_index(ch) != 0 {
            return back;
        }
        self.fonts.symbols.as_ref().filter(|s| s.lookup_glyph_index(ch) != 0).unwrap_or(main)
    }
    /// Use another font family for all text (empty = built-in). Cached glyphs are dropped.
    pub fn set_font_family(&mut self, name: &str) -> bool {
        if self.fonts.family == name {
            return true;
        }
        let ok = self.fonts.use_family(name);
        self.fonts_gen += 1;
        self.glyphs.clear();
        self.lines.clear();
        ok
    }
    pub fn font_family(&self) -> &str {
        &self.fonts.family
    }
    /// `s` shortened with an ellipsis so that it fits `max_w` pixels.
    fn ellipsize_p(&mut self, s: &str, size: f32, medium: bool, max_w: f32) -> String {
        if self.text_width_p(s, size, medium) <= max_w {
            return s.to_string();
        }
        let mut chars: Vec<char> = s.chars().collect();
        while !chars.is_empty() {
            chars.pop();
            let cand: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
            if self.text_width_p(&cand, size, medium) <= max_w {
                return cand;
            }
        }
        String::new()
    }
    /// The glyphs `Cmd::Text` paints, where it paints them (screen pixels), for a renderer that paints text itself.
    pub fn glyph_run(&mut self, cmd: &Cmd) -> Vec<Glyph> {
        let Cmd::Text { x, y, s, size, face, .. } = cmd else { return vec![] };
        let (x, y, size, face) = (*x, *y, *size, *face);
        let mut out = vec![];
        if self.needs_intl(s, face) {
            let line = self.intl_line(s, size, face);
            let mut h = Hash64(0x51ed270b27a0e3f1);
            h.bytes(s.as_bytes());
            h.f(size);
            h.u(face_number(face));
            h.u(self.fonts_gen);
            for (k, item) in line.items.iter().enumerate() {
                let id = (h.0 ^ (k as u64).wrapping_mul(0x9e3779b97f4a7c15)).rotate_left(17) | 1 << 63;
                match item {
                    Item::Mask { x: gx, y: gy, w, h: gh, data } => out.push(Glyph { x: (x + gx).round() as i32, y: (y + gy).round() as i32, w: *w as u32, h: *gh as u32, id, mask: Some(data.clone()), picture: None }),
                    Item::Picture { x: gx, y: gy, pm } => out.push(Glyph { x: (x + gx).round() as i32, y: (y + gy).round() as i32, w: pm.width(), h: pm.height(), id, mask: None, picture: Some(pm.clone()) }),
                }
            }
            return out;
        }
        let mut pen = x;
        let key_size = size.to_bits();
        for ch in s.chars() {
            let key = (ch, key_size, face);
            if !self.glyphs.contains_key(&key) {
                if self.glyphs.len() > 20_000 {
                    self.glyphs.clear();
                }
                let g = self.font(face, ch).rasterize(ch, size);
                self.glyphs.insert(key, g);
            }
            let (m, bmp) = &self.glyphs[&key];
            let gx = (pen + m.xmin as f32).round() as i32;
            let gy = (y - m.height as f32 - m.ymin as f32).round() as i32;
            if m.width > 0 && m.height > 0 {
                let mut h = Hash64(ch as u64);
                h.u(key_size as u64);
                h.u(face_number(face));
                h.u(self.fonts_gen);
                out.push(Glyph { x: gx, y: gy, w: m.width as u32, h: m.height as u32, id: h.0 & !(1 << 63), mask: Some(bmp.clone()), picture: None });
            }
            pen += m.advance_width;
        }
        out
    }
    fn text_width_p(&mut self, s: &str, size: f32, medium: bool) -> f32 {
        self.width_face_p(s, size, if medium { Face::Medium } else { Face::Regular })
    }
    /// Is there anything the interface fonts cannot draw one character at a time?
    fn needs_intl(&mut self, s: &str, face: Face) -> bool {
        !s.is_ascii() && (crate::intl::needs_shaping(s) || s.chars().any(|c| !c.is_ascii() && !c.is_control() && (crate::emoji::pictured_by_default(c) || self.font(face, c).lookup_glyph_index(c) == 0)))
    }
    /// Lay out a line that needs other fonts or shaping (remembered: shaping is not free).
    fn intl_line(&mut self, s: &str, size: f32, face: Face) -> std::rc::Rc<Line> {
        let key = (s.to_string(), size.to_bits(), face);
        if let Some(l) = self.lines.get(&key) {
            return l.clone();
        }
        let runs = crate::intl::runs(s, |c| c == ' ' || (!crate::intl::is_complex(c) && !crate::emoji::pictured_by_default(c) && self.font(face, c).lookup_glyph_index(c) != 0));
        let (mut pen, mut items) = (0.0f32, vec![]);
        for run in runs {
            match run {
                crate::intl::Run::Own(text) => {
                    for ch in text.chars() {
                        let (m, bmp) = self.font(face, ch).rasterize(ch, size);
                        items.push(Item::Mask { x: pen + m.xmin as f32, y: -(m.height as f32) - m.ymin as f32, w: m.width, h: m.height, data: bmp });
                        pen += m.advance_width;
                    }
                }
                crate::intl::Run::Other { font, text, rtl } => {
                    let (glyphs, advance) = crate::intl::shape(font, &text, rtl, size);
                    let colour = crate::intl::is_colour(font);
                    for g in glyphs {
                        if colour {
                            if let Some(pm) = crate::intl::picture(font, g.glyph, size) {
                                items.push(Item::Picture { x: pen + g.x, y: -size * 0.95 + g.y, pm });
                            }
                        } else if let Some((left, bottom, w, h, data)) = crate::intl::mask(font, g.glyph, size) {
                            items.push(Item::Mask { x: pen + g.x + left as f32, y: g.y - (bottom as f32 + h as f32), w, h, data });
                        }
                    }
                    pen += advance;
                }
            }
        }
        if self.lines.len() > 600 {
            self.lines.clear();
        }
        let line = std::rc::Rc::new(Line { items, width: pen });
        self.lines.insert(key, line.clone());
        line
    }
    /// Blend a coverage mask in one colour at canvas pixels (gx, gy), inside the clip.
    #[allow(clippy::too_many_arguments)]
    fn blit_mask(&mut self, gx: i32, gy: i32, gw: usize, gh: usize, bmp: &[u8], c: Rgba, clip: (i32, i32, i32, i32)) {
        self.touched = true;
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let (cx0, cy0, cx1, cy1) = clip;
        let data = self.pm.data_mut();
        for row in 0..gh as i32 {
            let py = gy + row;
            if py < cy0.max(0) || py >= cy1.min(h) {
                continue;
            }
            for colm in 0..gw as i32 {
                let px = gx + colm;
                if px < cx0.max(0) || px >= cx1.min(w) {
                    continue;
                }
                let cov = bmp[(row as usize) * gw + colm as usize] as u32;
                if cov == 0 {
                    continue;
                }
                let a = cov * c[3] as u32 / 255;
                let i = ((py * w + px) * 4) as usize;
                for k in 0..3 {
                    let d = data[i + k] as u32;
                    data[i + k] = ((c[k] as u32 * a + d * (255 - a)) / 255) as u8;
                }
                data[i + 3] = (a + data[i + 3] as u32 * (255 - a) / 255).min(255) as u8;
            }
        }
    }
    /// Draw a picture glyph (its own colours, premultiplied), faded by `alpha`, inside the clip.
    fn blit_picture(&mut self, gx: i32, gy: i32, src: &Pixmap, alpha: u8, clip: (i32, i32, i32, i32)) {
        self.touched = true;
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let (cx0, cy0, cx1, cy1) = clip;
        let (sw, sh) = (src.width() as i32, src.height() as i32);
        let from = src.data();
        let data = self.pm.data_mut();
        for row in 0..sh {
            let py = gy + row;
            if py < cy0.max(0) || py >= cy1.min(h) {
                continue;
            }
            for colm in 0..sw {
                let px = gx + colm;
                if px < cx0.max(0) || px >= cx1.min(w) {
                    continue;
                }
                let s = ((row * sw + colm) * 4) as usize;
                let a = from[s + 3] as u32 * alpha as u32 / 255;
                if a == 0 {
                    continue;
                }
                let i = ((py * w + px) * 4) as usize;
                for k in 0..4 {
                    let v = from[s + k] as u32 * alpha as u32 / 255;
                    data[i + k] = (v + data[i + k] as u32 * (255 - a) / 255).min(255) as u8;
                }
            }
        }
    }
    fn width_face_p(&mut self, s: &str, size: f32, face: Face) -> f32 {
        let (size, face) = self.lettered(size * self.text_scale, face);
        if self.needs_intl(s, face) {
            return self.intl_line(s, size, face).width;
        }
        s.chars().map(|c| self.font(face, c).metrics(c, size).advance_width).sum()
    }
    /// Draw text with its baseline at `y`. Returns advance width.
    fn text_p(&mut self, x: f32, y: f32, s: &str, size: f32, medium: bool, c: Rgba) -> f32 {
        self.text_face_p(x, y, s, size, if medium { Face::Medium } else { Face::Regular }, c)
    }
    fn text_face_p(&mut self, x: f32, y: f32, s: &str, size: f32, face: Face, c: Rgba) -> f32 {
        self.touched = true;
        let (size, face) = self.lettered(size * self.text_scale, face);
        if self.deferring() {
            let width = if self.needs_intl(s, face) { self.intl_line(s, size, face).width } else { s.chars().map(|ch| self.font(face, ch).metrics(ch, size).advance_width).sum() };
            self.audit_text(x - self.origin.0, y - self.origin.1, s, size, width, c[3]);
            self.record(Cmd::Text { x, y, s: s.to_string(), size, face, c });
            return width;
        }
        self.text_resolved(x, y, s, size, face, c)
    }
    /// Paint text whose size and face are final (lettering and text scale applied).
    fn text_resolved(&mut self, x: f32, y: f32, s: &str, size: f32, face: Face, c: Rgba) -> f32 {
        self.touched = true;
        let (x, y) = (x - self.origin.0, y - self.origin.1);
        let (ocx, ocy) = (self.origin.0 as i32, self.origin.1 as i32);
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let clip = self.clip.last().map(|&(a, b, c2, d, _)| (a - ocx, b - ocy, c2 - ocx, d - ocy)).unwrap_or((0, 0, w, h));
        if self.needs_intl(s, face) {
            let line = self.intl_line(s, size, face);
            for item in &line.items {
                match item {
                    Item::Mask { x: gx, y: gy, w: gw, h: gh, data } => self.blit_mask((x + gx).round() as i32, (y + gy).round() as i32, *gw, *gh, data, c, clip),
                    Item::Picture { x: gx, y: gy, pm } => self.blit_picture((x + gx).round() as i32, (y + gy).round() as i32, pm, c[3], clip),
                }
            }
            if !self.replaying {
                self.audit_text(x, y, s, size, line.width, c[3]);
            }
            return line.width;
        }
        let mut pen = x;
        let key_size = size.to_bits();
        for ch in s.chars() {
            let key = (ch, key_size, face);
            if !self.glyphs.contains_key(&key) {
                // many sizes and scripts add up: start over rather than grow without end
                if self.glyphs.len() > 20_000 {
                    self.glyphs.clear();
                }
                let g = self.font(face, ch).rasterize(ch, size);
                self.glyphs.insert(key, g);
            }
            let (m, bmp) = self.glyphs.remove(&key).expect("just made");
            let gx = (pen + m.xmin as f32).round() as i32;
            let gy = (y - m.height as f32 - m.ymin as f32).round() as i32;
            self.blit_mask(gx, gy, m.width, m.height, &bmp, c, clip);
            pen += m.advance_width;
            self.glyphs.insert(key, (m, bmp));
        }
        if !self.replaying {
            self.audit_text(x, y, s, size, pen - x, c[3]);
        }
        pen - x
    }
    pub fn save_png(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(report) = std::env::var_os("GLASS_TEXT_AUDIT") {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let lines: String = self.text_faults().into_iter().map(|f| format!("{name}: {f}\n")).collect();
            if !lines.is_empty() {
                use std::io::Write;
                if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(report) {
                    let _ = file.write_all(lines.as_bytes());
                }
            }
        }
        self.pm.save_png(path).map_err(|e| e.to_string())
    }
}

struct Grab {
    x0: i32,
    y0: i32,
    w: usize,
    h: usize,
    data: Vec<u8>,
}

fn downsample2(g: &Grab) -> Grab {
    let (w, h) = ((g.w / 2).max(1), (g.h / 2).max(1));
    let mut data = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            for ch in 0..4 {
                let mut sum = 0u32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((x * 2 + dx).min(g.w - 1), (y * 2 + dy).min(g.h - 1));
                    sum += g.data[(sy * g.w + sx) * 4 + ch] as u32;
                }
                data[(y * w + x) * 4 + ch] = (sum / 4) as u8;
            }
        }
    }
    Grab { x0: g.x0, y0: g.y0, w, h, data }
}

fn sample_bilinear(g: &Grab, x: f32, y: f32, ch: usize) -> f32 {
    let fx = (x - 0.5).clamp(0.0, g.w as f32 - 1.001);
    let fy = (y - 0.5).clamp(0.0, g.h as f32 - 1.001);
    let (ix, iy) = (fx as usize, fy as usize);
    let (tx, ty) = (fx - ix as f32, fy - iy as f32);
    let at = |xx: usize, yy: usize| g.data[(yy * g.w + xx) * 4 + ch] as f32;
    let top = at(ix, iy) * (1.0 - tx) + at(ix + 1, iy) * tx;
    let bot = at(ix, iy + 1) * (1.0 - tx) + at(ix + 1, iy + 1) * tx;
    top * (1.0 - ty) + bot * ty
}

/// Signed distance inside a rounded rect: (distance from the edge, positive inside; outward unit normal).
pub fn rrect_sdf(px: f32, py: f32, r: Rect, rad: f32) -> (f32, f32, f32) {
    let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (dx, dy) = (px - cx, py - cy);
    let (qx, qy) = (dx.abs() - (r.w / 2.0 - rad), dy.abs() - (r.h / 2.0 - rad));
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let d_out = outside + qx.max(qy).min(0.0) - rad;
    let (nx, ny) = if qx > 0.0 && qy > 0.0 {
        (qx / outside * dx.signum(), qy / outside * dy.signum())
    } else if qx > qy {
        (dx.signum(), 0.0)
    } else {
        (0.0, dy.signum())
    };
    (-d_out, nx, ny)
}

/// Separable box blur on premultiplied RGBA8, `passes` iterations (approximates a gaussian).
/// A blurred copy of `src` (radius in px): downsampled, box-blurred and scaled back up, like the glass backdrop.
pub fn blur_pixmap(src: &Pixmap, radius: f32) -> Pixmap {
    let f = 4.0f32;
    let (w, h) = (src.width(), src.height());
    if radius < 1.0 {
        return src.clone();
    }
    let (sw, sh) = (((w as f32 / f).ceil() as u32).max(1), ((h as f32 / f).ceil() as u32).max(1));
    let Some(mut small) = Pixmap::new(sw, sh) else { return src.clone() };
    let down = PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() };
    small.draw_pixmap(0, 0, src.as_ref(), &down, Transform::from_scale(1.0 / f, 1.0 / f), None);
    box_blur(small.data_mut(), sw as usize, sh as usize, ((radius / f).round() as usize).max(1), 3);
    let mut out = Pixmap::new(w, h).unwrap();
    let pat = Pattern::new(small.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, Transform::from_scale(f, f));
    let mut p = Paint::default();
    p.shader = pat;
    out.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, h as f32).unwrap(), &p, Transform::identity(), None);
    out
}

fn box_blur(data: &mut [u8], w: usize, h: usize, r: usize, passes: usize) {
    let mut tmp = vec![0u8; data.len()];
    for _ in 0..passes {
        blur_pass(data, &mut tmp, w, h, r, true);
        blur_pass(&tmp, data, w, h, r, false);
    }
}
fn blur_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horiz: bool) {
    let (len, lines) = if horiz { (w, h) } else { (h, w) };
    let stride = if horiz { 4 } else { w * 4 };
    let line_stride = if horiz { w * 4 } else { 4 };
    let win = (2 * r + 1) as u32;
    for l in 0..lines {
        let base = l * line_stride;
        for ch in 0..4 {
            let at = |i: isize| -> u32 { src[base + (i.clamp(0, len as isize - 1) as usize) * stride + ch] as u32 };
            let mut sum: u32 = 0;
            for i in -(r as isize)..=(r as isize) {
                sum += at(i);
            }
            for i in 0..len {
                dst[base + i * stride + ch] = (sum / win) as u8;
                sum = sum + at(i as isize + r as isize + 1) - at(i as isize - r as isize);
            }
        }
    }
}

/// Public drawing API in logical units: everything is multiplied by the canvas scale and handed to the pixel-exact
/// implementations (`*_p`). At scale 1.0 this is the identity.
impl Canvas {
    pub fn scale(&self) -> f32 {
        self.scale
    }
    pub fn set_scale(&mut self, s: f32) {
        self.scale = if s.is_finite() { s.clamp(0.25, 8.0) } else { 1.0 };
    }
    /// Canvas size in logical units.
    pub fn logical_size(&self) -> (f32, f32) {
        (self.pm.width() as f32 / self.scale, self.pm.height() as f32 / self.scale)
    }
    fn sr(&self, r: Rect) -> Rect {
        let s = self.scale;
        Rect::new(r.x * s, r.y * s, r.w * s, r.h * s)
    }
    fn spts(&self, pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
        pts.iter().map(|p| (p.0 * self.scale, p.1 * self.scale)).collect()
    }
    fn st(&self, t: &Tokens) -> Tokens {
        let mut x = t.clone();
        x.blur_radius *= self.scale;
        x.bezel *= self.scale;
        x
    }
    /// A client surface filling logical rectangle `r` with corners rounded by `rad` (GPU compositor only).
    pub fn external(&mut self, key: u64, r: Rect, rad: f32) {
        let (r, rad) = (self.sr(r), rad * self.scale);
        self.external_p(key, r, rad)
    }
    pub fn begin_layer(&mut self, bounds: Rect, alpha: f32) {
        let r = self.sr(bounds);
        self.begin_layer_p(r, alpha)
    }
    pub fn set_layer_transform(&mut self, scale: f32, anchor: (f32, f32)) {
        self.set_layer_transform_p(scale, (anchor.0 * self.scale, anchor.1 * self.scale))
    }
    pub fn dim(&mut self, alpha: u8) {
        self.dim_p(alpha)
    }
    /// Draw an image whose pixels are already physical (a client's buffer at the output scale), at a logical position.
    pub fn draw_image(&mut self, x: i32, y: i32, img: &Pixmap) {
        let s = self.scale;
        self.draw_image_p((x as f32 * s).round() as i32, (y as f32 * s).round() as i32, img)
    }
    pub fn draw_image_fit(&mut self, r: Rect, img: &Pixmap) {
        let r = self.sr(r);
        self.draw_image_fit_p(r, img)
    }
    pub fn draw_image_rounded(&mut self, x: i32, y: i32, img: &Pixmap, rad: f32) {
        let s = self.scale;
        self.draw_image_rounded_p((x as f32 * s).round() as i32, (y as f32 * s).round() as i32, img, rad * s)
    }
    /// `img` at pixel (x0, y0), premultiplied over what is there, under the current clip, with corners rounded by `rad`.
    fn blit(&mut self, x0: i32, y0: i32, img: &Pixmap, rad: f32) {
        self.touched = true;
        let (cw, ch) = (self.pm.width() as i32, self.pm.height() as i32);
        let (iw, ih) = (img.width() as i32, img.height() as i32);
        let (xa, xb) = (x0.max(0), (x0 + iw).min(cw));
        let (ya, yb) = (y0.max(0), (y0 + ih).min(ch));
        if xa >= xb || ya >= yb {
            return;
        }
        let rad = rad.max(0.0).min(iw as f32 / 2.0).min(ih as f32 / 2.0);
        let mask = self.mask.as_ref().map(|m| m.data());
        let src = img.data();
        let dst = self.pm.data_mut();
        let n = (xb - xa) as usize;
        for y in ya..yb {
            let iy = y - y0;
            let s = &src[((iy * iw + (xa - x0)) * 4) as usize..][..n * 4];
            let row = (y * cw + xa) as usize;
            let m = mask.map(|m| &m[row..row + n]);
            let d = &mut dst[row * 4..row * 4 + n * 4];
            // how far this row is inside a rounded corner's band
            let dy = if (iy as f32) < rad { rad - iy as f32 - 0.5 } else if (iy as f32) > ih as f32 - 1.0 - rad { iy as f32 + 0.5 - (ih as f32 - rad) } else { -1.0 };
            let plain = dy <= 0.0 && m.is_none_or(|m| m.iter().all(|&c| c == 255)) && s.chunks_exact(4).all(|p| p[3] == 255);
            if plain {
                d.copy_from_slice(s);
                continue;
            }
            for k in 0..n {
                let mut cov = m.map_or(255u32, |m| m[k] as u32);
                if dy > 0.0 {
                    let ix = (xa - x0) as f32 + k as f32;
                    let dx = if ix < rad { rad - ix - 0.5 } else if ix > iw as f32 - 1.0 - rad { ix + 0.5 - (iw as f32 - rad) } else { -1.0 };
                    if dx > 0.0 {
                        cov = cov * ((rad - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0) * 255.0) as u32 / 255;
                    }
                }
                if cov == 0 {
                    continue;
                }
                let p = &s[k * 4..k * 4 + 4];
                let o = &mut d[k * 4..k * 4 + 4];
                let a = p[3] as u32 * cov / 255;
                if a == 255 {
                    o.copy_from_slice(p);
                } else if a > 0 || p[0] > 0 || p[1] > 0 || p[2] > 0 {
                    for c in 0..4 {
                        o[c] = ((p[c] as u32 * cov + o[c] as u32 * (255 - a)) / 255).min(255) as u8;
                    }
                }
            }
        }
    }
    /// Draw `img` scaled by `k` (physical pixels per image pixel) with its top-left at logical (x, y), clipped to a rounded
    /// rectangle of that size. Hosted apps: k = ui scale / the app's buffer scale (1.0 when they render at our scale).
    pub fn draw_image_k(&mut self, x: f32, y: f32, img: &Pixmap, k: f32, rad: f32) {
        if self.deferring() {
            return self.record(Cmd::ImageK { x, y, img: std::sync::Arc::new(img.clone()), k, rad });
        }
        self.touched = true;
        let s = self.scale;
        let (px, py) = (x * s - self.origin.0, y * s - self.origin.1);
        if (k - 1.0).abs() < 1e-3 && (px - px.round()).abs() < 1e-2 && (py - py.round()).abs() < 1e-2 {
            // a surface drawn at its own size on the pixel grid (every app window): blend rows directly
            return self.blit(px.round() as i32, py.round() as i32, img, rad * s);
        }
        let (w, h) = (img.width() as f32 * k, img.height() as f32 * k);
        let Some(rect) = tiny_skia::Rect::from_xywh(px, py, w, h) else { return };
        let mut paint = Paint::default();
        let quality = if (k - 1.0).abs() < 1e-3 { tiny_skia::FilterQuality::Nearest } else { tiny_skia::FilterQuality::Bicubic };
        paint.shader = tiny_skia::Pattern::new(img.as_ref(), SpreadMode::Pad, quality, 1.0, Transform::from_translate(px, py).pre_scale(k, k));
        paint.anti_alias = true;
        if rad > 0.0 {
            let path = rrect_path(Rect::new(px, py, w, h), rad * s);
            self.pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), self.mask.as_ref());
        } else {
            self.pm.fill_rect(rect, &paint, Transform::identity(), self.mask.as_ref());
        }
    }
    pub fn fill_rrect(&mut self, r: Rect, rad: f32, c: Rgba) {
        let (r, rad) = (self.sr(r), rad * self.scale);
        self.fill_rrect_p(r, rad, c)
    }
    pub fn stroke_rrect(&mut self, r: Rect, rad: f32, w: f32, c: Rgba) {
        let (r, rad, w) = (self.sr(r), rad * self.scale, w * self.scale);
        self.stroke_rrect_p(r, rad, w, c)
    }
    pub fn fill_poly(&mut self, pts: &[(f32, f32)], c: Rgba) {
        let p = self.spts(pts);
        self.fill_poly_p(&p, c)
    }
    pub fn polyline(&mut self, pts: &[(f32, f32)], w: f32, c: Rgba) {
        let (p, w) = (self.spts(pts), w * self.scale);
        self.polyline_p(&p, w, c)
    }
    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgba) {
        let s = self.scale;
        self.fill_circle_p(cx * s, cy * s, r * s, c)
    }
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, c: Rgba) {
        let s = self.scale;
        self.line_p(x0 * s, y0 * s, x1 * s, y1 * s, w * s, c)
    }
    pub fn vgradient_rrect(&mut self, r: Rect, rad: f32, top: Rgba, bottom: Rgba) {
        let (r, rad) = (self.sr(r), rad * self.scale);
        self.vgradient_rrect_p(r, rad, top, bottom)
    }
    pub fn soft_shadow(&mut self, r: Rect, rad: f32, spread: f32, strength: f32) {
        let (r, rad, sp) = (self.sr(r), rad * self.scale, spread * self.scale);
        self.soft_shadow_p(r, rad, sp, strength)
    }
    pub fn blur_backdrop(&mut self, r: Rect, rad: f32, blur: f32) {
        let (r, rad, b) = (self.sr(r), rad * self.scale, blur * self.scale);
        self.blur_backdrop_p(r, rad, b)
    }
    pub fn glass(&mut self, r: Rect, rad: f32, t: &Tokens) {
        // a pane covers whatever asked for another pointer underneath
        self.cursor_area(r, "");
        let (r, rad, t) = (self.sr(r), rad * self.scale, self.st(t));
        self.glass_p(r, rad, &t)
    }
    pub fn glass_with(&mut self, r: Rect, rad: f32, t: &Tokens, tint: Option<Rgba>) {
        let (r, rad, t) = (self.sr(r), rad * self.scale, self.st(t));
        self.glass_with_p(r, rad, &t, tint)
    }
    pub fn push_clip(&mut self, r: Rect) {
        let r = self.sr(r);
        self.push_clip_p(r)
    }
    pub fn push_clip_rounded(&mut self, r: Rect, rad: f32) {
        let (r, rad) = (self.sr(r), rad * self.scale);
        self.push_clip_rounded_p(r, rad)
    }
    /// `s` shortened with an ellipsis so that it fits `max_w` logical pixels.
    pub fn ellipsize(&mut self, s: &str, size: f32, medium: bool, max_w: f32) -> String {
        let k = self.scale;
        self.ellipsize_p(s, size * k, medium, max_w * k)
    }
    pub fn text_width(&mut self, s: &str, size: f32, medium: bool) -> f32 {
        let k = self.scale;
        self.text_width_p(s, size * k, medium) / k
    }
    /// The logical width of text in a face.
    pub fn text_width_face(&mut self, s: &str, size: f32, face: Face) -> f32 {
        let k = self.scale;
        self.width_face_p(s, size * k, face) / k
    }
    /// Draw text in a face with its baseline at logical (x, y); returns the logical width.
    pub fn text_face(&mut self, x: f32, y: f32, s: &str, size: f32, face: Face, c: Rgba) -> f32 {
        let k = self.scale;
        self.text_face_p(x * k, y * k, s, size * k, face, c) / k
    }
    /// Draw text with its baseline at logical (x, y); returns the logical width.
    pub fn text(&mut self, x: f32, y: f32, s: &str, size: f32, medium: bool, c: Rgba) -> f32 {
        let k = self.scale;
        self.text_p(x * k, y * k, s, size * k, medium, c) / k
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;
    #[test]
    fn overlapping_and_cut_off_writing_is_reported() {
        let mut c = Canvas::new(300, 120);
        c.start_audit();
        c.text(10.0, 30.0, "First line", 14.0, false, [255; 4]);
        c.text(10.0, 60.0, "Second line", 14.0, false, [255; 4]);
        c.text(10.0, 30.0, "First line", 14.0, false, [255; 4]);
        assert!(c.text_faults().is_empty(), "apart, or the same words twice: {:?}", c.text_faults());
        c.text(40.0, 62.0, "On top", 14.0, false, [255; 4]);
        c.text(260.0, 100.0, "Runs off the edge", 14.0, false, [255; 4]);
        let f = c.text_faults();
        assert!(f.len() == 2 && f.iter().any(|x| x.starts_with("overlap: \"Second line\" and \"On top\"")) && f.iter().any(|x| x.starts_with("cut off")), "{f:?}");
        // something solid painted over hides what was there; a faint wash does not
        c.fill_rrect(Rect::new(0.0, 40.0, 300.0, 40.0), 6.0, [0, 0, 0, 30]);
        assert_eq!(c.text_faults().len(), 2);
        c.fill_rrect(Rect::new(0.0, 40.0, 300.0, 40.0), 6.0, [0, 0, 0, 255]);
        assert_eq!(c.text_faults().len(), 1);
        // text scrolled out of a clipped list is not showing
        c.clear();
        c.push_clip(Rect::new(0.0, 0.0, 100.0, 40.0));
        c.text(10.0, 90.0, "Scrolled away", 14.0, false, [255; 4]);
        c.text(10.0, 20.0, "A long line that the list clips", 14.0, false, [255; 4]);
        c.pop_clip();
        assert!(c.text_faults().is_empty(), "{:?}", c.text_faults());
        // a button starting in the middle of a sentence is reported; one beside it is not
        c.clear();
        let w = c.text(10.0, 30.0, "A sentence that is rather long", 12.0, false, [255; 4]);
        c.fill_rrect(Rect::new(w + 20.0, 16.0, 60.0, 24.0), 8.0, [255, 255, 255, 40]);
        assert!(c.text_faults().is_empty());
        c.fill_rrect(Rect::new(w / 2.0, 16.0, 200.0, 24.0), 8.0, [255, 255, 255, 40]);
        assert!(c.text_faults().iter().any(|f| f.starts_with("runs under a control")), "{:?}", c.text_faults());
    }
}

#[cfg(test)]
mod optics_tests {
    use super::*;
    use crate::Settings;

    fn render(refraction: f32, chromatic: f32) -> Canvas {
        let mut c = Canvas::new(240, 160);
        // high-frequency vertical stripes so any displacement shows up
        for y in 0..160u32 {
            for x in 0..240u32 {
                let v = if (x / 6) % 2 == 0 { 230 } else { 30 };
                let i = ((y * 240 + x) * 4) as usize;
                c.pm.data_mut()[i..i + 4].copy_from_slice(&[v, v / 2 + 40, 255 - v, 255]);
            }
        }
        let s = Settings { refraction, chromatic, legibility: false, ..Default::default() };
        let t = Tokens::from_settings(&s);
        c.glass(Rect::new(40.0, 30.0, 160.0, 100.0), 18.0, &t);
        c
    }
    fn px(c: &Canvas, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * 240 + x) * 4) as usize;
        c.pm.data()[i..i + 4].try_into().unwrap()
    }

    // Probe the left edge: its normal is horizontal, so displacement runs across the vertical stripes.
    fn left_edge(c: &Canvas) -> Vec<[u8; 4]> {
        (45..115).flat_map(|y| (41..46).map(move |x| (x, y))).map(|(x, y)| px(c, x, y)).collect()
    }

    #[test]
    fn refraction_only_changes_the_bezel() {
        let off = render(0.0, 0.0);
        let on = render(0.9, 0.0);
        assert_eq!(px(&off, 120, 80), px(&on, 120, 80), "interior must be untouched");
        let changed = left_edge(&off).iter().zip(left_edge(&on)).filter(|(a, b)| *a != b).count();
        assert!(changed > 100, "rim pixels should differ, changed={changed}");
    }

    #[test]
    fn chromatic_aberration_separates_channels() {
        let a = left_edge(&render(0.9, 0.0));
        let b = left_edge(&render(0.9, 1.0));
        let d = |ch: usize| -> i32 { a.iter().zip(&b).map(|(p, q)| (p[ch] as i32 - q[ch] as i32).abs()).sum() };
        let (dr, dg, db) = (d(0), d(1), d(2));
        assert!(dr > 1500 && db > 1500, "R and B should shift: r={dr} b={db}");
        assert!(dg < dr / 2 && dg < db / 2, "green is the reference channel: g={dg} r={dr} b={db}");
    }

    #[test]
    fn sdf_is_sane() {
        let r = Rect::new(0.0, 0.0, 100.0, 60.0);
        let (d, nx, ny) = rrect_sdf(50.0, 3.0, r, 10.0);
        assert!((d - 3.0).abs() < 1e-3 && nx == 0.0 && ny == -1.0);
        let (d, ..) = rrect_sdf(50.0, 30.0, r, 10.0);
        assert!((d - 30.0).abs() < 1e-3);
    }
}

#[cfg(test)]
mod legibility_tests {
    use super::*;
    use crate::a11y::contrast;
    use crate::Settings;

    /// Worst (lowest) contrast of `text` against the glass surface sampled over the window interior.
    fn worst_contrast(backdrop: [u8; 3], settings: &Settings) -> f32 {
        let mut c = Canvas::new(300, 200);
        c.pm.fill(tiny_skia::Color::from_rgba8(backdrop[0], backdrop[1], backdrop[2], 255));
        let t = Tokens::from_settings(settings);
        c.glass(Rect::new(40.0, 30.0, 220.0, 140.0), 18.0, &t);
        let text = [t.text_dim[0], t.text_dim[1], t.text_dim[2]];
        let mut worst = f32::MAX;
        // text lives at least 12 px inside the edge, outside the decorative specular rim zone
        for y in (44..156).step_by(4) {
            for x in (54..246).step_by(8) {
                let i = ((y * 300 + x) * 4) as usize;
                let px = &c.pm.data()[i..i + 4];
                worst = worst.min(contrast(text, [px[0], px[1], px[2]]));
            }
        }
        worst
    }

    const BACKDROPS: [(&str, [u8; 3]); 7] = [
        ("white", [255, 255, 255]),
        ("light grey", [210, 210, 210]),
        ("bright yellow", [255, 235, 90]),
        ("bright cyan", [90, 235, 255]),
        ("mid grey", [128, 128, 128]),
        ("saturated red", [255, 40, 40]),
        ("black", [0, 0, 0]),
    ];

    #[test]
    fn default_and_clear_glass_stay_wcag_aa_over_any_backdrop() {
        for (preset, refr, chroma, blur, bezel, opacity) in [("Dark", 0.6, 0.35, 24.0, 16.0, 0.42), ("Clear", 0.9, 0.5, 8.0, 22.0, 0.12), ("Frosted", 0.35, 0.15, 34.0, 14.0, 0.55)] {
            let s = Settings { refraction: refr, chromatic: chroma, blur, bezel, glass_opacity: opacity, ..Default::default() };
            for (name, rgb) in BACKDROPS {
                let w = worst_contrast(rgb, &s);
                assert!(w >= 4.5, "{preset} over {name}: contrast {w:.2} < 4.5");
            }
        }
    }

    #[test]
    fn without_legibility_the_problem_is_real() {
        // documents why the feature exists: the plain tint fails AA over bright backdrops
        let off = Settings { legibility: false, ..Default::default() };
        let w = worst_contrast([255, 255, 255], &off);
        assert!(w < 4.5, "expected the unassisted default glass to fail over white, got {w:.2}");
        let clear_off = Settings { legibility: false, glass_opacity: 0.12, ..Default::default() };
        assert!(worst_contrast([255, 255, 255], &clear_off) < 3.0);
    }

    #[test]
    fn dark_backdrops_keep_the_users_clear_look() {
        // adaptive tint must not darken glass that is already readable
        let s = Settings { glass_opacity: 0.12, ..Default::default() };
        let base = Tokens::from_settings(&s).glass_tint[3];
        let c = Canvas::new(300, 200);
        assert_eq!(c.legible_alpha(Rect::new(40.0, 30.0, 220.0, 140.0), &Tokens::from_settings(&s)), base, "black backdrop must keep alpha {base}");
    }
}


#[cfg(test)]
mod clip_tests {
    use super::*;

    #[test]
    fn rounded_clip_cuts_the_corners_but_keeps_the_middle() {
        let mut c = Canvas::new(120, 120);
        let r = Rect::new(10.0, 10.0, 100.0, 100.0);
        c.push_clip_rounded(r, 30.0);
        c.fill_rrect(Rect::new(0.0, 0.0, 120.0, 120.0), 0.0, [255, 0, 0, 255]);
        c.pop_clip();
        let px = |x: usize, y: usize| c.pm.data()[(y * 120 + x) * 4 + 3];
        assert_eq!(px(11, 11), 0, "the sharp corner of the rect must be clipped away");
        assert_eq!(px(60, 60), 255, "the middle is painted");
        assert_eq!(px(60, 12), 255, "straight edges are painted right up to the edge");
        assert_eq!(px(3, 60), 0, "outside the clip is untouched");
    }

    #[test]
    fn nested_clips_intersect() {
        let mut c = Canvas::new(100, 100);
        c.push_clip_rounded(Rect::new(0.0, 0.0, 100.0, 100.0), 40.0);
        c.push_clip(Rect::new(0.0, 50.0, 100.0, 50.0));
        c.fill_rrect(Rect::new(0.0, 0.0, 100.0, 100.0), 0.0, [0, 255, 0, 255]);
        c.pop_clip();
        c.pop_clip();
        let px = |x: usize, y: usize| c.pm.data()[(y * 100 + x) * 4 + 3];
        assert_eq!(px(50, 20), 0, "above the inner rect");
        assert_eq!(px(50, 70), 255, "inside both");
        assert_eq!(px(2, 97), 0, "bottom-left corner is rounded by the outer clip");
    }

    #[test]
    fn ellipsize_always_fits_and_keeps_short_text() {
        let mut c = Canvas::new(10, 10);
        assert_eq!(c.ellipsize("Files", 15.0, true, 400.0), "Files");
        for max in [30.0, 80.0, 150.0, 260.0] {
            let long = "A very long window title that would run underneath the window buttons";
            let e = c.ellipsize(long, 15.0, true, max);
            assert!(c.text_width(&e, 15.0, true) <= max, "{e} wider than {max}");
            assert!(e.ends_with('…') || e.is_empty());
        }
        assert_eq!(c.ellipsize("x", 15.0, true, 1.0), "");
    }

    #[test]
    fn image_drawn_rounded_has_transparent_corners() {
        let mut c = Canvas::new(80, 80);
        let mut img = Pixmap::new(60, 60).unwrap();
        img.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
        c.draw_image_rounded(10, 10, &img, 20.0);
        let px = |x: usize, y: usize| c.pm.data()[(y * 80 + x) * 4 + 3];
        assert_eq!(px(11, 11), 0);
        assert_eq!(px(40, 40), 255);
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;

    #[test]
    fn logical_units_become_physical_pixels() {
        let mut c = Canvas::new(200, 200);
        c.set_scale(2.0);
        c.fill_rrect(Rect::new(10.0, 10.0, 20.0, 20.0), 0.0, [255, 0, 0, 255]);
        let a = |c: &Canvas, x: usize, y: usize| c.pm.data()[(y * 200 + x) * 4 + 3];
        assert_eq!(a(&c, 25, 25), 255, "inside the 2x rect (20..60)");
        assert_eq!(a(&c, 15, 15), 0, "before it");
        assert_eq!(a(&c, 65, 65), 0, "after it");
        assert_eq!(c.logical_size(), (100.0, 100.0));
    }

    #[test]
    fn text_measures_in_logical_units_at_any_scale() {
        let mut c = Canvas::new(400, 100);
        let w1 = c.text_width("Hello glass", 14.0, false);
        c.set_scale(2.0);
        let w2 = c.text_width("Hello glass", 14.0, false);
        assert!((w1 - w2).abs() < w1 * 0.04, "{w1} vs {w2}");
        let e = c.ellipsize("A very long title that cannot fit", 14.0, true, 80.0);
        assert!(c.text_width(&e, 14.0, true) <= 80.0 + 0.5, "{e}");
        let before = c.pm.data().iter().filter(|b| **b != 0).count();
        c.text(10.0, 20.0, "Hi", 14.0, false, [255, 255, 255, 255]);
        let after = c.pm.data().iter().filter(|b| **b != 0).count();
        assert!(after > before, "text was drawn");
        // twice the scale, twice the glyph height
        let height = |c: &Canvas| {
            let rows: Vec<usize> = (0..100usize).filter(|y| (0..400usize).any(|x| c.pm.data()[(y * 400 + x) * 4 + 3] != 0)).collect();
            rows.last().unwrap() - rows.first().unwrap()
        };
        let h2 = height(&c);
        let mut d = Canvas::new(400, 100);
        d.text(10.0, 20.0, "Hi", 14.0, false, [255, 255, 255, 255]);
        let h1 = height(&d);
        assert!(h2 as f32 > h1 as f32 * 1.7, "glyphs scale: {h1} -> {h2}");
    }

    #[test]
    fn clips_glass_and_images_follow_the_scale() {
        let mut c = Canvas::new(200, 200);
        c.set_scale(2.0);
        c.push_clip(Rect::new(0.0, 0.0, 20.0, 20.0));
        c.fill_rrect(Rect::new(0.0, 0.0, 100.0, 100.0), 0.0, [0, 255, 0, 255]);
        c.pop_clip();
        let a = |c: &Canvas, x: usize, y: usize| c.pm.data()[(y * 200 + x) * 4 + 3];
        assert_eq!((a(&c, 30, 30), a(&c, 50, 50)), (255, 0), "a 20-unit clip is 40 pixels at 2x");
        // a client image whose pixels are already physical (k = 1) lands at the scaled position, unscaled
        let mut img = Pixmap::new(10, 10).unwrap();
        img.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
        c.draw_image_k(50.0, 50.0, &img, 1.0, 0.0);
        assert_eq!((a(&c, 105, 105), a(&c, 115, 115)), (255, 0), "10 physical pixels at logical (50,50) = physical (100,100)");
        // at k = scale the image is enlarged
        c.draw_image_k(10.0, 10.0, &img, 2.0, 0.0);
        assert_eq!(a(&c, 35, 35), 255, "20 physical pixels from (20,20)");
        let mut g = Canvas::new(300, 300);
        g.set_scale(2.0);
        let t = Tokens::from_settings(&crate::Settings::default());
        g.fill_rrect(Rect::new(0.0, 0.0, 150.0, 150.0), 0.0, [255, 255, 255, 255]);
        g.glass(Rect::new(20.0, 20.0, 60.0, 60.0), 10.0, &t);
        let px = |c: &Canvas, x: usize, y: usize| c.pm.data()[(y * 300 + x) * 4];
        assert!(px(&g, 80, 80) < 250, "glass tinted the middle of the 40..160 px area");
        assert_eq!(px(&g, 20, 20), 255, "and nothing outside it");
    }

    #[test]
    fn arrows_have_a_glyph_even_though_the_text_font_lacks_them() {
        let mut c = Canvas::new(4, 4);
        for ch in ['↑', '↓', '←', '→'] {
            let found = c.font(Face::Regular, ch).lookup_glyph_index(ch) != 0;
            assert!(found || c.fonts.symbols.is_none(), "{ch} would be a missing-glyph box");
        }
    }

    #[test]
    fn the_fast_blit_matches_the_general_path() {
        let mut img = Pixmap::new(60, 40).unwrap();
        for (i, p) in img.data_mut().chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % 60, i / 60);
            let a = if x < 20 { 120u8 } else { 255 };
            let m = |v: usize| ((v % 256) as u32 * a as u32 / 255) as u8;
            p.copy_from_slice(&[m(x * 4), m(y * 6), m(90), a]);
        }
        let draw = |fast: bool| {
            let mut c = Canvas::new(100, 80);
            c.fill_rrect(Rect::new(0.0, 0.0, 100.0, 80.0), 0.0, [20, 60, 30, 255]);
            c.push_clip(Rect::new(10.0, 10.0, 70.0, 50.0));
            // a hair off the pixel grid takes the general path and looks the same
            c.draw_image_k(if fast { 8.0 } else { 8.02 }, 12.0, &img, 1.0, 9.0);
            c.pop_clip();
            c.pm
        };
        let (a, b) = (draw(true), draw(false));
        let mut far = 0;
        for (p, q) in a.data().chunks_exact(4).zip(b.data().chunks_exact(4)) {
            if (0..4).any(|k| (p[k] as i32 - q[k] as i32).abs() > 12) {
                far += 1;
            }
        }
        assert!(far < 30, "{far} pixels differ (only anti-aliased corner pixels may)");
        let px = |m: &Pixmap, x: u32, y: u32| m.pixel(x, y).unwrap();
        assert_eq!(px(&a, 5, 30).green(), 60, "outside the clip");
        assert_eq!(px(&a, 50, 30), px(&b, 50, 30));
    }
}



#[cfg(test)]
mod lettering_tests {
    use super::*;
    #[test]
    fn lettering_changes_size_and_weight_only_while_it_lasts() {
        let mut c = Canvas::new(400, 80);
        let plain = c.text_width("Nacre widgets", 14.0, false);
        let mono = c.text_width_face("Nacre widgets", 14.0, Face::Mono);
        c.begin_lettering("", 1.2, false);
        assert!((c.text_width("Nacre widgets", 14.0, false) - plain * 1.2).abs() < 1.5);
        assert_eq!(c.lettering_scale(), 1.2);
        c.begin_lettering("", 1.0, true);
        assert!(c.text_width("Nacre widgets", 14.0, false) > plain, "bold is wider");
        assert_eq!(c.text_width_face("Nacre widgets", 14.0, Face::Mono), mono, "code keeps its face");
        c.begin_lettering("No Such Family", 1.0, false);
        assert_eq!(c.text_width("Nacre widgets", 14.0, false), plain);
        c.end_lettering();
        assert_eq!((c.text_width("Nacre widgets", 14.0, false), c.lettering_scale()), (plain, 1.0));
    }
}

#[cfg(test)]
mod fill_tests {
    use super::*;
    /// The straight-loop fill gives what the general path fill gives, to within a rounding step, and is much quicker.
    #[test]
    fn a_big_see_through_box_is_filled_as_the_path_fill_would() {
        for (r, rad, col, clip) in [
            (Rect::new(40.0, 30.0, 300.0, 200.0), 14.0, [255, 255, 255, 30], None),
            (Rect::new(40.5, 30.25, 299.3, 200.6), 22.0, [20, 120, 220, 140], None),
            (Rect::new(10.0, 10.0, 360.0, 240.0), 28.0, [250, 90, 40, 70], Some(Rect::new(60.0, 50.0, 200.0, 150.0))),
            (Rect::new(10.0, 10.0, 360.0, 260.0), 12.0, [250, 90, 40, 70], Some(Rect::new(30.0, 20.0, 330.0, 250.0))),
            (Rect::new(30.4, 40.7, 220.0, 48.0), 12.0, [255, 255, 255, 30], None),
            (Rect::new(30.0, 40.0, 100.0, 30.0), 8.0, [10, 10, 10, 200], Some(Rect::new(20.0, 20.0, 300.0, 100.0))),
        ] {
            let mut backdrop = Canvas::new(400, 300);
            for (i, b) in backdrop.pm.data_mut().iter_mut().enumerate() {
                *b = if i % 4 == 3 { 255 } else { (i * 7 % 251) as u8 };
            }
            let (mut fast, mut slow) = (Canvas::new(400, 300), Canvas::new(400, 300));
            fast.pm.data_mut().copy_from_slice(backdrop.pm.data());
            slow.pm.data_mut().copy_from_slice(backdrop.pm.data());
            if let Some(c) = clip {
                // (the last case has rounded ends)
                let rad = if c.w > 320.0 { 26.0 } else { 0.0 };
                fast.push_clip_rounded_p(c, rad);
                slow.push_clip_rounded_p(c, rad);
            }
            assert!(fast.fill_rrect_fast(r, rad, col), "the fast path takes it");
            slow.pm.fill_path(&rrect_path(r, rad), &paint_color(col), FillRule::Winding, slow.xf(), slow.mask.as_ref());
            let worst = fast.pm.data().iter().zip(slow.pm.data()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst <= 2, "{r:?}: differs by {worst}");
        }
    }
    #[test]
    #[ignore]
    fn bench_blend_row() {
        let mut data = vec![77u8; 2400 * 1500 * 4];
        let t = std::time::Instant::now();
        for _ in 0..20 {
            for row in data.chunks_exact_mut(2400 * 4) {
                blend_over(row, [30, 30, 30, 30], 225);
            }
        }
        println!("straight blend of 2400x1500: {:.2} ms", t.elapsed().as_secs_f32() * 50.0);
    }
    #[test]
    #[ignore]
    fn bench_fills() {
        let mut c = Canvas::new(3840, 2160);
        let r = Rect::new(500.0, 300.0, 2400.0, 1500.0);
        c.fill_rrect_p(r, 28.0, [255, 255, 255, 30]);
        let t = std::time::Instant::now();
        for _ in 0..20 {
            c.fill_rrect_p(r, 28.0, [255, 255, 255, 30]);
        }
        println!("translucent 2400x1500: {:.2} ms", t.elapsed().as_secs_f32() * 50.0);
    }
}

