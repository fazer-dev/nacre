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
    Tasks,
    Photos,
    Viewer,
    Reader,
    Editor,
    Calendar,
    Markdown,
    Feedback,
    Software,
    Printer,
    Studio,
    Shield,
    Wave,
    Disc,
    Clipboard,
    Sync,
    Ssh,
    Remote,
    Keyring,
    Calculator,
    Clocks,
}

/// The icon of one of Glass's own applications, by desktop id or window app id.
pub fn for_app(id: &str) -> Option<Icon> {
    match id.strip_suffix(".desktop").unwrap_or(id) {
        "glass-files" => Some(Icon::Files),
        "glass-photos" => Some(Icon::Photos),
        "glass-viewer" => Some(Icon::Viewer),
        "glass-reader" => Some(Icon::Reader),
        "glass-editor" => Some(Icon::Editor),
        "glass-calendar" => Some(Icon::Calendar),
        "glass-markdown" => Some(Icon::Markdown),
        "glass-feedback" => Some(Icon::Feedback),
        "glass-software" => Some(Icon::Software),
        "glass-print" => Some(Icon::Printer),
        "glass-claude" => Some(Icon::Studio),
        "glass-firewall" => Some(Icon::Shield),
        "glass-sound-studio" => Some(Icon::Wave),
        "glass-iso-builder" => Some(Icon::Disc),
        "glass-sync" => Some(Icon::Sync),
        "glass-ssh" => Some(Icon::Ssh),
        "glass-keyring" => Some(Icon::Keyring),
        "glass-calc" => Some(Icon::Calculator),
        "glass-clocks" => Some(Icon::Clocks),
        "glass-welcome" => Some(Icon::Launcher),
        "glass-remote" => Some(Icon::Remote),
        _ => None,
    }
}

/// Draw an app tile icon filling `r`: gradient squircle with a white glyph.
/// How icons look: their own colours, or like iOS' icon modes.
pub mod style {
    pub const DEFAULT: u8 = 0;
    /// Every icon in shades of one colour on a dark tile.
    pub const TINTED: u8 = 1;
    /// White glyphs on a see-through glass tile.
    pub const CLEAR: u8 = 2;
    /// Their own colours, on dark tiles.
    pub const DARK: u8 = 3;
    pub const NAMES: [&str; 4] = ["Default", "Tinted", "Clear", "Dark"];
}

fn lum(c: [u8; 4]) -> f32 {
    (0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32) / 255.0
}
fn blend(a: [u8; 3], b: [u8; 3], k: f32) -> [u8; 3] {
    let m = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * k).round().clamp(0.0, 255.0) as u8;
    [m(0), m(1), m(2)]
}
/// The tile every icon sits on, in the current icon style. Returns (glyph colour, colour for details cut out of the glyph).
pub fn icon_tile(c: &mut Canvas, r: Rect, rad: f32, top: [u8; 4], bot: [u8; 4]) -> ([u8; 4], [u8; 4]) {
    let tint = c.icon_tint.unwrap_or([90, 160, 255]);
    let rgb = |v: [u8; 4]| [v[0], v[1], v[2]];
    let solid = |v: [u8; 3]| [v[0], v[1], v[2], 255];
    let (top, bot, glyph, detail, edge) = match c.icon_style {
        style::TINTED => {
            let (hi, lo) = (blend([30, 33, 46], tint, 0.22), blend([12, 14, 22], tint, 0.10));
            // brighter icons stay brighter, so neighbours remain distinguishable
            let glyph = blend(tint, [255, 255, 255], 0.18 + 0.35 * lum(top));
            (solid(hi), solid(lo), solid(glyph), solid(lo), [tint[0], tint[1], tint[2], 90])
        }
        style::CLEAR => ([255, 255, 255, 62], [255, 255, 255, 28], [255, 255, 255, 240], [120, 130, 160, 220], [255, 255, 255, 110]),
        style::DARK => (solid(blend([14, 16, 24], rgb(top), 0.20)), solid(blend([8, 9, 14], rgb(bot), 0.12)), solid(blend(rgb(top), [255, 255, 255], 0.12)), solid(blend([10, 11, 18], rgb(bot), 0.15)), [255, 255, 255, 40]),
        _ => (top, bot, [255, 255, 255, 235], bot, [255, 255, 255, 70]),
    };
    c.vgradient_rrect(r, rad, top, bot);
    c.stroke_rrect(r.inset(0.5), rad, 1.0, edge);
    (glyph, detail)
}
/// Recolour an installed app's own icon for the current style (it is then drawn on a tile by [`themed_icon`]).
pub fn restyle(pm: &tiny_skia::Pixmap, mode: u8, tint: [u8; 3]) -> tiny_skia::Pixmap {
    let mut out = pm.clone();
    if mode == style::DEFAULT {
        return out;
    }
    // stretch the icon's own brightness range, so dark and flat logos stay readable
    let luminance = |p: &[u8]| {
        let a = p[3] as f32;
        (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / a.max(1.0)
    };
    let (mut lo, mut hi) = (1.0f32, 0.0f32);
    for p in pm.data().chunks_exact(4).filter(|p| p[3] > 127) {
        let l = luminance(p);
        lo = lo.min(l);
        hi = hi.max(l);
    }
    let span = (hi - lo).max(0.25);
    for p in out.data_mut().chunks_exact_mut(4) {
        if p[3] == 0 {
            continue;
        }
        let a = p[3] as f32 / 255.0;
        let l = ((luminance(p) - lo) / span).clamp(0.0, 1.0);
        let col: [f32; 3] = match mode {
            style::TINTED => {
                let (from, to) = (blend(tint, [10, 12, 20], 0.25), blend(tint, [255, 255, 255], 0.8));
                let v = blend(from, to, l);
                [v[0] as f32, v[1] as f32, v[2] as f32]
            }
            style::CLEAR => [150.0 + 105.0 * l; 3],
            _ => [p[0] as f32 / a * 0.85, p[1] as f32 / a * 0.85, p[2] as f32 / a * 0.85],
        };
        for k in 0..3 {
            p[k] = (col[k] * a).clamp(0.0, 255.0) as u8;
        }
    }
    out
}
/// An installed app's icon (already passed through [`restyle`]): as it is, or on the style's tile.
pub fn themed_icon(c: &mut Canvas, r: Rect, pm: &tiny_skia::Pixmap) {
    if c.icon_style == style::DEFAULT {
        c.draw_image_fit(r, pm);
    } else {
        icon_tile(c, r, r.w * 0.26, [150, 160, 190, 255], [90, 100, 130, 255]);
        c.draw_image_fit(r.inset(r.w * 0.16), pm);
    }
}

/// The desktop's own apps can be given another icon, like any other app ("Change icon…").
fn chosen_instead(icon: Icon) -> Option<String> {
    let key = match icon {
        Icon::Settings => "app:glass:settings",
        Icon::Notes => "app:glass:notes",
        Icon::Tasks => "app:glass:tasks",
        Icon::Clipboard => "app:glass:clipboard",
        _ => return None,
    };
    crate::glyphs::chosen(key)
}

pub fn app_icon(c: &mut Canvas, r: Rect, icon: Icon) {
    if let Some(choice) = chosen_instead(icon) {
        return crate::glyphs::tile(c, r, &choice);
    }
    let (top, bot) = match icon {
        Icon::Launcher => ([120, 130, 160, 255], [60, 68, 96, 255]),
        Icon::Settings => ([160, 168, 190, 255], [84, 92, 118, 255]),
        Icon::Notes => ([255, 214, 102, 255], [240, 150, 60, 255]),
        Icon::Files => ([96, 190, 255, 255], [48, 110, 230, 255]),
        Icon::Generic => ([110, 214, 190, 255], [40, 140, 150, 255]),
        Icon::Tasks => ([60, 214, 140, 255], [16, 120, 130, 255]),
        Icon::Photos => ([255, 138, 128, 255], [190, 70, 190, 255]),
        Icon::Viewer => ([150, 130, 255, 255], [70, 70, 200, 255]),
        Icon::Reader => ([110, 214, 208, 255], [24, 120, 150, 255]),
        Icon::Editor => ([92, 104, 140, 255], [30, 36, 60, 255]),
        Icon::Calendar => ([255, 122, 108, 255], [196, 52, 84, 255]),
        Icon::Markdown => ([150, 190, 120, 255], [46, 112, 84, 255]),
        Icon::Feedback => ([255, 184, 76, 255], [222, 96, 40, 255]),
        Icon::Software => ([112, 168, 255, 255], [86, 70, 210, 255]),
        Icon::Printer => ([150, 170, 185, 255], [64, 82, 104, 255]),
        Icon::Studio => ([244, 160, 118, 255], [176, 84, 56, 255]),
        Icon::Shield => ([255, 150, 110, 255], [204, 64, 62, 255]),
        Icon::Wave => ([255, 128, 176, 255], [156, 62, 190, 255]),
        Icon::Disc => ([130, 220, 210, 255], [46, 104, 168, 255]),
        Icon::Clipboard => ([168, 150, 255, 255], [92, 70, 196, 255]),
        Icon::Sync => ([96, 208, 250, 255], [30, 112, 214, 255]),
        Icon::Ssh => ([86, 214, 160, 255], [20, 108, 108, 255]),
        Icon::Remote => ([174, 140, 255, 255], [74, 62, 190, 255]),
        Icon::Keyring => ([255, 214, 110, 255], [214, 140, 30, 255]),
        Icon::Calculator => ([255, 168, 96, 255], [226, 84, 40, 255]),
        Icon::Clocks => ([120, 200, 255, 255], [40, 96, 214, 255]),
    };
    let (white, detail) = icon_tile(c, r, r.w * 0.26, top, bot);
    let (cx, cy, u) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w);
    match icon {
        Icon::Sync => {
            // a cloud with two arrows chasing round inside it
            c.fill_circle(cx - u * 0.14, cy + u * 0.03, u * 0.17, white);
            c.fill_circle(cx + u * 0.06, cy - u * 0.07, u * 0.22, white);
            c.fill_circle(cx + u * 0.19, cy + u * 0.08, u * 0.13, white);
            c.fill_rrect(Rect::new(cx - u * 0.31, cy + u * 0.03, u * 0.62, u * 0.18), u * 0.09, white);
            let turn = |from: f32, to: f32| -> Vec<(f32, f32)> { (0..=10).map(|i| { let a = (from + (to - from) * i as f32 / 10.0).to_radians(); (cx + u * 0.01 + u * 0.12 * a.cos(), cy + u * 0.04 + u * 0.12 * a.sin()) }).collect() };
            for (from, to) in [(200.0f32, 330.0f32), (20.0, 150.0)] {
                let arc = turn(from, to);
                c.polyline(&arc, u * 0.045, detail);
                let (x, y) = arc[arc.len() - 1];
                let a = (to + 90.0).to_radians();
                let (dx, dy) = (a.cos(), a.sin());
                c.fill_poly(&[(x + dx * u * 0.075, y + dy * u * 0.075), (x - dy * u * 0.055, y + dx * u * 0.055), (x + dy * u * 0.055, y - dx * u * 0.055)], detail);
            }
        }
        Icon::Ssh => {
            // a window with a prompt, and a key's ring at its corner
            let w = Rect::new(cx - u * 0.31, cy - u * 0.25, u * 0.62, u * 0.46);
            c.fill_rrect(w, u * 0.08, white);
            c.polyline(&[(cx - u * 0.2, cy - u * 0.12), (cx - u * 0.09, cy - u * 0.02), (cx - u * 0.2, cy + u * 0.08)], u * 0.055, detail);
            c.line(cx - u * 0.02, cy + u * 0.09, cx + u * 0.14, cy + u * 0.09, u * 0.055, detail);
            c.fill_circle(cx + u * 0.22, cy + u * 0.2, u * 0.14, detail);
            c.fill_circle(cx + u * 0.22, cy + u * 0.2, u * 0.1, white);
            c.fill_circle(cx + u * 0.22, cy + u * 0.2, u * 0.045, detail);
        }
        Icon::Clocks => {
            // a round face with two hands
            c.fill_circle(cx, cy, u * 0.3, white);
            c.line(cx, cy, cx, cy - u * 0.19, u * 0.05, detail);
            c.line(cx, cy, cx + u * 0.14, cy + u * 0.06, u * 0.05, detail);
            c.fill_circle(cx, cy, u * 0.04, detail);
        }
        Icon::Calculator => {
            // a display above a grid of four keys
            c.fill_rrect(Rect::new(cx - u * 0.28, cy - u * 0.3, u * 0.56, u * 0.18), u * 0.05, white);
            for (dx, dy) in [(-0.28, -0.04), (0.02, -0.04), (-0.28, 0.17), (0.02, 0.17)] {
                c.fill_rrect(Rect::new(cx + u * dx, cy + u * dy, u * 0.26, u * 0.16), u * 0.04, white);
            }
        }
        Icon::Keyring => {
            // a key: a ring with a hole, a shaft and two teeth
            c.fill_circle(cx - u * 0.15, cy, u * 0.17, white);
            c.fill_circle(cx - u * 0.15, cy, u * 0.07, detail);
            c.fill_rrect(Rect::new(cx - u * 0.01, cy - u * 0.04, u * 0.34, u * 0.08), u * 0.03, white);
            c.fill_rrect(Rect::new(cx + u * 0.17, cy + u * 0.02, u * 0.06, u * 0.15), u * 0.02, white);
            c.fill_rrect(Rect::new(cx + u * 0.26, cy + u * 0.02, u * 0.06, u * 0.11), u * 0.02, white);
        }
        Icon::Remote => {
            // a screen on its stand, with signal reaching out of it
            let screen = Rect::new(cx - u * 0.31, cy - u * 0.24, u * 0.62, u * 0.4);
            c.fill_rrect(screen, u * 0.07, white);
            c.fill_rrect(Rect::new(cx - u * 0.04, cy + u * 0.15, u * 0.08, u * 0.1), u * 0.01, white);
            c.fill_rrect(Rect::new(cx - u * 0.16, cy + u * 0.23, u * 0.32, u * 0.06), u * 0.03, white);
            let (ox, oy) = (cx - u * 0.17, cy + u * 0.07);
            c.fill_circle(ox, oy, u * 0.04, detail);
            for k in [0.13f32, 0.24] {
                let arc: Vec<(f32, f32)> = (0..=10).map(|i| { let a = (-90.0 + 90.0 * i as f32 / 10.0f32).to_radians(); (ox + u * k * a.cos(), oy + u * k * a.sin()) }).collect();
                c.polyline(&arc, u * 0.05, detail);
            }
        }
        Icon::Clipboard => {
            // a board with its clip, and lines of what was copied
            c.fill_rrect(Rect::new(cx - u * 0.23, cy - u * 0.21, u * 0.46, u * 0.5), u * 0.07, white);
            c.fill_rrect(Rect::new(cx - u * 0.13, cy - u * 0.29, u * 0.26, u * 0.15), u * 0.05, white);
            c.line(cx - u * 0.07, cy - u * 0.22, cx + u * 0.07, cy - u * 0.22, u * 0.045, detail);
            for (k, w) in [0.26f32, 0.26, 0.17].into_iter().enumerate() {
                let y = cy - u * 0.03 + k as f32 * u * 0.1;
                c.line(cx - u * 0.13, y, cx - u * 0.13 + u * w, y, u * 0.045, detail);
            }
        }
        Icon::Disc => {
            // a disc with its hub, and a plus: an image to be made
            c.fill_circle(cx - u * 0.03, cy - u * 0.03, u * 0.27, white);
            c.fill_circle(cx - u * 0.03, cy - u * 0.03, u * 0.095, detail);
            c.fill_circle(cx - u * 0.03, cy - u * 0.03, u * 0.045, white);
            c.fill_circle(cx + u * 0.18, cy + u * 0.18, u * 0.14, detail);
            c.line(cx + u * 0.1, cy + u * 0.18, cx + u * 0.26, cy + u * 0.18, u * 0.05, white);
            c.line(cx + u * 0.18, cy + u * 0.1, cx + u * 0.18, cy + u * 0.26, u * 0.05, white);
        }
        Icon::Wave => {
            for (k, h) in [0.14f32, 0.34, 0.52, 0.28, 0.16].into_iter().enumerate() {
                let x = cx + (k as f32 - 2.0) * u * 0.13;
                c.fill_rrect(Rect::new(x - u * 0.04, cy - h * u / 2.0, u * 0.08, h * u), u * 0.04, white);
            }
        }
        Icon::Shield => {
            let at = |x: f32, y: f32| (cx + x * u, cy + y * u);
            c.fill_poly(&[at(0.0, -0.3), at(0.25, -0.2), at(0.23, 0.07), at(0.14, 0.2), at(0.0, 0.3), at(-0.14, 0.2), at(-0.23, 0.07), at(-0.25, -0.2)], white);
            c.polyline(&[at(-0.1, 0.0), at(-0.025, 0.08), at(0.11, -0.08)], u * 0.065, detail);
        }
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
            c.fill_circle(cx, cy, u * 0.09, detail);
        }
        Icon::Notes => {
            c.fill_rrect(Rect::new(cx - u * 0.2, cy - u * 0.26, u * 0.4, u * 0.52), u * 0.05, white);
            for i in 0..3 {
                c.line(cx - u * 0.12, cy - u * 0.12 + i as f32 * u * 0.12, cx + u * 0.12, cy - u * 0.12 + i as f32 * u * 0.12, u * 0.035, detail);
            }
        }
        Icon::Generic => {
            c.fill_rrect(Rect::new(cx - u * 0.27, cy - u * 0.22, u * 0.54, u * 0.44), u * 0.06, white);
            c.fill_rrect(Rect::new(cx - u * 0.27, cy - u * 0.22, u * 0.54, u * 0.1), u * 0.04, detail);
        }
        Icon::Tasks => {
            let pts: Vec<(f32, f32)> = [(-0.3, 0.08), (-0.14, 0.08), (-0.05, -0.2), (0.06, 0.22), (0.14, -0.02), (0.3, -0.02)].iter().map(|(x, y)| (cx + x * u, cy + y * u)).collect();
            c.polyline(&pts, u * 0.075, white);
        }
        Icon::Photos => {
            // a landscape: sun and two hills in a frame
            c.fill_rrect(Rect::new(cx - u * 0.29, cy - u * 0.24, u * 0.58, u * 0.48), u * 0.08, white);
            c.fill_circle(cx + u * 0.12, cy - u * 0.09, u * 0.065, detail);
            c.fill_poly(&[(cx - u * 0.24, cy + u * 0.18), (cx - u * 0.08, cy - u * 0.05), (cx + u * 0.06, cy + u * 0.18)], detail);
            c.fill_poly(&[(cx - u * 0.04, cy + u * 0.18), (cx + u * 0.11, cy + u * 0.02), (cx + u * 0.24, cy + u * 0.18)], detail);
        }
        Icon::Viewer => {
            // a magnifying glass over a picture
            c.stroke_rrect(Rect::new(cx - u * 0.25, cy - u * 0.27, u * 0.38, u * 0.38), u * 0.19, u * 0.075, white);
            c.line(cx + u * 0.08, cy + u * 0.06, cx + u * 0.25, cy + u * 0.25, u * 0.1, white);
            c.fill_poly(&[(cx - u * 0.16, cy - u * 0.02), (cx - u * 0.07, cy - u * 0.16), (cx + u * 0.04, cy - u * 0.02)], white);
        }
        Icon::Reader => {
            // an open book
            c.fill_poly(&[(cx - u * 0.29, cy - u * 0.2), (cx - u * 0.025, cy - u * 0.13), (cx - u * 0.025, cy + u * 0.25), (cx - u * 0.29, cy + u * 0.17)], white);
            c.fill_poly(&[(cx + u * 0.29, cy - u * 0.2), (cx + u * 0.025, cy - u * 0.13), (cx + u * 0.025, cy + u * 0.25), (cx + u * 0.29, cy + u * 0.17)], white);
            for k in 0..3 {
                let y = cy - u * 0.07 + k as f32 * u * 0.09;
                c.line(cx - u * 0.23, y - u * 0.015, cx - u * 0.09, y + u * 0.022, u * 0.028, detail);
                c.line(cx + u * 0.23, y - u * 0.015, cx + u * 0.09, y + u * 0.022, u * 0.028, detail);
            }
        }
        Icon::Editor => {
            // angle brackets and a slash
            let w = u * 0.07;
            c.line(cx - u * 0.15, cy - u * 0.17, cx - u * 0.3, cy, w, white);
            c.line(cx - u * 0.3, cy, cx - u * 0.15, cy + u * 0.17, w, white);
            c.line(cx + u * 0.15, cy - u * 0.17, cx + u * 0.3, cy, w, white);
            c.line(cx + u * 0.3, cy, cx + u * 0.15, cy + u * 0.17, w, white);
            c.line(cx + u * 0.07, cy - u * 0.22, cx - u * 0.07, cy + u * 0.22, w, white);
        }
        Icon::Calendar => {
            // a page with a heading strip, two rings and rows of days
            c.fill_rrect(Rect::new(cx - u * 0.28, cy - u * 0.22, u * 0.56, u * 0.48), u * 0.08, white);
            c.line(cx - u * 0.22, cy - u * 0.06, cx + u * 0.22, cy - u * 0.06, u * 0.045, detail);
            for x in [-0.13f32, 0.13] {
                c.line(cx + u * x, cy - u * 0.29, cx + u * x, cy - u * 0.17, u * 0.07, white);
            }
            for row in 0..2 {
                for col in 0..3 {
                    c.fill_circle(cx + (col as f32 - 1.0) * u * 0.14, cy + u * 0.05 + row as f32 * u * 0.11, u * 0.034, detail);
                }
            }
        }
        Icon::Markdown => {
            // the M with a downward arrow
            let w = u * 0.07;
            c.line(cx - u * 0.29, cy + u * 0.16, cx - u * 0.29, cy - u * 0.16, w, white);
            c.line(cx - u * 0.29, cy - u * 0.16, cx - u * 0.16, cy, w, white);
            c.line(cx - u * 0.16, cy, cx - u * 0.03, cy - u * 0.16, w, white);
            c.line(cx - u * 0.03, cy - u * 0.16, cx - u * 0.03, cy + u * 0.16, w, white);
            c.line(cx + u * 0.19, cy - u * 0.16, cx + u * 0.19, cy + u * 0.1, w, white);
            c.fill_poly(&[(cx + u * 0.07, cy + u * 0.04), (cx + u * 0.31, cy + u * 0.04), (cx + u * 0.19, cy + u * 0.2)], white);
        }
        Icon::Feedback => {
            // a speech bubble with an exclamation mark
            c.fill_rrect(Rect::new(cx - u * 0.29, cy - u * 0.24, u * 0.58, u * 0.4), u * 0.14, white);
            c.fill_poly(&[(cx - u * 0.14, cy + u * 0.13), (cx - u * 0.2, cy + u * 0.29), (cx + u * 0.04, cy + u * 0.14)], white);
            c.line(cx, cy - u * 0.15, cx, cy - u * 0.02, u * 0.075, detail);
            c.fill_circle(cx, cy + u * 0.075, u * 0.043, detail);
        }
        Icon::Software => {
            // a shopping bag with a downward arrow
            c.fill_rrect(Rect::new(cx - u * 0.26, cy - u * 0.15, u * 0.52, u * 0.43), u * 0.08, white);
            c.polyline(&[(cx - u * 0.12, cy - u * 0.14), (cx - u * 0.1, cy - u * 0.27), (cx + u * 0.1, cy - u * 0.27), (cx + u * 0.12, cy - u * 0.14)], u * 0.055, white);
            c.line(cx, cy - u * 0.05, cx, cy + u * 0.14, u * 0.07, detail);
            c.polyline(&[(cx - u * 0.1, cy + u * 0.06), (cx, cy + u * 0.16), (cx + u * 0.1, cy + u * 0.06)], u * 0.065, detail);
        }
        Icon::Studio => {
            c.polyline(&[(cx - u * 0.24, cy - u * 0.16), (cx - u * 0.05, cy), (cx - u * 0.24, cy + u * 0.16)], u * 0.085, white);
            c.line(cx + u * 0.03, cy + u * 0.19, cx + u * 0.26, cy + u * 0.19, u * 0.085, white);
            c.fill_circle(cx + u * 0.17, cy - u * 0.15, u * 0.07, white);
        }
        Icon::Printer => {
            c.fill_rrect(Rect::new(cx - u * 0.17, cy - u * 0.29, u * 0.34, u * 0.2), u * 0.03, white);
            c.fill_rrect(Rect::new(cx - u * 0.3, cy - u * 0.12, u * 0.6, u * 0.3), u * 0.07, white);
            c.fill_rrect(Rect::new(cx - u * 0.18, cy + u * 0.05, u * 0.36, u * 0.24), u * 0.025, white);
            c.line(cx - u * 0.18, cy + u * 0.05, cx + u * 0.18, cy + u * 0.05, u * 0.03, detail);
            for k in 0..2 {
                let y = cy + u * 0.13 + k as f32 * u * 0.08;
                c.line(cx - u * 0.1, y, cx + u * 0.1, y, u * 0.03, detail);
            }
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
    Printer,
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
        Printer => ([150, 170, 185, 255], [64, 82, 104, 255]),
    };
    let (glyph, deep) = icon_tile(c, r, r.w * 0.24, top, bot);
    let (cx, cy, u) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w);
    let w = glyph;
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
        Printer => {
            c.stroke_rrect(Rect::new(cx - u * 0.15, cy - u * 0.28, u * 0.3, u * 0.18), u * 0.03, lw, w);
            c.fill_rrect(Rect::new(cx - u * 0.28, cy - u * 0.11, u * 0.56, u * 0.26), u * 0.06, w);
            c.stroke_rrect(Rect::new(cx - u * 0.15, cy + u * 0.08, u * 0.3, u * 0.2), u * 0.02, lw, w);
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
            // the "universal access" figure, solid and rounded, standing on a white disc
            c.fill_circle(cx, cy, u * 0.375, w);
            let at = |x: f32, y: f32| (cx + x * u, cy + y * u);
            c.fill_circle(cx, cy - u * 0.2, u * 0.082, deep);
            // arms, body and legs as one shape, with round hands and feet
            c.fill_poly(&[at(-0.235, -0.125), at(-0.085, -0.095), at(0.085, -0.095), at(0.235, -0.125), at(0.255, -0.045), at(0.095, -0.005), at(0.095, 0.06), at(0.17, 0.235), at(0.085, 0.27), at(0.0, 0.1), at(-0.085, 0.27), at(-0.17, 0.235), at(-0.095, 0.06), at(-0.095, -0.005), at(-0.255, -0.045)], deep);
            for (x, y, rad) in [(-0.243, -0.085, 0.042), (0.243, -0.085, 0.042), (-0.127, 0.252, 0.047), (0.127, 0.252, 0.047)] {
                c.fill_circle(cx + x * u, cy + y * u, rad * u, deep);
            }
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
