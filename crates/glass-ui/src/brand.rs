//! The Glass mark: two overlapping panes of glass with a "G" cut through them, and the wordmark. One drawing used by the
//! taskbar button, the installer, the About page and the login and lock screens, so the brand is the same everywhere.
use crate::icons::icon_tile;
use crate::{Canvas, Rect};

/// The brand colours (indigo to sky).
pub const TOP: [u8; 4] = [122, 108, 255, 255];
pub const BOTTOM: [u8; 4] = [38, 168, 236, 255];

fn arc(c: &mut Canvas, cx: f32, cy: f32, r: f32, from: f32, to: f32, w: f32, col: [u8; 4]) {
    let n = 40;
    let pts: Vec<(f32, f32)> = (0..=n).map(|i| {
        let a = (from + (to - from) * i as f32 / n as f32).to_radians();
        (cx + r * a.cos(), cy + r * a.sin())
    }).collect();
    c.polyline(&pts, w, col);
    // round ends
    for p in [pts[0], pts[n]] {
        c.fill_circle(p.0, p.1, w / 2.0, col);
    }
}

/// The mark filling the square `r`. Follows the icon style (tinted, clear, dark) like every other icon.
pub fn mark(c: &mut Canvas, r: Rect) {
    let u = r.w;
    let (glyph, _) = icon_tile(c, r, u * 0.28, TOP, BOTTOM);
    // the back pane, peeking out up and to the right
    c.fill_rrect(Rect::new(r.x + u * 0.36, r.y + u * 0.10, u * 0.54, u * 0.54), u * 0.17, [255, 255, 255, 40]);
    // the front pane's sheen across the top
    c.fill_rrect(Rect::new(r.x + u * 0.07, r.y + u * 0.06, u * 0.86, u * 0.30), u * 0.15, [255, 255, 255, 34]);
    // the G
    let (cx, cy, rad, w) = (r.x + u * 0.50, r.y + u * 0.52, u * 0.235, u * 0.115);
    arc(c, cx, cy, rad, 0.0, 315.0, w, glyph);
    c.line(cx + u * 0.02, cy, cx + rad, cy, w, glyph);
    c.fill_circle(cx + u * 0.02, cy, w / 2.0, glyph);
}

/// The mark with "Glass" (and an optional second word) beside it, `h` tall, left edge at `x`, centred on `cy`.
/// Returns the width used.
pub fn lockup(c: &mut Canvas, x: f32, cy: f32, h: f32, suffix: &str, ink: [u8; 4], dim: [u8; 4]) -> f32 {
    mark(c, Rect::new(x, cy - h / 2.0, h, h));
    let size = h * 0.62;
    let mut at = x + h * 1.3;
    at += c.text(at, cy + size * 0.36, "Glass", size, true, ink);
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
            let px = |x: f32, y: f32| { let i = ((y as u32 * s as u32 + x as u32) * 4) as usize; [c.pm.data()[i], c.pm.data()[i + 1], c.pm.data()[i + 2], c.pm.data()[i + 3]] };
            assert!(px(s * 0.5, s * 0.5)[3] == 255, "opaque tile");
            // the G's bar is light, the middle of the opening beside it is the tile colour
            assert!(px(s * 0.62, s * 0.52)[0] > 200, "{s}: bar {:?}", px(s * 0.62, s * 0.52));
        }
    }
    #[test]
    fn export_logo() {
        let Ok(dir) = std::env::var("GLASS_LOGO_OUT") else { return };
        for s in [64u32, 256, 512] {
            let mut c = Canvas::new(s, s);
            mark(&mut c, Rect::new(0.0, 0.0, s as f32, s as f32));
            c.save_png(&std::path::Path::new(&dir).join(format!("glass-logo-{s}.png"))).unwrap();
        }
        let mut c = Canvas::new(640, 200);
        c.fill_rrect(Rect::new(0.0, 0.0, 640.0, 200.0), 0.0, [18, 20, 34, 255]);
        lockup(&mut c, 60.0, 100.0, 96.0, "OS", [255, 255, 255, 255], [180, 188, 210, 255]);
        c.save_png(&std::path::Path::new(&dir).join("glass-lockup.png")).unwrap();
    }
}
