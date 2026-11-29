//! Generated wallpapers: families of designs in many palettes, computed for the exact screen they are shown on (every
//! shape and resolution, nothing stored). A wallpaper is named by its id, "art/<family>/<palette>".
//!
//! Each design is a function from a point to a colour. Points are `(x, y)` with `y` from 0 (top) to 1 (bottom) and `x`
//! from 0 to the aspect ratio. Rows are computed on all processor cores.
use tiny_skia::Pixmap;

type Rgb = [f32; 3];

const fn hex(v: u32) -> Rgb {
    [((v >> 16) & 255) as f32 / 255.0, ((v >> 8) & 255) as f32 / 255.0, (v & 255) as f32 / 255.0]
}
/// A palette: the backdrop from deep to soft, four colours for the shapes, and a light.
pub struct Palette {
    pub name: &'static str,
    deep: Rgb,
    soft: Rgb,
    ink: [Rgb; 4],
    light: Rgb,
    pub dark: bool,
}
macro_rules! palettes {
    ($($name:literal, $dark:literal, $deep:literal, $soft:literal, [$a:literal, $b:literal, $c:literal, $d:literal], $light:literal;)*) => {
        &[$(Palette { name: $name, dark: $dark, deep: hex($deep), soft: hex($soft), ink: [hex($a), hex($b), hex($c), hex($d)], light: hex($light) }),*]
    };
}
pub static PALETTES: &[Palette] = palettes![
    "First Light", true, 0x0b1030, 0x35216b, [0x2c3a9e, 0x7b3fc4, 0xf0628c, 0xffb25c], 0xffe3c2;
    "Ocean", true, 0x021526, 0x063b5c, [0x03506f, 0x0a8a9e, 0x2fd0c0, 0x9ff3d8], 0xd9fff4;
    "Lagoon", false, 0xbdeef0, 0xeafbf6, [0x1fa7b8, 0x39cdb7, 0x8fe3b0, 0xf6f1a8], 0xffffff;
    "Ember", true, 0x14060a, 0x4a0d16, [0x7a1020, 0xc8321f, 0xff7a1a, 0xffc94d], 0xfff0c9;
    "Rose", false, 0xf8d3dc, 0xfff1ee, [0xd4547c, 0xf0849a, 0xf9b29b, 0xfbd9b4], 0xffffff;
    "Orchid", true, 0x1a0730, 0x4b1470, [0x6d1fa8, 0xb43fd0, 0xff6fcf, 0xffc2e6], 0xffe9f7;
    "Glacier", false, 0xbcd4ef, 0xf1f7ff, [0x3f6fb5, 0x6c9fe0, 0x9fc9f2, 0xd7ecfb], 0xffffff;
    "Forest", true, 0x04140f, 0x0f3b2c, [0x14503a, 0x2c7d55, 0x6fb578, 0xd3e39a], 0xf2f8cf;
    "Meadow", false, 0xd7efc4, 0xfbfbe6, [0x3f9b54, 0x7fc45a, 0xc3de5c, 0xf7d95b], 0xffffff;
    "Dusk", true, 0x171335, 0x6a3d7a, [0x3a2f6b, 0x8d4b86, 0xe07a7a, 0xf8c08a], 0xffe6cc;
    "Midnight", true, 0x01030c, 0x0a1440, [0x0f1f5c, 0x24409c, 0x4c78e0, 0x9db7ff], 0xdfe8ff;
    "Sand", false, 0xe9d5b5, 0xfbf3e2, [0xa8643a, 0xcb8a55, 0xe0b27a, 0xf0d3a4], 0xfffaf0;
    "Peach", false, 0xffd9c2, 0xfff4ea, [0xf0755a, 0xff9d6c, 0xffc48a, 0xffe3ad], 0xffffff;
    "Cherry", true, 0x1b0312, 0x5e0b3a, [0x8c0f4f, 0xd11d63, 0xff5d7e, 0xffa8a0], 0xffdcd6;
    "Lilac", false, 0xd9d2f4, 0xf7f3ff, [0x6f5fc4, 0x9a85e0, 0xc3acf0, 0xf2c6e6], 0xffffff;
    "Mint", false, 0xcdeee2, 0xf3fffa, [0x2f9e8a, 0x55c2a6, 0x93dcc0, 0xcdf0cf], 0xffffff;
    "Graphite", true, 0x0c0d10, 0x2a2d35, [0x33363f, 0x50545f, 0x7d828e, 0xb9bec8], 0xeef1f6;
    "Gold", true, 0x120d04, 0x3d2a0a, [0x6b4a10, 0xa8761c, 0xe0ad3c, 0xf8dc8a], 0xfff4d0;
    "Berry", true, 0x100622, 0x33124f, [0x3d1c78, 0x7a2f9e, 0xc23f88, 0xf4747a], 0xffd0c4;
    "Coral Reef", false, 0xffe0d0, 0xe8fbf8, [0xff6f61, 0xff9a76, 0x4fc7c0, 0x2b8fb3], 0xffffff;
    "Sky", false, 0x8fc4f5, 0xeaf6ff, [0x2f78d0, 0x5aa6ee, 0xa6d4fb, 0xffd9b0], 0xffffff;
    "Northern", true, 0x020a16, 0x072a34, [0x0b4a4f, 0x12987a, 0x49e39a, 0xb48cff], 0xe4fff1;
    "Sunset", true, 0x23104a, 0xb5456e, [0x4a2276, 0xa8326f, 0xf26a4f, 0xffbd4a], 0xffecc0;
    "Pearl", false, 0xdfe3ea, 0xfbfcfe, [0x9aa7c4, 0xbcc3dc, 0xdcc9dd, 0xf3dccb], 0xffffff;
];

// ------------------------------------------------------------------ small mathematics
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
fn add(a: Rgb, b: Rgb, k: f32) -> Rgb {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}
fn screen(a: Rgb, b: Rgb, k: f32) -> Rgb {
    let s = |x: f32, y: f32| 1.0 - (1.0 - x.min(1.0)) * (1.0 - (y * k).clamp(0.0, 1.0));
    [s(a[0], b[0]), s(a[1], b[1]), s(a[2], b[2])]
}
fn scale(a: Rgb, k: f32) -> Rgb {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// A colour along the four inks, `t` from 0 to 1.
fn ramp(p: &Palette, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0) * 3.0;
    let i = (t as usize).min(2);
    mix(p.ink[i], p.ink[i + 1], t - i as f32)
}
fn hash(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8DA6_B343) ^ (y as u32).wrapping_mul(0xD816_3841) ^ s.wrapping_mul(0xCB1A_B31F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_215.0
}
/// Smooth noise from 0 to 1.
fn noise(x: f32, y: f32, s: u32) -> f32 {
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - xi as f32, y - yi as f32);
    let q = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (q(fx), q(fy));
    let a = hash(xi, yi, s) + (hash(xi + 1, yi, s) - hash(xi, yi, s)) * u;
    let b = hash(xi, yi + 1, s) + (hash(xi + 1, yi + 1, s) - hash(xi, yi + 1, s)) * u;
    a + (b - a) * v
}
fn fbm(x: f32, y: f32, s: u32, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut x, mut y, mut norm) = (0.0, 0.5, x, y, 0.0);
    for i in 0..octaves {
        sum += amp * noise(x, y, s.wrapping_add(i));
        norm += amp;
        (x, y) = (x * 1.62 - y * 1.17 + 3.1, x * 1.17 + y * 1.62 + 7.7);
        amp *= 0.5;
    }
    sum / norm
}
/// A repeatable stream of numbers from 0 to 1.
struct Dice(u32);
impl Dice {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / 16_777_215.0
    }
    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}
fn stars(x: f32, y: f32, seed: u32, many: f32) -> f32 {
    let cell = 0.014;
    let (cx, cy) = ((x / cell).floor() as i32, (y / cell).floor() as i32);
    if hash(cx, cy, seed ^ 77) > many {
        return 0.0;
    }
    let (px, py) = ((cx as f32 + 0.15 + 0.7 * hash(cx, cy, seed ^ 1)) * cell, (cy as f32 + 0.15 + 0.7 * hash(cx, cy, seed ^ 2)) * cell);
    let d = ((x - px).powi(2) + (y - py).powi(2)).sqrt();
    let size = 0.0006 + 0.0011 * hash(cx, cy, seed ^ 3).powi(3);
    (1.0 - d / size).max(0.0).powf(1.5) * (0.4 + 0.6 * hash(cx, cy, seed ^ 4))
}

// ------------------------------------------------------------------ the families
/// What a family needs that is the same for every point.
struct Scene<'a> {
    p: &'a Palette,
    seed: u32,
    aspect: f32,
    /// One screen pixel, for smooth edges.
    px: f32,
    n: [f32; 64],
}

/// Great sheets of light sweeping across the screen: the release picture's family.
fn tide(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let u = x / s.aspect;
    let mut c = mix(p.deep, p.soft, smooth(0.0, 1.1, u * 0.55 + (1.0 - y) * 0.5));
    c = screen(c, p.ink[2], 0.35 * (-((u - 0.78).powi(2) * 5.0 + (y - 0.18).powi(2) * 9.0)).exp());
    // back to front, each sheet a long curve with a lit crest and a shadow cast on what lies behind
    for i in 0..6 {
        let f = i as f32 / 5.0;
        let (a1, a2, ph1, ph2) = (s.n[i], s.n[i + 8], s.n[i + 16], s.n[i + 24]);
        let base = 0.22 + 0.135 * i as f32 + 0.07 * (a1 - 0.5);
        let tilt = -0.46 + 0.16 * f + 0.2 * (a2 - 0.5);
        let crest = base + tilt * (u - 0.5) + (0.09 + 0.07 * a1) * ((u * (1.0 + 0.9 * a2) + ph1) * std::f32::consts::TAU * 0.72).sin() + 0.035 * ((u * 2.3 + ph2) * std::f32::consts::TAU).sin();
        let d = y - crest;
        if d < 0.0 {
            let shadow = (d / 0.05).exp();
            c = scale(c, 1.0 - 0.34 * shadow * (0.4 + 0.6 * f));
            continue;
        }
        let along = (u * 0.75 + f * 0.55 + 0.22 * ((d * 2.2 + ph2) * 3.0).sin()).clamp(0.0, 1.0);
        let body = ramp(p, (f * 0.62 + along * 0.48 - 0.08).clamp(0.0, 1.0));
        // deeper into the sheet it falls into shade, then catches light again along a fold
        let depth = smooth(0.0, 0.34, d);
        let mut sheet = mix(screen(body, p.light, 0.16 * (1.0 - along)), mix(body, p.deep, 0.62), depth * 0.85);
        let fold = (-((d - 0.1 - 0.05 * (u * 5.0 + ph1 * 6.0).sin()) / 0.035).powi(2)).exp();
        sheet = screen(sheet, p.ink[3], 0.17 * fold * (0.3 + 0.7 * along));
        // the crest itself
        let rim = (-d / 0.006).exp() * 0.75 + (-d / 0.04).exp() * 0.34;
        sheet = screen(sheet, p.light, rim * smooth(-0.1, 0.8, along + 0.25 * (u * 3.0 + ph2).sin()));
        c = mix(c, sheet, smooth(0.0, s.px * 1.6, d));
    }
    c
}
/// A great flower of translucent petals opening from below.
fn bloom(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let (cx, cy) = (s.aspect * (0.5 + 0.2 * (s.n[0] - 0.5)), 1.06);
    let mut c = mix(p.deep, p.soft, smooth(0.0, 1.0, 1.0 - ((x - cx).hypot(y - cy) - 0.25) * 0.8));
    let (dx, dy) = (x - cx, y - cy);
    let r = dx.hypot(dy);
    let a = dy.atan2(dx);
    for ring in 0..4 {
        let size = 1.12 - ring as f32 * 0.22;
        let count = 9 - ring;
        for k in 0..=count {
            let h = s.n[(ring * 11 + k) % 64];
            let at = -std::f32::consts::PI * (k as f32 + 0.5 * (ring % 2) as f32) / count as f32 + (h - 0.5) * 0.12;
            let mut da = a - at;
            da = (da + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            let wide = std::f32::consts::PI / count as f32 * 1.35;
            if da.abs() >= wide {
                continue;
            }
            let t = da / wide;
            let edge = size * (0.86 + 0.28 * h) * (1.0 - t * t).powf(0.42) * (1.0 + 0.05 * (t * 5.0 + h * 9.0).sin());
            let inside = smooth(0.0, s.px * 2.0, edge - r);
            if inside <= 0.0 {
                // each petal casts a faint shade just outside itself
                c = scale(c, 1.0 - 0.16 * (-(r - edge) / 0.03).exp() * (1.0 - t * t));
                continue;
            }
            let tip = (r / edge.max(0.01)).clamp(0.0, 1.0);
            let mut petal = ramp(p, (0.95 - tip * 0.55 - ring as f32 * 0.04 + 0.2 * (h - 0.5)).clamp(0.0, 1.0));
            petal = mix(petal, p.deep, 0.35 * smooth(0.45, 0.0, tip));
            petal = screen(petal, p.light, 0.55 * (-(edge - r) / 0.018).exp() + 0.18 * (-(t - 0.35).powi(2) * 18.0).exp() * tip);
            c = mix(c, petal, inside * 0.84);
        }
    }
    screen(c, p.light, 0.55 * (-(r / 0.16).powi(2)).exp())
}
/// Soft fields of colour flowing into each other.
fn mesh(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let wx = x + 0.28 * (fbm(x * 1.3, y * 1.3, s.seed, 3) - 0.5);
    let wy = y + 0.28 * (fbm(x * 1.3 + 9.0, y * 1.3 + 4.0, s.seed ^ 9, 3) - 0.5);
    let colors = [p.deep, p.ink[0], p.ink[1], p.ink[2], p.ink[3], p.soft];
    let (mut sum, mut total) = ([0.0; 3], 0.0);
    for (i, col) in colors.iter().enumerate() {
        let (px, py) = ((s.n[i] * 1.2 - 0.1) * s.aspect, s.n[i + 8] * 1.2 - 0.1);
        let (px, py) = match i {
            0 => (0.05 * s.aspect, 0.05),
            5 => (0.95 * s.aspect, 0.95),
            _ => (px, py),
        };
        let w = (-((wx - px).powi(2) + (wy - py).powi(2)) * 7.5).exp() + 1e-6;
        sum = add(sum, *col, w);
        total += w;
    }
    scale(sum, 1.0 / total)
}
/// Folds of satin lit from one side.
fn satin(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let turn = -0.5 - 0.5 * s.n[0];
    let (u, v) = (x * turn.cos() - y * turn.sin(), x * turn.sin() + y * turn.cos());
    let height = |u: f32, v: f32| {
        let w = v + 0.22 * (u * 2.1 + s.n[1] * 7.0).sin() + 0.1 * (u * 4.7 + v * 1.9 + s.n[2] * 7.0).sin();
        0.5 * (w * 9.0 + s.n[3] * 6.0).sin() + 0.24 * (w * 17.0 + u * 2.0).sin() + 0.5 * (fbm(u * 1.4, v * 1.4, s.seed, 3) - 0.5)
    };
    let e = 0.004;
    let h = height(u, v);
    let (gx, gy) = ((height(u + e, v) - h) / e, (height(u, v + e) - h) / e);
    let n = {
        let l = (gx * gx * 0.012 + gy * gy * 0.012 + 1.0).sqrt();
        [-gx * 0.11 / l, -gy * 0.11 / l, 1.0 / l]
    };
    let lit = (n[0] * -0.45 + n[1] * -0.55 + n[2] * 0.7).clamp(0.0, 1.0);
    let t = (x / s.aspect * 0.55 + (1.0 - y) * 0.35 + 0.18 * h).clamp(0.0, 1.0);
    let base = ramp(p, t);
    let c = mix(mix(p.deep, base, 0.3), base, smooth(0.15, 0.75, lit));
    screen(c, p.light, 0.65 * lit.powf(9.0) + 0.1 * smooth(0.2, 0.9, h))
}
/// A skyline helper: the height of ridge `i` at `x`.
fn ridge(s: &Scene, x: f32, i: usize, rough: f32) -> f32 {
    let k = i as f32;
    let soft = fbm(x * (0.9 + 0.22 * k) + s.n[i] * 31.0, k * 7.3, s.seed, 3);
    let sharp = 1.0 - (2.0 * fbm(x * (1.9 + 0.4 * k) + s.n[i + 8] * 17.0, k * 3.1, s.seed ^ 5, 5) - 1.0).abs();
    soft * (1.0 - rough) + (soft * 0.45 + sharp * 0.55) * rough
}
fn sky(s: &Scene, x: f32, y: f32, sun: (f32, f32), size: f32) -> Rgb {
    let p = s.p;
    let top = if p.dark { p.deep } else { mix(p.deep, p.ink[0], 0.28) };
    let low = if p.dark { mix(p.soft, p.ink[2], 0.55) } else { p.soft };
    let mut c = mix(top, low, smooth(0.0, 0.78, y));
    let d = (x - sun.0).hypot(y - sun.1);
    c = screen(c, p.ink[3], 0.7 * (-d / (size * 2.6)).exp());
    mix(c, mix(p.light, p.ink[3], 0.25 * smooth(sun.1 - size, sun.1 + size, y)), smooth(s.px * 1.5, -s.px * 1.5, d - size))
}
/// Rolling dunes under a low sun.
fn dunes(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let sun = (s.aspect * (0.22 + 0.56 * s.n[20]), 0.3 + 0.14 * s.n[21]);
    let mut c = sky(s, x, y, sun, 0.065);
    if p.dark {
        c = add(c, p.light, stars(x, y, s.seed, 0.12) * smooth(0.5, 0.1, y));
    }
    for i in 0..5 {
        let f = i as f32 / 4.0;
        let swing = ((x * (1.5 + 0.35 * i as f32) + s.n[i + 24] * 9.0).sin() * 0.5 + 0.5) * 0.6 + ridge(s, x * 0.55, i, 0.0) * 0.4;
        let top = 0.5 + 0.115 * i as f32 - 0.13 * swing;
        if y < top {
            continue;
        }
        let d = y - top;
        let near = ramp(p, 0.95 - f * 0.85);
        let near = if p.dark { mix(near, p.deep, 0.15 + 0.5 * f) } else { near };
        // the side facing the sun is bright, the other falls into shade along the crest
        let facing = ((x - sun.0) * ((x * (1.5 + 0.35 * i as f32) + s.n[i + 24] * 9.0).cos()) * 2.2).tanh();
        let mut dune = mix(near, p.deep, (0.12 + 0.28 * smooth(0.0, 0.2, d) + 0.16 * facing).clamp(0.0, 0.7));
        dune = screen(dune, p.light, 0.3 * (-d / 0.01).exp() * (1.0 - facing.max(0.0)));
        dune = mix(dune, c, 0.34 * (1.0 - f) * (-d / 0.12).exp());
        c = mix(c, dune, smooth(0.0, s.px * 1.5, d));
    }
    c
}
/// Ranges of mountains fading into mist.
fn peaks(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let sun = (s.aspect * (0.25 + 0.5 * s.n[20]), 0.34 + 0.1 * s.n[21]);
    let mut c = sky(s, x, y, sun, 0.052);
    if p.dark {
        c = add(c, p.light, stars(x, y, s.seed, 0.2) * smooth(0.55, 0.05, y));
    }
    let horizon = c;
    let haze = sky(s, x, 0.78, sun, 0.0);
    for i in 0..6 {
        let f = i as f32 / 5.0;
        let top = 0.46 + 0.1 * i as f32 - (ridge(s, x, i, 0.85) - 0.35) * (0.52 - 0.3 * f);
        if y < top {
            continue;
        }
        let d = y - top;
        let rock = mix(ramp(p, 0.8 - f * 0.8), p.deep, if p.dark { 0.25 + 0.55 * f } else { 0.12 * f });
        let mut m = mix(rock, haze, (0.78 * (1.0 - f)).min(0.9));
        // mist gathers in the valleys
        m = mix(m, haze, smooth(0.02, 0.2, d) * 0.55 * (1.0 - f * 0.65));
        m = screen(m, p.ink[3], 0.12 * (-d / 0.008).exp() * (1.0 - f));
        c = mix(c, m, smooth(0.0, s.px * 1.5, d));
    }
    let _ = horizon;
    c
}
/// Curtains of light over a dark land.
fn aurora(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let night = [p.deep[0] * 0.5, p.deep[1] * 0.5, p.deep[2] * 0.6 + 0.02];
    let mut c = mix(night, mix(night, p.ink[0], 0.5), smooth(0.2, 1.0, y));
    c = add(c, [0.9, 0.93, 1.0], stars(x, y, s.seed, 0.22) * smooth(0.85, 0.3, y));
    for i in 0..3 {
        let k = i as f32;
        let wob = fbm(x * (0.9 + 0.3 * k) + s.n[i] * 20.0, k * 5.0, s.seed, 4);
        let bottom = 0.34 + 0.17 * k + 0.3 * (wob - 0.5) + 0.05 * (x * 3.3 + s.n[i + 8] * 9.0).sin();
        let d = bottom - y;
        let curtain = if d > 0.0 { (-d / (0.1 + 0.09 * s.n[i + 16])).exp() } else { (d / 0.016).exp() };
        let rays = 0.42 + 0.58 * fbm(x * 15.0 + wob * 6.0 + y * 0.8, k * 11.0, s.seed ^ 3, 3).powi(2) * 1.6;
        // each curtain comes and goes across the sky
        let strength = curtain * rays * smooth(0.34, 0.68, fbm(x * 1.15 + k * 3.0 + s.n[i + 24] * 5.0, 1.0, s.seed ^ 8, 3));
        let tone = mix(p.ink[2], p.ink[3], smooth(0.02, 0.3, d));
        c = screen(c, tone, strength * (1.25 - 0.2 * k));
    }
    // the land: a low ridge and a line of pines
    let ground = 0.86 - 0.07 * (ridge(s, x, 6, 0.6) - 0.5);
    let tree = {
        let cell = (x / 0.016).floor();
        let h = 0.012 + 0.045 * hash(cell as i32, 0, s.seed) * smooth(0.25, 0.75, fbm(cell * 0.09, 2.0, s.seed, 2));
        let within = (x / 0.016 - cell - 0.5).abs() * 2.0;
        h * (1.0 - within)
    };
    mix(c, scale(night, 0.45), smooth(0.0, s.px * 1.5, y - ground + tree))
}
/// Spheres of clear glass resting on soft colour.
fn orbs(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let back = |x: f32, y: f32| {
        let t = smooth(-0.1, 1.1, x / s.aspect * 0.6 + (1.0 - y) * 0.5);
        let c = mix(p.deep, p.ink[1], t);
        let band = (-((y - 0.62 - 0.2 * (x * 2.0 + s.n[0] * 6.0).sin()) / 0.2).powi(2)).exp();
        screen(mix(c, p.ink[2], 0.65 * band), p.ink[3], 0.35 * (-((x - s.aspect * s.n[1]).powi(2) + (y - 0.2).powi(2)) * 6.0).exp())
    };
    let mut c = back(x, y);
    for i in 0..6 {
        let (cx, cy) = (s.aspect * (0.08 + 0.17 * i as f32 + 0.1 * (s.n[i + 8] - 0.5)), 0.2 + 0.66 * s.n[i + 16]);
        let r = 0.05 + 0.2 * s.n[i + 24].powi(2) + if i == 2 { 0.09 } else { 0.0 };
        let (dx, dy) = (x - cx, y - cy);
        let d = dx.hypot(dy);
        c = scale(c, 1.0 - 0.28 * (-((dx - r * 0.18).hypot(dy - r * 0.32) - r).max(0.0) / (r * 0.28)).exp() * smooth(-s.px, s.px, d - r));
        let inside = smooth(s.px * 1.2, -s.px * 1.2, d - r);
        if inside <= 0.0 {
            continue;
        }
        let q = (d / r).min(1.0);
        // looking through the ball bends what is behind it toward the middle
        let bend = 1.0 - 0.9 * q.powi(3);
        let mut g = back(cx - dx * bend * 0.9, cy - dy * bend * 0.9);
        g = screen(g, p.light, 0.08 + 0.55 * q.powi(7));
        g = scale(g, 1.0 - 0.18 * smooth(0.4, 0.95, q) * smooth(-0.2, 0.8, (dx + dy) / r));
        let spark = (-(((dx / r) + 0.38).powi(2) * 22.0 + ((dy / r) + 0.45).powi(2) * 38.0)).exp();
        let low = (-(((dx / r) - 0.28).powi(2) * 9.0 + ((dy / r) - 0.62).powi(2) * 30.0)).exp();
        g = screen(g, p.light, 0.92 * spark + 0.45 * low);
        c = mix(c, g, inside);
    }
    c
}
/// Out-of-focus lights.
fn bokeh(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let mut c = mix(p.deep, p.soft, smooth(0.0, 1.0, (1.0 - y) * 0.45 + x / s.aspect * 0.55));
    let mut dice = Dice(s.seed ^ 0xB0CE);
    for i in 0..46 {
        let (cx, cy) = (dice.between(-0.05, 1.05) * s.aspect, dice.between(-0.05, 1.05));
        let near = dice.next();
        let r = 0.018 + 0.14 * near.powi(3);
        // every number is drawn before any point is skipped: the circles are the same for every pixel
        let tone = ramp(p, dice.next());
        let strength = 0.55 + 0.45 * dice.next();
        let d = (x - cx).hypot(y - cy);
        let soft = r * (0.12 + 0.6 * if i % 3 == 0 { near } else { 0.12 });
        // far enough out that nothing of the disc or its rim is left
        if d > r + soft * 2.0 + 0.012 {
            continue;
        }
        let disc = smooth(r + soft, r - soft, d);
        let rim = (-((d - r * 0.9) / (soft * 0.9 + 0.003)).powi(2)).exp() * 0.28;
        let k = (disc * 0.34 + rim * disc) * strength;
        c = if p.dark { screen(c, tone, k) } else { screen(mix(c, tone, k * 0.8), p.light, rim * 0.4) };
    }
    c
}
/// Clouds of gas among the stars.
fn nebula(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let k = s.seed;
    let q = (fbm(x * 2.0, y * 2.0, k, 5), fbm(x * 2.0 + 5.2, y * 2.0 + 1.3, k ^ 2, 5));
    let warp = fbm(x * 2.0 + 3.2 * q.0, y * 2.0 + 3.2 * q.1, k ^ 4, 6);
    let slant = (-((y - 0.5 - (x / s.aspect - 0.5) * (s.n[0] - 0.5) * 1.3) / 0.34).powi(2)).exp();
    let dense = (smooth(0.36, 0.78, warp) * (0.25 + 0.75 * slant)).clamp(0.0, 1.0);
    let night = scale(p.deep, 0.55);
    let mut c = mix(night, ramp(p, smooth(0.25, 0.75, q.0)), dense * 0.9);
    c = screen(c, p.ink[3], 0.75 * smooth(0.55, 0.82, warp) * slant);
    c = scale(c, 1.0 - 0.45 * smooth(0.5, 0.75, fbm(x * 3.4 + q.1 * 2.0, y * 3.4, k ^ 6, 5)) * slant);
    add(c, [0.95, 0.96, 1.0], stars(x, y, k, 0.34) * (1.0 - dense * 0.5) + stars(x * 0.53 + 7.0, y * 0.53, k ^ 31, 0.1) * 1.3)
}
/// The edge of a world with the sun behind it.
fn horizon(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let (cx, radius) = (s.aspect * (0.5 + 0.18 * (s.n[0] - 0.5)), 1.55 + 0.7 * s.n[1]);
    let cy = 0.62 + 0.14 * s.n[2] + radius;
    let d = (x - cx).hypot(y - cy) - radius;
    let night = scale(p.deep, 0.35);
    let mut c = add(night, [0.95, 0.96, 1.0], stars(x, y, s.seed, 0.22));
    let side = (x - cx) / s.aspect;
    let sunward = (-((side - (s.n[3] - 0.5) * 0.55).powi(2)) * 14.0).exp();
    if d > 0.0 {
        c = screen(c, p.ink[1], 0.85 * (-d / 0.16).exp() * (0.45 + 0.55 * sunward));
        c = screen(c, p.ink[2], 0.9 * (-d / 0.05).exp() * (0.35 + 0.65 * sunward));
        c = screen(c, p.light, (-d / 0.012).exp() * (0.3 + 0.9 * sunward) + 0.5 * sunward.powi(6) * (-d / 0.09).exp());
    }
    // the dark side, with weather catching the light along the rim
    let land = fbm((x - cx) * 3.0, (y - cy) * 7.0, s.seed ^ 12, 6);
    let depth = (-d).max(0.0);
    let mut ground = mix(night, p.ink[0], (-depth / 0.2).exp() * (0.3 + 0.7 * smooth(0.35, 0.75, land)));
    ground = screen(ground, p.ink[2], 0.55 * (-depth / 0.035).exp() * (0.3 + 0.7 * sunward));
    ground = screen(ground, p.light, 0.85 * (-depth / 0.005).exp() * (0.25 + 0.75 * sunward));
    mix(c, ground, smooth(s.px * 1.2, -s.px * 1.2, d))
}
/// Contour lines of an imagined land.
fn contour(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let h = |x: f32, y: f32| fbm(x * 1.7 + s.n[0] * 9.0, y * 1.7, s.seed, 4);
    let v = h(x, y) * 15.0;
    let grad = ((h(x + s.px, y) * 15.0 - v).hypot(h(x, y + s.px) * 15.0 - v)).max(1e-5);
    let off = (v - v.round()).abs() / grad;
    let major = (v.round() as i32).rem_euclid(5) == 0;
    let line = smooth(if major { 2.4 } else { 1.3 }, 0.3, off);
    let level = (v / 15.0).clamp(0.0, 1.0);
    let base = mix(p.deep, p.soft, smooth(0.25, 0.75, level + 0.2 * (x / s.aspect - 0.5)));
    mix(base, ramp(p, smooth(0.2, 0.8, x / s.aspect * 0.7 + level * 0.5 - 0.1)), line * if major { 0.9 } else { 0.6 })
}
/// Polished stone with veins of colour.
fn marble(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let k = s.seed;
    let q = (fbm(x * 1.5 + s.n[0] * 5.0, y * 1.5, k, 5), fbm(x * 1.5 + 4.0, y * 1.5 + s.n[1] * 5.0, k ^ 7, 5));
    let r = (fbm(x * 1.5 + 3.5 * q.0 + 1.7, y * 1.5 + 3.5 * q.1 + 9.2, k ^ 11, 5), fbm(x * 1.5 + 3.5 * q.0 + 8.3, y * 1.5 + 3.5 * q.1 + 2.8, k ^ 13, 5));
    let f = fbm(x * 1.5 + 3.0 * r.0, y * 1.5 + 3.0 * r.1, k ^ 17, 6);
    let mut c = mix(p.soft, p.ink[1], smooth(0.34, 0.66, f));
    c = mix(c, p.deep, smooth(0.42, 0.72, q.0));
    c = mix(c, p.ink[2], smooth(0.46, 0.74, r.1));
    let vein = (-((f - 0.5) / 0.011).powi(2)).exp() + 0.5 * (-((r.0 - 0.52) / 0.008).powi(2)).exp();
    screen(c, p.ink[3], vein * 0.8)
}
/// Broad beams of coloured light crossing.
fn prism(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let mut c = mix(p.deep, p.soft, smooth(0.0, 1.2, y * 0.7 + x / s.aspect * 0.4));
    for i in 0..7 {
        let a = -1.05 + 0.5 * (s.n[i] - 0.5) + if i % 3 == 2 { 0.55 } else { 0.0 };
        let across = (x - s.aspect * (0.05 + 0.15 * i as f32 + 0.2 * (s.n[i + 8] - 0.5))) * a.sin() - (y - 0.5) * a.cos();
        let along = (x - s.aspect * 0.5) * a.cos() + (y - 0.5) * a.sin();
        let wide = 0.035 + 0.1 * s.n[i + 16] + 0.03 * along;
        let inside = smooth(s.px * 2.0 + 0.004, -0.004, across.abs() - wide.max(0.01));
        let tone = ramp(p, i as f32 / 6.0);
        let glow = (-(across.abs() - wide).max(0.0) / 0.05).exp() * 0.16;
        let fade = smooth(-1.1, 0.2, along * if i % 2 == 0 { 1.0 } else { -1.0 });
        let edge = (-((across + wide * 0.82) / 0.006).powi(2)).exp();
        c = if p.dark { screen(c, tone, (inside * 0.52 + glow) * fade) } else { mix(c, tone, (inside * 0.5 + glow * 0.4) * fade) };
        c = screen(c, p.light, edge * 0.5 * fade * inside);
    }
    c
}
/// Calm layered waves in flat colour.
fn waves(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let u = x / s.aspect;
    let mut c = mix(p.soft, p.deep, if p.dark { smooth(0.75, 0.0, y) } else { smooth(0.0, 0.8, y) * 0.55 });
    c = screen(c, p.light, 0.5 * smooth(s.px, -s.px, (x - s.aspect * (0.2 + 0.6 * s.n[20])).hypot(y - 0.24) - 0.08));
    for i in 0..6 {
        let f = i as f32 / 5.0;
        let top = 0.48 + 0.09 * i as f32 + 0.055 * ((u * (1.1 + 0.7 * s.n[i]) + s.n[i + 8]) * std::f32::consts::TAU).sin() + 0.018 * ((u * 3.4 + s.n[i + 16]) * std::f32::consts::TAU).sin();
        let layer = ramp(p, if p.dark { 0.85 - 0.8 * f } else { 0.95 - 0.9 * f });
        c = scale(c, 1.0 - 0.12 * (-(top - y).max(0.0) / 0.02).exp() * smooth(s.px, -s.px, y - top));
        c = mix(c, mix(layer, p.deep, if p.dark { 0.45 * f } else { 0.0 }), smooth(0.0, s.px * 1.5, y - top));
    }
    c
}
/// One quiet gradient with a single glow.
fn glow(s: &Scene, x: f32, y: f32) -> Rgb {
    let p = s.p;
    let a = s.n[0] * std::f32::consts::TAU;
    let t = smooth(-0.6, 0.6, (x - s.aspect / 2.0) / s.aspect * a.cos() + (y - 0.5) * a.sin());
    let c = mix(p.deep, mix(p.soft, p.ink[1], 0.5), t);
    let (cx, cy) = (s.aspect * (0.2 + 0.6 * s.n[1]), 0.25 + 0.55 * s.n[2]);
    let d = (x - cx).hypot((y - cy) * 1.25);
    let c = screen(c, p.ink[2], 0.75 * (-(d / 0.45).powi(2)).exp());
    screen(c, p.ink[3], 0.55 * (-(d / 0.18).powi(2)).exp())
}

/// (id, shown name, the function)
type Family = (&'static str, &'static str, fn(&Scene, f32, f32) -> Rgb);
pub const FAMILIES: [(&str, &str); 16] = [("tide", "Tide"), ("bloom", "Bloom"), ("satin", "Satin"), ("mesh", "Mesh"), ("peaks", "Peaks"), ("dunes", "Dunes"), ("aurora", "Aurora"), ("horizon", "Horizon"), ("nebula", "Nebula"), ("orbs", "Glass orbs"), ("prism", "Prism"), ("marble", "Marble"), ("waves", "Waves"), ("bokeh", "Bokeh"), ("contour", "Contour"), ("glow", "Glow")];
const RENDERERS: [Family; 16] = [("tide", "Tide", tide), ("bloom", "Bloom", bloom), ("satin", "Satin", satin), ("mesh", "Mesh", mesh), ("peaks", "Peaks", peaks), ("dunes", "Dunes", dunes), ("aurora", "Aurora", aurora), ("horizon", "Horizon", horizon), ("nebula", "Nebula", nebula), ("orbs", "Glass orbs", orbs), ("prism", "Prism", prism), ("marble", "Marble", marble), ("waves", "Waves", waves), ("bokeh", "Bokeh", bokeh), ("contour", "Contour", contour), ("glow", "Glow", glow)];

/// The picture earlier versions started with (new installations show `library::DEFAULT`).
pub const RELEASE: &str = "art/tide/first-light";
/// Its seed was chosen by eye; the others come from their names.
const RELEASE_SEED: u32 = 41;

pub fn slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}
/// Some pairs do not flatter each other: a family's nature rules some palettes out.
fn suits(family: &str, p: &Palette) -> bool {
    match family {
        // night skies need dark palettes
        "aurora" | "horizon" | "nebula" => p.dark && p.name != "Graphite",
        // lights need a dark room or clear colour
        "bokeh" => p.name != "Pearl",
        _ => true,
    }
}
/// Every generated wallpaper: (id, family name, palette name).
pub fn catalog() -> Vec<(String, &'static str, &'static str)> {
    FAMILIES.iter().flat_map(|(id, name)| PALETTES.iter().filter(move |p| suits(id, p)).map(move |p| (format!("art/{id}/{}", slug(p.name)), *name, p.name))).collect()
}
/// Is this the id of a generated wallpaper?
pub fn exists(id: &str) -> bool {
    parse(id).is_some()
}
fn parse(id: &str) -> Option<(&'static Family, &'static Palette)> {
    let mut parts = id.strip_prefix("art/")?.splitn(2, '/');
    let (family, palette) = (parts.next()?, parts.next()?);
    Some((RENDERERS.iter().find(|f| f.0 == family)?, PALETTES.iter().find(|p| slug(p.name) == palette)?))
}
/// Draw wallpaper `id` at `w` x `h` pixels.
pub fn render(id: &str, w: u32, h: u32) -> Option<Pixmap> {
    let (family, palette) = parse(id)?;
    let (w, h) = (w.clamp(1, 16384), h.clamp(1, 16384));
    let mut pm = Pixmap::new(w, h)?;
    let seed = if id == RELEASE { RELEASE_SEED } else { id.bytes().fold(2_166_136_261u32, |h, b| (h ^ u32::from(b)).wrapping_mul(16_777_619)) };
    let mut dice = Dice(seed);
    for _ in 0..4 {
        dice.next();
    }
    let mut n = [0.0; 64];
    n.iter_mut().for_each(|v| *v = dice.next());
    // a tall screen sees the middle of the design rather than a squeezed one
    let aspect = w as f32 / h as f32;
    let scene = Scene { p: palette, seed, aspect, px: 1.0 / h as f32, n };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(h as usize);
    let rows = (h as usize).div_ceil(threads);
    std::thread::scope(|scope| {
        for (t, chunk) in pm.data_mut().chunks_mut(rows * w as usize * 4).enumerate() {
            let scene = &scene;
            scope.spawn(move || {
                for (r, line) in chunk.chunks_exact_mut(w as usize * 4).enumerate() {
                    let row = t * rows + r;
                    let y = (row as f32 + 0.5) / h as f32;
                    for (col, px) in line.chunks_exact_mut(4).enumerate() {
                        let x = (col as f32 + 0.5) / h as f32;
                        let mut c = (family.2)(scene, x, y);
                        // a gentle vignette, and grain to keep gradients free of bands
                        let (vx, vy) = (x / scene.aspect - 0.5, y - 0.5);
                        c = scale(c, 1.0 - 0.16 * smooth(0.15, 0.55, vx * vx + vy * vy));
                        let g = (hash(col as i32, row as i32, 0x51) - 0.5) / 255.0 * 1.6;
                        for k in 0..3 {
                            px[k] = ((c[k] + g).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                        }
                        px[3] = 255;
                    }
                }
            });
        }
    });
    Some(pm)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_wallpaper_renders_and_they_differ() {
        let all = catalog();
        assert!(all.len() >= 300, "{}", all.len());
        assert!(exists(RELEASE) && all.iter().any(|a| a.0 == RELEASE));
        let mut ids: Vec<&String> = all.iter().map(|a| &a.0).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len(), "ids are unique");
        let mut seen = std::collections::HashSet::new();
        for (id, ..) in &all {
            let pm = render(id, 64, 36).unwrap();
            assert!(pm.pixels().iter().all(|p| p.alpha() == 255), "{id}");
            // not one flat colour
            let first = pm.pixels()[0];
            assert!(pm.pixels().iter().any(|p| (i32::from(p.red()) - i32::from(first.red())).abs() + (i32::from(p.green()) - i32::from(first.green())).abs() + (i32::from(p.blue()) - i32::from(first.blue())).abs() > 12), "{id} is flat");
            assert!(seen.insert(pm.data().to_vec()), "{id} repeats another");
        }
        assert!(render("art/tide/nothing", 8, 8).is_none() && render("colors/x.jpg", 8, 8).is_none());
        // the same picture every time, in any shape
        assert_eq!(render(RELEASE, 90, 60).unwrap().data(), render(RELEASE, 90, 60).unwrap().data());
        assert!(render(RELEASE, 90, 200).is_some() && render(RELEASE, 1, 1).is_some());
    }
}
