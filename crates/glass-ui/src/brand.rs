//! Nacre's mark: a nautilus seen from the side, the shell that is lined with nacre. Its chambers wind out from a pearl,
//! each a step along mother-of-pearl's colours. One drawing used by the start button, the installer, boot and setup
//! screens, the About page and the login and lock screens, so the brand is the same everywhere.
use crate::icons::icon_tile;
use crate::{Canvas, Rect};

pub const NAME: &str = "Nacre";
/// The tile the shell rests on (deep sea).
pub const TOP: [u8; 4] = [52, 40, 104, 255];
pub const BOTTOM: [u8; 4] = [12, 34, 68, 255];
/// Mother of pearl, from the heart of the shell to its mouth.
const PEARL: [[f32; 3]; 5] = [[255.0, 158.0, 190.0], [196.0, 160.0, 255.0], [132.0, 188.0, 255.0], [138.0, 236.0, 222.0], [244.0, 250.0, 255.0]];

/// How much the spiral grows in one turn.
const GROWTH: f32 = 3.0;

fn tone(t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0) * (PEARL.len() - 1) as f32;
    let i = (t as usize).min(PEARL.len() - 2);
    let f = t - i as f32;
    let mix = |k: usize| (PEARL[i][k] + (PEARL[i + 1][k] - PEARL[i][k]) * f) as u8;
    [mix(0), mix(1), mix(2), 255]
}

/// The shell's chambers as outlines, in a frame where the spiral's heart is (0, 0) and its widest radius is 1.
fn chambers() -> Vec<Vec<(f32, f32)>> {
    use std::f32::consts::TAU;
    let b = GROWTH.ln() / TAU;
    // the angle runs from the heart (negative) to the mouth (0); the shell is turned so that the mouth opens low right
    let turned = 0.35 * TAU;
    let at = |a: f32, r: f32| (r * (a + turned).cos(), r * (a + turned).sin());
    let radius = |a: f32| (b * a).exp();
    let mut out = vec![];
    // chambers get wider as the animal grew
    let spans = [0.50f32, 0.54, 0.58, 0.62, 0.66, 0.70, 0.76, 0.82, 0.88];
    let total: f32 = spans.iter().sum();
    let mut from = -total;
    for (k, span) in spans.iter().enumerate() {
        let gap = if k + 1 == spans.len() { 0.0 } else { 0.07 };
        let to = from + span - gap;
        let n = 18;
        let mut shape = vec![];
        // a wall between two chambers curves the way a real shell's does: from the rim at angle `a` in to the whorl
        // inside, leaning toward the mouth
        let wall = |a: f32, f: f32| {
            let swing = 0.42 * f + 0.2 * (f * std::f32::consts::PI).sin();
            let r = radius(a) + (radius(a - TAU) * 1.04 - radius(a)) * f;
            at(a + swing, r)
        };
        // the rim, the next wall inward, the inner whorl backward, the previous wall outward
        for i in 0..=n {
            let a = from + (to - from) * i as f32 / n as f32;
            shape.push(at(a, radius(a)));
        }
        for i in 1..=n {
            shape.push(wall(to, i as f32 / n as f32));
        }
        for i in 1..=n {
            let a = to + 0.42 + (from - to) * i as f32 / n as f32;
            shape.push(at(a, radius(a - 0.42 - TAU) * 1.04));
        }
        for i in 1..n {
            shape.push(wall(from, 1.0 - i as f32 / n as f32));
        }
        out.push(shape);
        from += span;
    }
    out
}

/// The shell alone, filling `r`.
pub fn shell(c: &mut Canvas, r: Rect, tint: Option<[u8; 4]>) {
    draw_shell(c, r, tint, false);
}
/// The shell in one flat colour on nothing: the black-and-white logo of the loading screens.
pub fn silhouette(c: &mut Canvas, r: Rect, ink: [u8; 4]) {
    draw_shell(c, r, Some(ink), true);
}
fn draw_shell(c: &mut Canvas, r: Rect, tint: Option<[u8; 4]>, flat: bool) {
    let parts = chambers();
    // fit what is actually drawn into the square
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in parts.iter().flatten() {
        (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
    }
    let k = (r.w / (x1 - x0)).min(r.h / (y1 - y0));
    let (ox, oy) = (r.x + (r.w - (x1 - x0) * k) / 2.0 - x0 * k, r.y + (r.h - (y1 - y0) * k) / 2.0 - y0 * k);
    let n = parts.len();
    for (i, part) in parts.iter().enumerate() {
        let pts: Vec<(f32, f32)> = part.iter().map(|p| (ox + p.0 * k, oy + p.1 * k)).collect();
        let t = i as f32 / (n - 1) as f32;
        let color = match tint {
            Some(c) if flat => c,
            Some(c) => [c[0], c[1], c[2], (c[3] as f32 * (0.55 + 0.45 * t)) as u8],
            None => tone(t),
        };
        c.fill_poly(&pts, color);
        // a sheen along each chamber's outer edge
        if r.w >= 40.0 && tint.is_none() {
            let outer: Vec<(f32, f32)> = pts[..19].to_vec();
            c.polyline(&outer, (r.w * 0.012).max(0.8), [255, 255, 255, 150]);
        }
    }
    // the pearl at the heart
    let pearl = (r.w * 0.052).max(1.0);
    c.fill_circle(ox, oy, pearl, tint.unwrap_or([255, 250, 252, 255]));
    if r.w >= 40.0 && tint.is_none() {
        c.fill_circle(ox - pearl * 0.3, oy - pearl * 0.35, pearl * 0.35, [255, 255, 255, 255]);
    }
}

/// The mark filling the square `r`. Follows the icon style (tinted, clear, dark) like every other icon.
pub fn mark(c: &mut Canvas, r: Rect) {
    let u = r.w;
    let (glyph, _) = icon_tile(c, r, u * 0.28, TOP, BOTTOM);
    // in the plain style the shell keeps its own colours; restyled icons draw it in their glyph colour
    let own = c.icon_style == crate::icons::style::DEFAULT;
    shell(c, r.inset(u * 0.16), (!own).then_some(glyph));
}

/// The mark with "Nacre" (and an optional second word) beside it, `h` tall, left edge at `x`, centred on `cy`.
/// Returns the width used.
pub fn lockup(c: &mut Canvas, x: f32, cy: f32, h: f32, suffix: &str, ink: [u8; 4], dim: [u8; 4]) -> f32 {
    mark(c, Rect::new(x, cy - h / 2.0, h, h));
    let size = h * 0.62;
    let mut at = x + h * 1.3;
    at += c.text(at, cy + size * 0.36, NAME, size, true, ink);
    if !suffix.is_empty() {
        at += size * 0.28;
        at += c.text(at, cy + size * 0.36, suffix, size, false, dim);
    }
    at - x
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_mark_draws_and_scales() {
        for s in [16.0f32, 32.0, 64.0, 256.0] {
            let mut c = Canvas::new(s as u32, s as u32);
            mark(&mut c, Rect::new(0.0, 0.0, s, s));
            let all: Vec<[u8; 4]> = c.pm.data().chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
            let at = |x: f32, y: f32| all[(y as usize) * s as usize + x as usize];
            assert!(at(s * 0.5, s * 0.5)[3] == 255, "opaque tile");
            // the tile is dark, the shell is bright and takes a good part of it
            let bright = all.iter().filter(|p| p[3] > 200 && u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) > 420).count() as f32 / (s * s);
            assert!((0.12..0.6).contains(&bright), "{s}: {bright}");
            assert!(u32::from(at(s * 0.5, s * 0.05)[0]) < 120);
        }
        assert_eq!(chambers().len(), 9);
    }
    #[test]
    fn the_loading_screen_logo_is_one_colour_with_nothing_behind_it() {
        let mut c = Canvas::new(128, 128);
        c.clear();
        silhouette(&mut c, Rect::new(0.0, 0.0, 128.0, 128.0), [255, 255, 255, 255]);
        let px: Vec<[u8; 4]> = c.pm.data().chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
        // white (premultiplied: every channel equals its alpha), corners empty, and a good part solid
        assert!(px.iter().all(|p| p[0] == p[3] && p[1] == p[3] && p[2] == p[3]));
        assert!([0, 127, 127 * 128, 128 * 128 - 1].iter().all(|&i| px[i][3] == 0), "no tile behind it");
        let solid = px.iter().filter(|p| p[3] == 255).count() as f32 / px.len() as f32;
        assert!((0.25..0.75).contains(&solid), "{solid}");
    }
    #[test]
    fn export_logo() {
        let Ok(dir) = std::env::var("GLASS_LOGO_OUT") else { return };
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::path::Path::new(&dir);
        for s in [64u32, 256, 512] {
            let mut c = Canvas::new(s, s);
            mark(&mut c, Rect::new(0.0, 0.0, s as f32, s as f32));
            c.save_png(&dir.join(format!("nacre-logo-{s}.png"))).unwrap();
        }
        // the shell alone on nothing, for boot screens
        let mut c = Canvas::new(512, 512);
        c.clear();
        shell(&mut c, Rect::new(16.0, 16.0, 480.0, 480.0), None);
        c.save_png(&dir.join("nacre-shell.png")).unwrap();
        let mut c = Canvas::new(640, 200);
        c.fill_rrect(Rect::new(0.0, 0.0, 640.0, 200.0), 0.0, [14, 14, 24, 255]);
        lockup(&mut c, 160.0, 100.0, 96.0, "", [255, 255, 255, 255], [180, 188, 210, 255]);
        c.save_png(&dir.join("nacre-lockup.png")).unwrap();
    }
}
