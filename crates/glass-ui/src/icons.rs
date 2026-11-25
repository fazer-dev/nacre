//! Original vector icons drawn with canvas primitives (no third-party artwork).
use crate::{canvas::Canvas, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Icon {
    Launcher,
    Settings,
    Notes,
    Files,
    /// Fallback for windows owned by external clients.
    Generic,
}

/// Draw an app tile icon filling `r`: gradient squircle with a white glyph.
pub fn app_icon(c: &mut Canvas, r: Rect, icon: Icon) {
    let (top, bot) = match icon {
        Icon::Launcher => ([120, 130, 160, 255], [60, 68, 96, 255]),
        Icon::Settings => ([160, 168, 190, 255], [84, 92, 118, 255]),
        Icon::Notes => ([255, 214, 102, 255], [240, 150, 60, 255]),
        Icon::Files => ([96, 190, 255, 255], [48, 110, 230, 255]),
        Icon::Generic => ([110, 214, 190, 255], [40, 140, 150, 255]),
    };
    let (top, bot) = match c.icon_tint {
        // the colour tint option: every icon becomes a light-to-dark ramp of the chosen colour
        Some(t) => {
            let lum = |c: [u8; 4]| (0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32) / 255.0;
            let mk = |base: [u8; 4], k: f32| {
                let l = (lum(base) * 0.6 + 0.4) * k;
                let f = |v: u8| ((v as f32 * l * 1.35).min(255.0)) as u8;
                [f(t[0]), f(t[1]), f(t[2]), 255]
            };
            (mk(top, 1.15), mk(bot, 0.85))
        }
        None => (top, bot),
    };
    c.vgradient_rrect(r, r.w * 0.26, top, bot);
    c.stroke_rrect(r.inset(0.5), r.w * 0.26, 1.0, [255, 255, 255, 70]);
    let (cx, cy, u) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w);
    let white = [255, 255, 255, 235];
    match icon {
        Icon::Launcher => {
            for i in 0..3 {
                for j in 0..3 {
                    c.fill_circle(cx + (i as f32 - 1.0) * u * 0.2, cy + (j as f32 - 1.0) * u * 0.2, u * 0.065, white);
                }
            }
        }
        Icon::Settings => {
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                c.line(cx + a.cos() * u * 0.2, cy + a.sin() * u * 0.2, cx + a.cos() * u * 0.3, cy + a.sin() * u * 0.3, u * 0.09, white);
            }
            c.fill_circle(cx, cy, u * 0.22, white);
            c.fill_circle(cx, cy, u * 0.09, [90, 98, 124, 255]);
        }
        Icon::Notes => {
            c.fill_rrect(Rect::new(cx - u * 0.2, cy - u * 0.26, u * 0.4, u * 0.52), u * 0.05, white);
            for i in 0..3 {
                c.line(cx - u * 0.12, cy - u * 0.12 + i as f32 * u * 0.12, cx + u * 0.12, cy - u * 0.12 + i as f32 * u * 0.12, u * 0.035, [220, 130, 40, 255]);
            }
        }
        Icon::Generic => {
            c.fill_rrect(Rect::new(cx - u * 0.27, cy - u * 0.22, u * 0.54, u * 0.44), u * 0.06, white);
            c.fill_rrect(Rect::new(cx - u * 0.27, cy - u * 0.22, u * 0.54, u * 0.1), u * 0.04, [40, 140, 150, 255]);
        }
        Icon::Files => {
            c.fill_rrect(Rect::new(cx - u * 0.27, cy - u * 0.2, u * 0.2, u * 0.12), u * 0.04, white);
            c.fill_rrect(Rect::new(cx - u * 0.27, cy - u * 0.14, u * 0.54, u * 0.34), u * 0.06, white);
        }
    }
}

/// Categories of the Settings app (macOS-style coloured squircles with a white glyph).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SettingsGlyph {
    Network,
    Bluetooth,
    Sound,
    Power,
    General,
    Appearance,
    Glass,
    Taskbar,
    Notifications,
    Accessibility,
    Software,
    Displays,
    Widgets,
    Accounts,
    Security,
    LockScreen,
    Keyboard,
    Mouse,
}

fn arc(c: &mut Canvas, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, w: f32, col: [u8; 4]) {
    let n = 14;
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    c.polyline(&pts, w, col);
}

/// Draw a Settings category icon filling `r`.
pub fn settings_icon(c: &mut Canvas, r: Rect, g: SettingsGlyph) {
    use SettingsGlyph::*;
    let (top, bot) = match g {
        Network => ([86, 170, 255, 255], [10, 110, 235, 255]),
        Bluetooth => ([110, 160, 255, 255], [40, 100, 240, 255]),
        Sound => ([255, 100, 130, 255], [235, 40, 80, 255]),
        Power => ([90, 225, 130, 255], [40, 170, 80, 255]),
        General => ([170, 175, 190, 255], [110, 115, 130, 255]),
        Appearance => ([150, 140, 255, 255], [90, 80, 215, 255]),
        Glass => ([110, 215, 245, 255], [40, 150, 215, 255]),
        Taskbar => ([130, 130, 245, 255], [80, 80, 205, 255]),
        Notifications => ([255, 120, 105, 255], [235, 60, 50, 255]),
        Accessibility => ([80, 160, 255, 255], [20, 105, 230, 255]),
        Software => ([255, 195, 80, 255], [245, 135, 20, 255]),
        Displays => ([95, 200, 255, 255], [30, 125, 230, 255]),
        Widgets => ([255, 150, 190, 255], [225, 70, 130, 255]),
        Accounts => ([150, 175, 205, 255], [85, 110, 145, 255]),
        Security => ([110, 215, 150, 255], [30, 150, 95, 255]),
        LockScreen => ([120, 140, 255, 255], [70, 80, 200, 255]),
        Keyboard => ([160, 170, 190, 255], [90, 100, 125, 255]),
        Mouse => ([255, 170, 90, 255], [235, 110, 40, 255]),
    };
    c.vgradient_rrect(r, r.w * 0.24, top, bot);
    c.stroke_rrect(r.inset(0.5), r.w * 0.24, 1.0, [255, 255, 255, 60]);
    let (cx, cy, u) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w);
    let w = [255, 255, 255, 245];
    let lw = (u * 0.075).max(1.4);
    match g {
        Keyboard => {
            // a keyboard: a body with rows of keys and a space bar
            c.stroke_rrect(Rect::new(cx - u * 0.28, cy - u * 0.17, u * 0.56, u * 0.34), u * 0.05, lw, w);
            for row in 0..2 {
                for k in 0..4 {
                    c.fill_rrect(Rect::new(cx - u * 0.21 + k as f32 * u * 0.11, cy - u * 0.1 + row as f32 * u * 0.08, u * 0.07, u * 0.05), u * 0.01, w);
                }
            }
            c.fill_rrect(Rect::new(cx - u * 0.13, cy + u * 0.07, u * 0.26, u * 0.04), u * 0.01, w);
        }
        Mouse => {
            // a mouse: an egg-shaped body, a button split and a wheel
            c.stroke_rrect(Rect::new(cx - u * 0.14, cy - u * 0.24, u * 0.28, u * 0.48), u * 0.14, lw, w);
            c.line(cx, cy - u * 0.24, cx, cy - u * 0.04, lw * 0.8, w);
            c.line(cx - u * 0.14, cy - u * 0.04, cx + u * 0.14, cy - u * 0.04, lw * 0.8, w);
            c.fill_rrect(Rect::new(cx - u * 0.02, cy - u * 0.15, u * 0.04, u * 0.07), u * 0.02, w);
        }
        LockScreen => {
            // a screen with a padlock on it
            c.stroke_rrect(Rect::new(cx - u * 0.27, cy - u * 0.24, u * 0.54, u * 0.36), u * 0.04, lw, w);
            c.fill_rrect(Rect::new(cx - u * 0.07, cy - u * 0.06, u * 0.14, u * 0.11), u * 0.02, w);
            arc(c, cx, cy - u * 0.06, u * 0.045, 180.0, 360.0, lw * 0.8, w);
            c.line(cx - u * 0.14, cy + u * 0.23, cx + u * 0.14, cy + u * 0.23, lw, w);
        }
        Accounts => {
            // a person: head and shoulders
            c.stroke_rrect(Rect::new(cx - u * 0.085, cy - u * 0.25, u * 0.17, u * 0.17), u * 0.085, lw, w);
            arc(c, cx, cy + u * 0.27, u * 0.22, 205.0, 335.0, lw, w);
        }
        Security => {
            // a padlock: body and shackle
            c.fill_rrect(Rect::new(cx - u * 0.19, cy - u * 0.02, u * 0.38, u * 0.28), u * 0.05, w);
            arc(c, cx, cy - u * 0.02, u * 0.12, 180.0, 360.0, lw, w);
            c.line(cx - u * 0.12, cy - u * 0.02, cx - u * 0.12, cy - u * 0.08, lw, w);
            c.line(cx + u * 0.12, cy - u * 0.02, cx + u * 0.12, cy - u * 0.08, lw, w);
        }
        Widgets => {
            // four cards, one of them tilted into place
            let s = u * 0.2;
            for (dx, dy) in [(-1.0f32, -1.0f32), (0.1, -1.0), (-1.0, 0.1)] {
                c.stroke_rrect(Rect::new(cx + dx * s * 1.1 - if dx > 0.0 { 0.0 } else { 0.0 }, cy + dy * s * 1.1, s, s), u * 0.04, lw, w);
            }
            c.fill_rrect(Rect::new(cx + 0.1 * s * 1.1, cy + 0.1 * s * 1.1, s, s), u * 0.04, w);
        }
        Displays => {
            // a monitor: screen, stand and base
            c.stroke_rrect(Rect::new(cx - u * 0.27, cy - u * 0.24, u * 0.54, u * 0.36), u * 0.04, lw, w);
            c.line(cx, cy + u * 0.12, cx, cy + u * 0.23, lw, w);
            c.line(cx - u * 0.14, cy + u * 0.24, cx + u * 0.14, cy + u * 0.24, lw, w);
        }
        Network => {
            for (k, rad) in [0.13f32, 0.23, 0.33].iter().enumerate() {
                arc(c, cx, cy + u * 0.17, u * rad, 225.0, 315.0, lw, [255, 255, 255, 255 - k as u8 * 20]);
            }
            c.fill_circle(cx, cy + u * 0.17, u * 0.05, w);
        }
        Bluetooth => {
            let p = |x: f32, y: f32| (cx + x * u, cy + y * u);
            c.polyline(&[p(-0.16, -0.14), p(0.16, 0.14), p(0.0, 0.3), p(0.0, -0.3), p(0.16, -0.14), p(-0.16, 0.14)], lw, w);
        }
        Sound => {
            c.fill_rrect(Rect::new(cx - u * 0.28, cy - u * 0.09, u * 0.12, u * 0.18), u * 0.02, w);
            c.fill_poly(&[(cx - u * 0.17, cy - u * 0.09), (cx + u * 0.02, cy - u * 0.24), (cx + u * 0.02, cy + u * 0.24), (cx - u * 0.17, cy + u * 0.09)], w);
            arc(c, cx + u * 0.02, cy, u * 0.14, -50.0, 50.0, lw, w);
            arc(c, cx + u * 0.02, cy, u * 0.25, -50.0, 50.0, lw, [255, 255, 255, 215]);
        }
        Power => {
            c.stroke_rrect(Rect::new(cx - u * 0.3, cy - u * 0.15, u * 0.55, u * 0.3), u * 0.06, lw, w);
            c.fill_rrect(Rect::new(cx + u * 0.27, cy - u * 0.06, u * 0.06, u * 0.12), u * 0.02, w);
            c.fill_rrect(Rect::new(cx - u * 0.24, cy - u * 0.09, u * 0.32, u * 0.18), u * 0.03, w);
        }
        General => {
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                c.line(cx + a.cos() * u * 0.22, cy + a.sin() * u * 0.22, cx + a.cos() * u * 0.33, cy + a.sin() * u * 0.33, u * 0.09, w);
            }
            c.fill_circle(cx, cy, u * 0.24, w);
            c.fill_circle(cx, cy, u * 0.1, [120, 125, 140, 255]);
        }
        Appearance => {
            c.stroke_rrect(Rect::new(cx - u * 0.3, cy - u * 0.3, u * 0.6, u * 0.6), u * 0.3, lw, w);
            // right half filled
            let pts: Vec<(f32, f32)> = (0..=18).map(|i| {
                let a = (-90.0 + 10.0 * i as f32).to_radians();
                (cx + u * 0.3 * a.cos(), cy + u * 0.3 * a.sin())
            }).collect();
            c.fill_poly(&pts, w);
        }
        Glass => {
            let p = |x: f32, y: f32| (cx + x * u, cy + y * u);
            c.fill_poly(&[p(0.0, -0.33), p(0.27, -0.02), p(0.0, 0.3), p(-0.27, -0.02)], [255, 255, 255, 120]);
            c.polyline(&[p(0.0, -0.33), p(0.27, -0.02), p(0.0, 0.3), p(-0.27, -0.02), p(0.0, -0.33)], lw, w);
            c.polyline(&[p(-0.27, -0.02), p(0.27, -0.02)], lw * 0.7, [255, 255, 255, 200]);
        }
        Taskbar => {
            c.stroke_rrect(Rect::new(cx - u * 0.33, cy - u * 0.25, u * 0.66, u * 0.5), u * 0.07, lw * 0.9, [255, 255, 255, 200]);
            c.fill_rrect(Rect::new(cx - u * 0.27, cy + u * 0.06, u * 0.54, u * 0.12), u * 0.05, w);
            for k in 0..3 {
                c.fill_circle(cx - u * 0.15 + k as f32 * u * 0.15, cy + u * 0.12, u * 0.03, [90, 90, 210, 255]);
            }
        }
        Notifications => {
            c.fill_circle(cx, cy - u * 0.05, u * 0.22, w);
            c.fill_rrect(Rect::new(cx - u * 0.22, cy - u * 0.05, u * 0.44, u * 0.2), u * 0.04, w);
            c.fill_rrect(Rect::new(cx - u * 0.3, cy + u * 0.12, u * 0.6, u * 0.06), u * 0.03, w);
            c.fill_circle(cx, cy + u * 0.26, u * 0.06, w);
            c.fill_circle(cx, cy - u * 0.3, u * 0.04, w);
        }
        Accessibility => {
            c.fill_circle(cx, cy - u * 0.25, u * 0.07, w);
            c.line(cx - u * 0.3, cy - u * 0.1, cx + u * 0.3, cy - u * 0.1, lw, w);
            c.line(cx, cy - u * 0.1, cx, cy + u * 0.12, lw, w);
            c.line(cx, cy + u * 0.12, cx - u * 0.16, cy + u * 0.34, lw, w);
            c.line(cx, cy + u * 0.12, cx + u * 0.16, cy + u * 0.34, lw, w);
        }
        Software => {
            for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                c.fill_rrect(Rect::new(cx - u * 0.3 + i as f32 * u * 0.32, cy - u * 0.3 + j as f32 * u * 0.32, u * 0.28, u * 0.28), u * 0.07, if (i, j) == (1, 0) { [255, 255, 255, 160] } else { w });
            }
        }
    }
}

/// Recolour an icon with `tint`: keeps its shape, light and shadow, replaces the colours (a duotone toward the tint).
pub fn colorize(pm: &tiny_skia::Pixmap, tint: [u8; 3]) -> tiny_skia::Pixmap {
    let mut out = pm.clone();
    for p in out.data_mut().chunks_exact_mut(4) {
        let a = p[3] as f32 / 255.0;
        if a <= 0.0 {
            continue;
        }
        // premultiplied -> straight
        let (r, g, b) = (p[0] as f32 / a, p[1] as f32 / a, p[2] as f32 / a);
        let l = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
        // dark parts stay dark tint, light parts go toward white
        let ramp = |t: u8| {
            let t = t as f32;
            let v = if l < 0.5 { t * (0.35 + 1.3 * l) } else { t + (255.0 - t) * (l - 0.5) * 1.4 };
            (v.clamp(0.0, 255.0) * a) as u8
        };
        p[0] = ramp(tint[0]);
        p[1] = ramp(tint[1]);
        p[2] = ramp(tint[2]);
    }
    out
}

#[cfg(test)]
mod tint_tests {
    use super::*;

    #[test]
    fn colorize_keeps_shape_and_moves_colour_toward_the_tint() {
        let mut pm = tiny_skia::Pixmap::new(4, 1).unwrap();
        // opaque red, opaque white, half-transparent green, fully transparent
        pm.data_mut().copy_from_slice(&[255, 0, 0, 255, 255, 255, 255, 255, 0, 64, 0, 128, 0, 0, 0, 0]);
        let out = colorize(&pm, [40, 120, 255]);
        let d = out.data();
        assert_eq!([d[3], d[7], d[11], d[15]], [255, 255, 128, 0], "alpha (the shape) is untouched");
        assert!(d[2] > d[0] && d[2] > d[1], "red became blue-ish: {:?}", &d[0..4]);
        assert!(d[4] > 100 && d[6] >= d[4], "white stays light but leans blue: {:?}", &d[4..8]);
        assert_eq!(&d[12..16], &[0, 0, 0, 0]);
    }
}
