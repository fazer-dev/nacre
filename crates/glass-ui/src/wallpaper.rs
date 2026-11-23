//! Procedural wallpapers: "Silk" (layered flowing ribbons over a soft gradient, with matching light and dark palettes),
//! solid palette colours, and the classic "Aurora" blobs. Everything is generated at the screen size, so it is
//! resolution independent, needs no image assets, and the same pixels feed both the CPU and the GPU renderer.
use tiny_skia::{Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, SpreadMode, Transform};

struct Palette {
    bg: [[u8; 3]; 3],
    glow: [[u8; 3]; 2],
    ribbon: [[u8; 3]; 3],
    /// Ribbon opacity: dark palettes glow, light palettes stay airy.
    strength: f32,
}

fn palette(dark: bool, style: usize) -> Palette {
    let s = style.min(3);
    if dark {
        [
            Palette { bg: [[9, 13, 38], [28, 22, 84], [8, 56, 92]], glow: [[90, 120, 255], [255, 90, 170]], ribbon: [[70, 190, 255], [150, 110, 255], [255, 120, 190]], strength: 0.55 },
            Palette { bg: [[12, 13, 16], [30, 32, 40], [20, 26, 34]], glow: [[120, 140, 170], [90, 100, 125]], ribbon: [[130, 150, 184], [92, 112, 142], [176, 186, 206]], strength: 0.42 },
            Palette { bg: [[2, 2, 4], [9, 6, 20], [3, 10, 16]], glow: [[70, 40, 160], [20, 100, 140]], ribbon: [[110, 70, 230], [40, 150, 200], [190, 90, 200]], strength: 0.45 },
            Palette { bg: [[24, 10, 44], [68, 24, 90], [28, 20, 70]], glow: [[255, 110, 190], [140, 90, 255]], ribbon: [[255, 130, 170], [190, 110, 255], [255, 180, 120]], strength: 0.55 },
        ][s]
        .clone_palette()
    } else {
        [
            Palette { bg: [[208, 228, 255], [238, 244, 255], [255, 236, 226]], glow: [[140, 190, 255], [255, 200, 170]], ribbon: [[110, 170, 255], [170, 150, 255], [255, 170, 190]], strength: 0.5 },
            Palette { bg: [[250, 240, 226], [255, 247, 238], [246, 226, 214]], glow: [[255, 200, 150], [255, 225, 190]], ribbon: [[255, 176, 120], [240, 140, 120], [255, 210, 160]], strength: 0.5 },
            Palette { bg: [[206, 226, 228], [230, 240, 240], [214, 226, 238]], glow: [[140, 200, 200], [170, 190, 230]], ribbon: [[110, 180, 190], [130, 160, 210], [170, 210, 200]], strength: 0.5 },
            Palette { bg: [[252, 224, 236], [250, 238, 246], [232, 226, 250]], glow: [[255, 170, 200], [190, 170, 255]], ribbon: [[255, 140, 180], [200, 150, 255], [255, 190, 170]], strength: 0.5 },
        ][s]
        .clone_palette()
    }
}
impl Palette {
    fn clone_palette(&self) -> Palette {
        Palette { bg: self.bg, glow: self.glow, ribbon: self.ribbon, strength: self.strength }
    }
}

fn col(c: [u8; 3], a: f32) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8)
}

/// Separable box blur on premultiplied RGBA (a few passes approximate a Gaussian).
fn blur(pm: &mut Pixmap, r: usize, passes: usize) {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    if r == 0 || w < 3 || h < 3 {
        return;
    }
    let mut tmp = vec![0u8; w * h * 4];
    for _ in 0..passes {
        for horizontal in [true, false] {
            let (len, lines) = if horizontal { (w, h) } else { (h, w) };
            let src = pm.data().to_vec();
            for l in 0..lines {
                let idx = |i: usize| -> usize { if horizontal { (l * w + i) * 4 } else { (i * w + l) * 4 } };
                for ch in 0..4 {
                    let mut acc: u32 = 0;
                    let win = 2 * r + 1;
                    for k in 0..win {
                        let i = (k as isize - r as isize).clamp(0, len as isize - 1) as usize;
                        acc += src[idx(i) + ch] as u32;
                    }
                    for i in 0..len {
                        tmp[idx(i) + ch] = (acc / win as u32) as u8;
                        let add = (i + r + 1).min(len - 1);
                        let sub = (i as isize - r as isize).max(0) as usize;
                        acc = acc + src[idx(add) + ch] as u32 - src[idx(sub) + ch] as u32;
                    }
                }
            }
            pm.data_mut().copy_from_slice(&tmp);
        }
    }
}

/// One flowing ribbon: a band whose centre line is a sum of two sines.
fn ribbon(pm: &mut Pixmap, w: f32, h: f32, base: f32, amp: f32, freq: f32, phase: f32, thick: f32, tilt: f32, c: [u8; 3], alpha: f32) {
    let n = 90;
    let centre = |t: f32| -> (f32, f32) {
        let x = (-0.15 + 1.3 * t) * w;
        let y = h * (base + tilt * (t - 0.5)) + h * amp * ((t * freq + phase) * std::f32::consts::TAU).sin() + h * amp * 0.45 * ((t * freq * 2.1 + phase * 1.7) * std::f32::consts::TAU).sin();
        (x, y)
    };
    let width = |t: f32| h * thick * (0.55 + 0.45 * ((t * 1.3 + phase) * std::f32::consts::TAU).cos().abs()) * (0.3 + 0.7 * (t * std::f32::consts::PI).sin());
    let mut top = vec![];
    let mut bot = vec![];
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let (x, y) = centre(t);
        let wd = width(t);
        top.push((x, y - wd));
        bot.push((x, y + wd * 0.8));
    }
    let mut pb = PathBuilder::new();
    pb.move_to(top[0].0, top[0].1);
    for p in &top[1..] {
        pb.line_to(p.0, p.1);
    }
    for p in bot.iter().rev() {
        pb.line_to(p.0, p.1);
    }
    pb.close();
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.shader = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(w, 0.0),
        vec![GradientStop::new(0.0, col(c, 0.0)), GradientStop::new(0.25, col(c, alpha)), GradientStop::new(0.7, col(c, alpha * 0.7)), GradientStop::new(1.0, col(c, 0.0))],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    // a soft light edge along the top of the band gives the silk its sheen
    let mut pb = PathBuilder::new();
    pb.move_to(top[0].0, top[0].1);
    for p in &top[1..] {
        pb.line_to(p.0, p.1);
    }
    if let Some(edge) = pb.finish() {
        let mut p2 = Paint::default();
        p2.anti_alias = true;
        p2.shader = LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(w, 0.0),
            vec![GradientStop::new(0.0, col([255, 255, 255], 0.0)), GradientStop::new(0.4, col([255, 255, 255], alpha * 0.35)), GradientStop::new(1.0, col([255, 255, 255], 0.0))],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        let st = tiny_skia::Stroke { width: (h * 0.004).max(1.0), ..Default::default() };
        pm.stroke_path(&edge, &p2, &st, Transform::identity(), None);
    }
}

/// Silk wallpaper at `w`x`h` for a palette. Drawn at 1/3 resolution and upscaled: smooth, and cheap.
pub fn silk(w: u32, h: u32, dark: bool, style: usize) -> Pixmap {
    let pal = palette(dark, style);
    let (sw, sh) = ((w / 3).max(16), (h / 3).max(16));
    let (swf, shf) = (sw as f32, sh as f32);
    let mut small = Pixmap::new(sw, sh).unwrap();
    // base gradient
    let mut p = Paint::default();
    p.shader = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(swf, shf),
        vec![GradientStop::new(0.0, col(pal.bg[0], 1.0)), GradientStop::new(0.55, col(pal.bg[1], 1.0)), GradientStop::new(1.0, col(pal.bg[2], 1.0))],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    small.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, swf, shf).unwrap(), &p, Transform::identity(), None);
    // two broad glows
    for (k, (gx, gy, gr)) in [(0.18, 0.78, 0.62), (0.86, 0.18, 0.55)].into_iter().enumerate() {
        let (cx, cy, rad) = (gx * swf, gy * shf, gr * swf.max(shf));
        if let Some(sh) = RadialGradient::new(Point::from_xy(cx, cy), 0.0, Point::from_xy(cx, cy), rad, vec![GradientStop::new(0.0, col(pal.glow[k], if dark { 0.55 } else { 0.7 })), GradientStop::new(1.0, col(pal.glow[k], 0.0))], SpreadMode::Pad, Transform::identity()) {
            let mut p = Paint::default();
            p.shader = sh;
            small.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, swf, shf).unwrap(), &p, Transform::identity(), None);
        }
    }
    // ribbons on their own layer so they can be softened without touching the base
    let mut rb = Pixmap::new(sw, sh).unwrap();
    let a = pal.strength;
    ribbon(&mut rb, swf, shf, 0.72, 0.07, 0.9, 0.10, 0.20, -0.18, pal.ribbon[0], a);
    ribbon(&mut rb, swf, shf, 0.60, 0.08, 0.8, 0.35, 0.16, -0.22, pal.ribbon[1], a * 0.9);
    ribbon(&mut rb, swf, shf, 0.45, 0.09, 1.1, 0.62, 0.11, -0.12, pal.ribbon[2], a * 0.8);
    ribbon(&mut rb, swf, shf, 0.86, 0.05, 0.7, 0.80, 0.14, -0.10, pal.ribbon[1], a * 0.55);
    blur(&mut rb, (shf * 0.004).max(1.0) as usize, 1);
    small.draw_pixmap(0, 0, rb.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    // vignette keeps the eye on the centre and gives the dark palettes depth
    if let Some(sh) = RadialGradient::new(
        Point::from_xy(swf * 0.5, shf * 0.45),
        swf.min(shf) * 0.35,
        Point::from_xy(swf * 0.5, shf * 0.45),
        swf.max(shf) * 0.78,
        vec![GradientStop::new(0.0, Color::from_rgba8(0, 0, 0, 0)), GradientStop::new(1.0, Color::from_rgba8(0, 0, 0, if dark { 90 } else { 22 }))],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut p = Paint::default();
        p.shader = sh;
        small.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, swf, shf).unwrap(), &p, Transform::identity(), None);
    }
    // upscale with bilinear filtering, then add a whisper of grain so the gradients do not band
    let mut out = Pixmap::new(w, h).unwrap();
    let mut pp = PixmapPaint::default();
    pp.quality = tiny_skia::FilterQuality::Bilinear;
    out.draw_pixmap(0, 0, small.as_ref(), &pp, Transform::from_scale(w as f32 / sw as f32, h as f32 / sh as f32), None);
    let data = out.data_mut();
    let wz = w as usize;
    for (i, px) in data.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % wz) as u32, (i / wz) as u32);
        let mut hsh = x.wrapping_mul(374761393).wrapping_add(y.wrapping_mul(668265263));
        hsh = (hsh ^ (hsh >> 13)).wrapping_mul(1274126177);
        let n = ((hsh >> 24) as i32 % 5) - 2;
        for c in px.iter_mut().take(3) {
            *c = (*c as i32 + n).clamp(0, 255) as u8;
        }
    }
    out
}

/// A flat palette colour with the faintest gradient.
pub fn solid(w: u32, h: u32, dark: bool, style: usize) -> Pixmap {
    let pal = palette(dark, style);
    let mut pm = Pixmap::new(w, h).unwrap();
    let mut p = Paint::default();
    p.shader = LinearGradient::new(Point::from_xy(0.0, 0.0), Point::from_xy(0.0, h as f32), vec![GradientStop::new(0.0, col(pal.bg[1], 1.0)), GradientStop::new(1.0, col(pal.bg[0], 1.0))], SpreadMode::Pad, Transform::identity()).unwrap();
    pm.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, h as f32).unwrap(), &p, Transform::identity(), None);
    pm
}
