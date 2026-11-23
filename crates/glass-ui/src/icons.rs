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
