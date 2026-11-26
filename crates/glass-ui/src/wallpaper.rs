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

/// Silk wallpaper at `w`x`h` for a palette. The gradients are drawn at a third of the resolution, the ribbons at half and
/// softened; both are upscaled bicubically: smooth, and cheap.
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
    // upscale smoothly
    let mut out = Pixmap::new(w, h).unwrap();
    let mut pp = PixmapPaint::default();
    pp.quality = tiny_skia::FilterQuality::Bicubic;
    out.draw_pixmap(0, 0, small.as_ref(), &pp, Transform::from_scale(w as f32 / sw as f32, h as f32 / sh as f32), None);
    // The ribbons have edges: drawn at half resolution (not a third) and softened over a few pixels, so no stair steps
    // survive the final upscale. Their own layer keeps the base untouched.
    let (rw, rh) = ((w / 2).max(16), (h / 2).max(16));
    let (rwf, rhf) = (rw as f32, rh as f32);
    let mut rb = Pixmap::new(rw, rh).unwrap();
    let a = pal.strength;
    ribbon(&mut rb, rwf, rhf, 0.72, 0.07, 0.9, 0.10, 0.20, -0.18, pal.ribbon[0], a);
    ribbon(&mut rb, rwf, rhf, 0.60, 0.08, 0.8, 0.35, 0.16, -0.22, pal.ribbon[1], a * 0.9);
    ribbon(&mut rb, rwf, rhf, 0.45, 0.09, 1.1, 0.62, 0.11, -0.12, pal.ribbon[2], a * 0.8);
    ribbon(&mut rb, rwf, rhf, 0.86, 0.05, 0.7, 0.80, 0.14, -0.10, pal.ribbon[1], a * 0.55);
    blur(&mut rb, (rhf * 0.0045).max(1.5).round() as usize, 3);
    out.draw_pixmap(0, 0, rb.as_ref(), &pp, Transform::from_scale(w as f32 / rw as f32, h as f32 / rh as f32), None);
    let (wf, hf) = (w as f32, h as f32);
    // vignette keeps the eye on the centre and gives the dark palettes depth
    if let Some(sh) = RadialGradient::new(
        Point::from_xy(wf * 0.5, hf * 0.45),
        wf.min(hf) * 0.35,
        Point::from_xy(wf * 0.5, hf * 0.45),
        wf.max(hf) * 0.78,
        vec![GradientStop::new(0.0, Color::from_rgba8(0, 0, 0, 0)), GradientStop::new(1.0, Color::from_rgba8(0, 0, 0, if dark { 90 } else { 22 }))],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut p = Paint::default();
        p.shader = sh;
        out.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, wf, hf).unwrap(), &p, Transform::identity(), None);
    }
    // a whisper of grain so the gradients do not band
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

// ---------------------------------------------------------------------- the picture pack
/// Built-in wallpaper pictures: silky waves in every colour family plus three grays, made to sit under frosted glass.
pub const PICTURES: [(&str, &[u8]); 16] = [
    ("Red", include_bytes!("../assets/wallpapers/00-red.jpg")),
    ("Orange", include_bytes!("../assets/wallpapers/01-orange.jpg")),
    ("Amber", include_bytes!("../assets/wallpapers/02-amber.jpg")),
    ("Yellow", include_bytes!("../assets/wallpapers/03-yellow.jpg")),
    ("Lime", include_bytes!("../assets/wallpapers/04-lime.jpg")),
    ("Green", include_bytes!("../assets/wallpapers/05-green.jpg")),
    ("Teal", include_bytes!("../assets/wallpapers/06-teal.jpg")),
    ("Cyan", include_bytes!("../assets/wallpapers/07-cyan.jpg")),
    ("Blue", include_bytes!("../assets/wallpapers/08-blue.jpg")),
    ("Indigo", include_bytes!("../assets/wallpapers/09-indigo.jpg")),
    ("Violet", include_bytes!("../assets/wallpapers/10-violet.jpg")),
    ("Magenta", include_bytes!("../assets/wallpapers/11-magenta.jpg")),
    ("Pink", include_bytes!("../assets/wallpapers/12-pink.jpg")),
    ("Silver", include_bytes!("../assets/wallpapers/13-silver.jpg")),
    ("Graphite", include_bytes!("../assets/wallpapers/14-graphite.jpg")),
    ("Charcoal", include_bytes!("../assets/wallpapers/15-charcoal.jpg")),
];

fn decode_picture(i: usize) -> Option<Pixmap> {
    let (_, bytes) = PICTURES.get(i)?;
    let mut d = jpeg_decoder::Decoder::new(*bytes);
    let px = d.decode().ok()?;
    let info = d.info()?;
    let (w, h) = (info.width as u32, info.height as u32);
    let mut pm = Pixmap::new(w, h)?;
    let out = pm.data_mut();
    match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            for (o, p) in out.chunks_exact_mut(4).zip(px.chunks_exact(3)) {
                o.copy_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        jpeg_decoder::PixelFormat::L8 => {
            for (o, p) in out.chunks_exact_mut(4).zip(px.iter()) {
                o.copy_from_slice(&[*p, *p, *p, 255]);
            }
        }
        _ => return None,
    }
    Some(pm)
}

/// Picture `i` scaled to cover a `w` x `h` screen (centred, smooth).
pub fn picture(w: u32, h: u32, i: usize) -> Pixmap {
    let Some(src) = decode_picture(i) else { return solid(w.max(1), h.max(1), true, 0) };
    render_crop(&src, w, h, Crop::default())
}

/// A small preview (cover-fitted to `tw` x `th`).
pub fn thumbnail(i: usize, tw: u32, th: u32) -> Pixmap {
    picture(tw, th, i)
}

#[cfg(test)]
mod picture_tests {
    use super::*;

    #[test]
    fn every_picture_decodes_and_covers_any_screen_shape() {
        for i in 0..PICTURES.len() {
            for (w, h) in [(1920u32, 1080u32), (800, 1280), (3440, 1440)] {
                let pm = picture(w, h, i);
                assert_eq!((pm.width(), pm.height()), (w, h));
                // fully opaque and not flat
                let d = pm.data();
                assert!(d.chunks_exact(4).all(|p| p[3] == 255), "{} has transparent pixels", PICTURES[i].0);
                let (mn, mx) = d.chunks_exact(4).fold((255u8, 0u8), |(a, b), p| (a.min(p[0]), b.max(p[0])));
                assert!(mx - mn > 20, "{} looks flat", PICTURES[i].0);
            }
        }
    }
    #[test]
    fn the_colours_are_what_their_names_say() {
        let avg = |i: usize| {
            let pm = thumbnail(i, 64, 36);
            let n = (pm.width() * pm.height()) as f32;
            let s = pm.data().chunks_exact(4).fold([0f32; 3], |a, p| [a[0] + p[0] as f32, a[1] + p[1] as f32, a[2] + p[2] as f32]);
            [s[0] / n, s[1] / n, s[2] / n]
        };
        let name = |n: &str| PICTURES.iter().position(|p| p.0 == n).unwrap();
        let red = avg(name("Red"));
        assert!(red[0] > red[1] + 40.0 && red[0] > red[2] + 40.0, "{red:?}");
        let blue = avg(name("Blue"));
        assert!(blue[2] > blue[0] + 40.0, "{blue:?}");
        let green = avg(name("Green"));
        assert!(green[1] > green[0] && green[1] > green[2], "{green:?}");
        for g in ["Silver", "Graphite", "Charcoal"] {
            let a = avg(name(g));
            assert!((a[0] - a[1]).abs() < 8.0 && (a[1] - a[2]).abs() < 8.0, "{g} is not neutral: {a:?}");
        }
        assert!(avg(name("Silver"))[0] > avg(name("Graphite"))[0] && avg(name("Graphite"))[0] > avg(name("Charcoal"))[0]);
    }
}

// ---------------------------------------------------------------------- cropping
use serde::{Deserialize, Serialize};

/// Which part of a picture is shown. `cx`, `cy`: the centre of the view in picture space (0..1); `zoom` >= 1: 1 is the whole
/// picture as far as the screen's shape allows ("cover"), larger zooms in. It does not depend on the screen's shape, so one
/// crop works on any display.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub cx: f32,
    pub cy: f32,
    pub zoom: f32,
}
impl Default for Crop {
    fn default() -> Crop {
        Crop { cx: 0.5, cy: 0.5, zoom: 1.0 }
    }
}
impl Crop {
    pub fn clamped(self) -> Crop {
        Crop { cx: self.cx.clamp(0.0, 1.0), cy: self.cy.clamp(0.0, 1.0), zoom: self.zoom.clamp(1.0, 8.0) }
    }
}

/// The window (x, y, w, h in source pixels) of an `iw` x `ih` picture that a screen of this `aspect` (w / h) shows.
pub fn crop_rect(iw: f32, ih: f32, aspect: f32, c: Crop) -> (f32, f32, f32, f32) {
    let c = c.clamped();
    let (cw, ch) = if iw / ih > aspect { (ih * aspect, ih) } else { (iw, iw / aspect) };
    let (w, h) = (cw / c.zoom, ch / c.zoom);
    let x = (c.cx * iw - w / 2.0).clamp(0.0, (iw - w).max(0.0));
    let y = (c.cy * ih - h / 2.0).clamp(0.0, (ih - h).max(0.0));
    (x, y, w, h)
}

/// `src` cropped and scaled to exactly `w` x `h` (smooth).
pub fn render_crop(src: &Pixmap, w: u32, h: u32, crop: Crop) -> Pixmap {
    let (w, h) = (w.max(1), h.max(1));
    let (x, y, cw, ch) = crop_rect(src.width() as f32, src.height() as f32, w as f32 / h as f32, crop);
    let s = w as f32 / cw;
    if s < 0.999 {
        // shrinking: every source pixel must count, or fine detail turns into hard, jagged edges
        return area_shrink(src, (x, y, cw, ch), w, h);
    }
    let mut out = Pixmap::new(w, h).unwrap();
    let mut paint = PixmapPaint::default();
    paint.quality = tiny_skia::FilterQuality::Bicubic;
    out.draw_pixmap(0, 0, src.as_ref(), &paint, Transform::from_row(s, 0.0, 0.0, s, -x * s, -y * s), None);
    out
}

/// The window `(x, y, cw, ch)` of `src` shrunk to `w` x `h` by averaging the area each new pixel covers.
fn area_shrink(src: &Pixmap, (x, y, cw, ch): (f32, f32, f32, f32), w: u32, h: u32) -> Pixmap {
    // for each destination index: the source indices it covers and their weights
    fn spans(from: f32, len: f32, n: u32, max: u32) -> Vec<(usize, Vec<f32>)> {
        let step = len / n as f32;
        (0..n)
            .map(|i| {
                let a = (from + i as f32 * step).max(0.0);
                let b = (a + step).min(max as f32);
                let first = (a.floor() as usize).min(max as usize - 1);
                let last = ((b.ceil() as usize).max(first + 1)).min(max as usize);
                let mut weights: Vec<f32> = (first..last).map(|p| (b.min(p as f32 + 1.0) - a.max(p as f32)).max(0.0)).collect();
                let sum: f32 = weights.iter().sum();
                if sum > 0.0 {
                    weights.iter_mut().for_each(|v| *v /= sum);
                } else {
                    weights = vec![1.0];
                }
                (first, weights)
            })
            .collect()
    }
    let (sw, sh) = (src.width(), src.height());
    let cols = spans(x, cw, w, sw);
    let rows = spans(y, ch, h, sh);
    let y0 = rows.first().map(|r| r.0).unwrap_or(0);
    let y1 = rows.last().map(|r| r.0 + r.1.len()).unwrap_or(1);
    let data = src.data();
    // horizontal pass over the rows that are needed
    let mut mid = vec![0f32; (y1 - y0) * w as usize * 4];
    for (my, sy) in (y0..y1).enumerate() {
        let row = &data[sy * sw as usize * 4..(sy + 1) * sw as usize * 4];
        let out = &mut mid[my * w as usize * 4..(my + 1) * w as usize * 4];
        for (dx, (first, weights)) in cols.iter().enumerate() {
            let mut acc = [0f32; 4];
            for (k, wt) in weights.iter().enumerate() {
                let p = &row[(first + k) * 4..(first + k) * 4 + 4];
                for c in 0..4 {
                    acc[c] += p[c] as f32 * wt;
                }
            }
            out[dx * 4..dx * 4 + 4].copy_from_slice(&acc);
        }
    }
    let mut dst = Pixmap::new(w, h).unwrap();
    let d = dst.data_mut();
    let stride = w as usize * 4;
    let mut acc = vec![0f32; stride];
    for (dy, (first, weights)) in rows.iter().enumerate() {
        acc.iter_mut().for_each(|v| *v = 0.0);
        for (k, wt) in weights.iter().enumerate() {
            let line = &mid[(first + k - y0) * stride..(first + k - y0 + 1) * stride];
            for (a, v) in acc.iter_mut().zip(line) {
                *a += v * wt;
            }
        }
        for (o, a) in d[dy * stride..(dy + 1) * stride].iter_mut().zip(&acc) {
            *o = (a + 0.5) as u8;
        }
    }
    dst
}

/// The automatic crop for a screen of this shape: when the picture has to be trimmed, keep the busiest part (most detail)
/// rather than just the middle. Pictures that already fit are left whole.
pub fn auto_crop(src: &Pixmap, aspect: f32) -> Crop {
    let (iw, ih) = (src.width() as f32, src.height() as f32);
    let ia = iw / ih;
    if (ia - aspect).abs() < 0.02 {
        return Crop::default();
    }
    // a small grey copy to measure detail on
    let sw = 96u32;
    let sh = ((ih / iw * sw as f32).round() as u32).max(8);
    let Some(mut small) = Pixmap::new(sw, sh) else { return Crop::default() };
    let mut paint = PixmapPaint::default();
    paint.quality = tiny_skia::FilterQuality::Bilinear;
    small.draw_pixmap(0, 0, src.as_ref(), &paint, Transform::from_scale(sw as f32 / iw, sh as f32 / ih), None);
    let d = small.data();
    let lum = |x: u32, y: u32| {
        let i = ((y * sw + x) * 4) as usize;
        0.299 * d[i] as f32 + 0.587 * d[i + 1] as f32 + 0.114 * d[i + 2] as f32
    };
    // detail along each column / row = how much the picture changes there
    let mut col = vec![0f32; sw as usize];
    let mut row = vec![0f32; sh as usize];
    for y in 0..sh - 1 {
        for x in 0..sw - 1 {
            let e = (lum(x + 1, y) - lum(x, y)).abs() + (lum(x, y + 1) - lum(x, y)).abs();
            col[x as usize] += e;
            row[y as usize] += e;
        }
    }
    let best = |v: &[f32], win: usize| -> f32 {
        // the window start with the most detail, with a mild pull toward the middle so nothing hugs the very edge
        let n = v.len();
        let win = win.clamp(1, n);
        let mid = (n - win) as f32 / 2.0;
        let total: f32 = v.iter().sum::<f32>().max(1.0);
        let (mut bi, mut bs) = (0usize, f32::MIN);
        for i in 0..=(n - win) {
            let s: f32 = v[i..i + win].iter().sum::<f32>() / total - 0.15 * ((i as f32 - mid).abs() / (mid.max(1.0)));
            if s > bs {
                bs = s;
                bi = i;
            }
        }
        (bi as f32 + win as f32 / 2.0) / n as f32
    };
    if ia > aspect {
        // too wide: trim the sides
        let win = ((sh as f32 * aspect).round() as usize).min(sw as usize);
        Crop { cx: best(&col, win), cy: 0.5, zoom: 1.0 }
    } else {
        // too tall: trim top and bottom
        let win = ((sw as f32 / aspect).round() as usize).min(sh as usize);
        Crop { cx: 0.5, cy: best(&row, win), zoom: 1.0 }
    }
}

#[cfg(test)]
mod crop_tests {
    use super::*;

    #[test]
    fn the_crop_window_has_the_screens_shape_and_stays_inside_the_picture() {
        let (iw, ih) = (3840.0, 2160.0);
        for (aspect, zoom) in [(16.0 / 9.0, 1.0), (21.0 / 9.0, 1.0), (9.0 / 16.0, 1.0), (4.0 / 3.0, 2.0), (16.0 / 10.0, 8.0)] {
            for (cx, cy) in [(0.5, 0.5), (0.0, 0.0), (1.0, 1.0), (0.9, 0.1)] {
                let (x, y, w, h) = crop_rect(iw, ih, aspect, Crop { cx, cy, zoom });
                assert!((w / h - aspect).abs() < 0.01, "shape {aspect}: {w}x{h}");
                assert!(x >= -0.01 && y >= -0.01 && x + w <= iw + 0.01 && y + h <= ih + 0.01, "inside: {x},{y} {w}x{h}");
            }
        }
        let (_, _, w, h) = crop_rect(iw, ih, 16.0 / 9.0, Crop::default());
        assert_eq!((w, h), (3840.0, 2160.0), "a 16:9 screen shows all of a 16:9 picture");
        let (_, _, w1, _) = crop_rect(iw, ih, 16.0 / 9.0, Crop { zoom: 2.0, ..Default::default() });
        assert_eq!(w1, 1920.0, "zoom 2 shows half the width");
    }
    /// Writes the silk wallpapers to GLASS_SHOTS for a look (does nothing without it).
    #[test]
    fn silk_snapshots() {
        let Ok(dir) = std::env::var("GLASS_SHOTS") else { return };
        for (dark, style) in [(true, 0), (false, 0), (true, 3)] {
            crate::wallpaper::silk(1920, 1080, dark, style).save_png(format!("{dir}/silk-{dark}-{style}.png")).unwrap();
        }
    }
    #[test]
    fn shrinking_averages_instead_of_skipping_pixels() {
        // one-pixel stripes: point sampling gives hard black/white edges, area averaging gives mid grey
        let mut src = Pixmap::new(900, 600).unwrap();
        for (i, p) in src.data_mut().chunks_exact_mut(4).enumerate() {
            let v = if (i % 900) % 2 == 0 { 255 } else { 0 };
            p.copy_from_slice(&[v, v, v, 255]);
        }
        let out = render_crop(&src, 300, 200, Crop::default());
        for p in out.data().chunks_exact(4) {
            assert!(p[0] > 70 && p[0] < 185 && p[3] == 255, "{p:?}");
        }
        // an even, whole-number shrink of a flat colour stays that colour
        let mut flat = Pixmap::new(640, 360).unwrap();
        flat.data_mut().chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[10, 200, 90, 255]));
        assert!(render_crop(&flat, 213, 120, Crop::default()).data().chunks_exact(4).all(|p| p == [10, 200, 90, 255]));
    }
    #[test]
    fn rendering_hits_the_requested_size_and_zoom_shows_the_chosen_spot() {
        // left half red, right half blue
        let mut src = Pixmap::new(400, 200).unwrap();
        for (i, p) in src.data_mut().chunks_exact_mut(4).enumerate() {
            let x = i % 400;
            p.copy_from_slice(if x < 200 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
        }
        let whole = render_crop(&src, 160, 90, Crop::default());
        assert_eq!((whole.width(), whole.height()), (160, 90));
        let right = render_crop(&src, 160, 90, Crop { cx: 0.9, cy: 0.5, zoom: 4.0 });
        let px = |p: &Pixmap| { let d = p.data(); [d[(45 * 160 + 80) * 4], d[(45 * 160 + 80) * 4 + 2]] };
        assert!(px(&right)[1] > 200 && px(&right)[0] < 30, "zoomed into the blue half");
        let left = render_crop(&src, 160, 90, Crop { cx: 0.1, cy: 0.5, zoom: 4.0 });
        assert!(px(&left)[0] > 200, "zoomed into the red half");
    }
    #[test]
    fn auto_crop_keeps_the_busy_part_when_the_picture_must_be_trimmed() {
        // a 16:9 picture that is flat on the left and detailed on the right, shown on a portrait screen
        let mut src = Pixmap::new(640, 360).unwrap();
        for (i, p) in src.data_mut().chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % 640, i / 640);
            let v = if x > 380 { if (x / 6 + y / 6) % 2 == 0 { 255 } else { 0 } } else { 120 };
            p.copy_from_slice(&[v, v, v, 255]);
        }
        let c = auto_crop(&src, 9.0 / 16.0);
        assert!(c.cx > 0.62 && c.cy == 0.5 && c.zoom == 1.0, "{c:?}");
        // a flat picture is simply centred, and one that already fits is left whole
        let flat = Pixmap::new(640, 360).unwrap();
        assert!((auto_crop(&flat, 21.0 / 9.0).cy - 0.5).abs() < 0.1);
        assert_eq!(auto_crop(&src, 16.0 / 9.0), Crop::default());
    }
}
