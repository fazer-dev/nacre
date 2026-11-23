//! CPU canvas: rounded shapes, glass material (blurred backdrop), shadows, text.
use crate::tokens::{Rgba, Tokens};
use crate::Rect;
use std::collections::HashMap;
use tiny_skia::*;

pub struct Fonts {
    pub regular: fontdue::Font,
    pub medium: fontdue::Font,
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
        Fonts { regular: reg, medium: med }
    }
}

pub struct Canvas {
    pub pm: Pixmap,
    pub fonts: Fonts,
    glyphs: HashMap<(char, u32, bool), (fontdue::Metrics, Vec<u8>)>,
    clip: Vec<(i32, i32, i32, i32)>,
    /// Global text-size multiplier (accessibility setting).
    pub text_scale: f32,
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

impl Canvas {
    pub fn new(w: u32, h: u32) -> Canvas {
        Canvas { pm: Pixmap::new(w, h).unwrap(), fonts: Fonts::load(), glyphs: HashMap::new(), clip: vec![], text_scale: 1.0 }
    }
    pub fn width(&self) -> f32 {
        self.pm.width() as f32
    }
    pub fn height(&self) -> f32 {
        self.pm.height() as f32
    }
    pub fn resize(&mut self, w: u32, h: u32) {
        if w > 0 && h > 0 && (w != self.pm.width() || h != self.pm.height()) {
            self.pm = Pixmap::new(w, h).unwrap();
        }
    }

    pub fn fill_rrect(&mut self, r: Rect, rad: f32, c: Rgba) {
        self.pm.fill_path(&rrect_path(r, rad), &paint_color(c), FillRule::Winding, Transform::identity(), None);
    }
    pub fn stroke_rrect(&mut self, r: Rect, rad: f32, w: f32, c: Rgba) {
        let s = Stroke { width: w, ..Default::default() };
        self.pm.stroke_path(&rrect_path(r, rad), &paint_color(c), &s, Transform::identity(), None);
    }
    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgba) {
        if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
            self.pm.fill_path(&p, &paint_color(c), FillRule::Winding, Transform::identity(), None);
        }
    }
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, c: Rgba) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(p) = pb.finish() {
            let s = Stroke { width: w, line_cap: LineCap::Round, ..Default::default() };
            self.pm.stroke_path(&p, &paint_color(c), &s, Transform::identity(), None);
        }
    }
    pub fn vgradient_rrect(&mut self, r: Rect, rad: f32, top: Rgba, bottom: Rgba) {
        let sh = LinearGradient::new(
            Point::from_xy(r.x, r.y),
            Point::from_xy(r.x, r.bottom()),
            vec![GradientStop::new(0.0, col(top)), GradientStop::new(1.0, col(bottom))],
            SpreadMode::Pad,
            Transform::identity(),
        );
        if let Some(sh) = sh {
            let mut p = Paint::default();
            p.shader = sh;
            p.anti_alias = true;
            self.pm.fill_path(&rrect_path(r, rad), &p, FillRule::Winding, Transform::identity(), None);
        }
    }
    pub fn soft_shadow(&mut self, r: Rect, rad: f32, spread: f32, strength: f32) {
        let layers = 8;
        for i in 0..layers {
            let t = i as f32 / layers as f32;
            let g = r.inset(-spread * (1.0 - t) * 1.0);
            let a = (strength * (0.35 / layers as f32) * 255.0 * (0.4 + t)) as u8;
            self.fill_rrect(Rect::new(g.x, g.y + spread * 0.35, g.w, g.h), rad + spread * (1.0 - t), [0, 0, 0, a.max(1)]);
        }
    }

    /// Blur the pixels currently under `r` and write them back clipped to a rounded rect.
    pub fn blur_backdrop(&mut self, r: Rect, rad: f32, blur: f32) {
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
    pub fn glass(&mut self, r: Rect, rad: f32, t: &Tokens) {
        if t.opaque {
            self.fill_rrect(r, rad, t.opaque_surface);
            self.stroke_rrect(r.inset(0.5), rad, 1.0, [255, 255, 255, 40]);
            return;
        }
        self.blur_backdrop(r, rad, t.blur_radius);
        self.fill_rrect(r, rad, t.glass_tint);
        // sheen: faint white gradient fading downward
        self.vgradient_rrect(r, rad, [255, 255, 255, 34], [255, 255, 255, 0]);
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
    }

    // ---- text ----
    pub fn push_clip(&mut self, r: Rect) {
        let mut c = (r.x.floor() as i32, r.y.floor() as i32, r.right().ceil() as i32, r.bottom().ceil() as i32);
        if let Some(&(a, b, cc, d)) = self.clip.last() {
            c = (c.0.max(a), c.1.max(b), c.2.min(cc), c.3.min(d));
        }
        self.clip.push(c);
    }
    pub fn pop_clip(&mut self) {
        self.clip.pop();
    }
    fn font(&self, medium: bool) -> &fontdue::Font {
        if medium {
            &self.fonts.medium
        } else {
            &self.fonts.regular
        }
    }
    pub fn text_width(&mut self, s: &str, size: f32, medium: bool) -> f32 {
        let size = size * self.text_scale;
        let f = self.font(medium);
        s.chars().map(|c| f.metrics(c, size).advance_width).sum()
    }
    /// Draw text with its baseline at `y`. Returns advance width.
    pub fn text(&mut self, x: f32, y: f32, s: &str, size: f32, medium: bool, c: Rgba) -> f32 {
        let size = size * self.text_scale;
        let mut pen = x;
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let (cx0, cy0, cx1, cy1) = self.clip.last().copied().unwrap_or((0, 0, w, h));
        let key_size = size.to_bits();
        for ch in s.chars() {
            let key = (ch, key_size, medium);
            if !self.glyphs.contains_key(&key) {
                let g = self.font(medium).rasterize(ch, size);
                self.glyphs.insert(key, g);
            }
            let (m, bmp) = &self.glyphs[&key];
            let gx = (pen + m.xmin as f32).round() as i32;
            let gy = (y - m.height as f32 - m.ymin as f32).round() as i32;
            let data = self.pm.data_mut();
            for row in 0..m.height as i32 {
                let py = gy + row;
                if py < cy0.max(0) || py >= cy1.min(h) {
                    continue;
                }
                for colm in 0..m.width as i32 {
                    let px = gx + colm;
                    if px < cx0.max(0) || px >= cx1.min(w) {
                        continue;
                    }
                    let cov = bmp[(row as usize) * m.width + colm as usize] as u32;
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
            pen += m.advance_width;
        }
        pen - x
    }
    pub fn save_png(&self, path: &std::path::Path) -> Result<(), String> {
        self.pm.save_png(path).map_err(|e| e.to_string())
    }
}

/// Separable box blur on premultiplied RGBA8, `passes` iterations (approximates a gaussian).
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
