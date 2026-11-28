//! Moving decorations: the wave along a slider while it is adjusted, and the electric border around chosen windows.
use crate::{Canvas, Rect};
use std::sync::OnceLock;
use std::time::Instant;

/// Seconds since the program started (the clock these effects move by).
pub fn clock() -> f32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

/// The filled part of a slider from `x0` to `x1` as a travelling wave. `amp` (0 to 1) grows as it is grabbed and falls
/// away after it is let go; at 0 it is a straight line.
pub fn wave(c: &mut Canvas, x0: f32, x1: f32, y: f32, amp: f32, t: f32, color: [u8; 4]) {
    let len = x1 - x0;
    if len < 2.0 {
        return;
    }
    let line = |height: f32, period: f32, speed: f32| -> Vec<(f32, f32)> {
        let n = (len / 2.0).ceil() as usize;
        (0..=n)
            .map(|i| {
                let d = len * i as f32 / n as f32;
                // still at both ends, so it joins the track and the knob
                let ends = (d / 16.0).min((len - d) / 12.0).clamp(0.0, 1.0);
                (x0 + d, y + amp * ends * height * ((d / period) * std::f32::consts::TAU - t * speed).sin())
            })
            .collect()
    };
    let soft = [color[0], color[1], color[2], (110.0 * amp) as u8];
    if soft[3] > 0 {
        c.polyline(&line(7.0, 37.0, 6.5), 2.0, soft);
    }
    c.polyline(&line(5.0, 24.0, 11.0), 4.5, color);
}

/// Points around a rounded rectangle, about `step` apart, each with its outward direction.
pub fn outline(r: Rect, radius: f32, step: f32) -> Vec<((f32, f32), (f32, f32))> {
    let radius = radius.clamp(0.0, r.w.min(r.h) / 2.0);
    let mut out = vec![];
    let straight = |out: &mut Vec<((f32, f32), (f32, f32))>, a: (f32, f32), b: (f32, f32), n: (f32, f32)| {
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let k = (len / step).ceil().max(1.0) as usize;
        out.extend((0..k).map(|i| {
            let f = i as f32 / k as f32;
            ((a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f), n)
        }));
    };
    let corner = |out: &mut Vec<((f32, f32), (f32, f32))>, cx: f32, cy: f32, from: f32| {
        let k = (radius * std::f32::consts::FRAC_PI_2 / step).ceil().max(1.0) as usize;
        out.extend((0..k).map(|i| {
            let a = from + std::f32::consts::FRAC_PI_2 * i as f32 / k as f32;
            ((cx + radius * a.cos(), cy + radius * a.sin()), (a.cos(), a.sin()))
        }));
    };
    use std::f32::consts::{FRAC_PI_2, PI};
    straight(&mut out, (r.x + radius, r.y), (r.right() - radius, r.y), (0.0, -1.0));
    corner(&mut out, r.right() - radius, r.y + radius, -FRAC_PI_2);
    straight(&mut out, (r.right(), r.y + radius), (r.right(), r.bottom() - radius), (1.0, 0.0));
    corner(&mut out, r.right() - radius, r.bottom() - radius, 0.0);
    straight(&mut out, (r.right() - radius, r.bottom()), (r.x + radius, r.bottom()), (0.0, 1.0));
    corner(&mut out, r.x + radius, r.bottom() - radius, FRAC_PI_2);
    straight(&mut out, (r.x, r.bottom() - radius), (r.x, r.y + radius), (-1.0, 0.0));
    corner(&mut out, r.x + radius, r.y + radius, PI);
    out
}

/// A number from -1 to 1 that depends only on its inputs.
fn noise(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B9) ^ b.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 13;
    (h & 0xFFFF) as f32 / 32767.5 - 1.0
}

/// How far the electric border reaches beyond its rectangle, at most.
pub const REACH: f32 = 14.0;

/// A crackling line of light around `r` at time `t`: a soft glow, a bright wavering core, and two surges running round.
pub fn electric(c: &mut Canvas, r: Rect, radius: f32, color: [u8; 4], t: f32) {
    let points = outline(r, radius, 6.0);
    let total = points.len() as f32;
    if total < 8.0 {
        return;
    }
    let tick = (t * 22.0) as u32;
    // 1 at a surge, falling off around it
    let surge = |i: f32| -> f32 {
        [(t * 0.23, 1.0), (-(t * 0.17) + 0.5, 0.7)]
            .iter()
            .map(|(at, strength)| {
                let d = (i / total - at.rem_euclid(1.0)).abs();
                let d = d.min(1.0 - d) * total;
                strength * (1.0 - d / 22.0).max(0.0)
            })
            .fold(0.0, f32::max)
    };
    let path = |jitter: f32, seed: u32| -> Vec<(f32, f32)> {
        let mut v: Vec<(f32, f32)> = points
            .iter()
            .enumerate()
            .map(|(i, ((x, y), (nx, ny)))| {
                let s = i as f32 * 6.0;
                let calm = 1.8 * (s * 0.071 + t * 6.0).sin() + 1.1 * (s * 0.19 - t * 9.5).sin();
                let rough = noise(i as u32 ^ seed, tick) * jitter * (1.0 + 1.6 * surge(i as f32));
                let off = (calm + rough).clamp(-5.0, REACH - 6.0) + 2.0;
                (x + nx * off, y + ny * off)
            })
            .collect();
        v.push(v[0]);
        v
    };
    let core = path(2.0, 1);
    let with = |a: u8| [color[0], color[1], color[2], a];
    c.polyline(&core, 9.0, with(30));
    c.polyline(&core, 4.5, with(70));
    c.polyline(&path(3.4, 77), 1.0, with(130));
    c.polyline(&core, 1.8, with(255));
    // the surges burn white
    let mut run: Vec<(f32, f32)> = vec![];
    for (i, p) in core.iter().enumerate() {
        if surge(i as f32) > 0.35 {
            run.push(*p);
        } else if run.len() > 1 {
            c.polyline(&run, 2.2, [255, 255, 255, 220]);
            run.clear();
        } else {
            run.clear();
        }
    }
    if run.len() > 1 {
        c.polyline(&run, 2.2, [255, 255, 255, 220]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_outline_goes_once_round_and_the_border_moves() {
        let r = Rect::new(40.0, 40.0, 200.0, 120.0);
        let p = outline(r, 14.0, 6.0);
        assert!(p.len() > 90);
        assert!(p.iter().all(|((x, y), (nx, ny))| *x >= 39.9 && *x <= 240.1 && *y >= 39.9 && *y <= 160.1 && (nx * nx + ny * ny - 1.0).abs() < 1e-3));
        // neighbours stay close, also from the last back to the first
        for (a, b) in p.iter().zip(p.iter().cycle().skip(1)) {
            assert!(((a.0.0 - b.0.0).powi(2) + (a.0.1 - b.0.1).powi(2)).sqrt() < 7.5);
        }
        let draw = |t: f32| {
            let mut c = Canvas::new(300, 220);
            electric(&mut c, r, 14.0, [90, 160, 255, 255], t);
            c.pm.data().to_vec()
        };
        let a = draw(0.0);
        assert_ne!(a, draw(0.4), "it moves");
        assert_eq!(a, draw(0.0), "and is the same at the same moment");
        // the middle of the window stays untouched, and nothing reaches past REACH
        let at = |x: usize, y: usize| a[(y * 300 + x) * 4 + 3];
        assert_eq!(at(140, 100), 0);
        assert!((0..300).all(|x| at(x, (40.0 - REACH - 5.0) as usize) == 0));
        assert!((40..240).any(|x| at(x, 38) > 0 || at(x, 40) > 0));
    }
}
