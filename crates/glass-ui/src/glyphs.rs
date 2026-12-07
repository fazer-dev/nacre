//! Glass's own icon set for folders, applications and shortcuts: original drawings in a choice of colours, and the
//! record of which icon the user gave to what.
//!
//! A choice is written "name:colour" ("star:blue"). Choices are kept in `icons.json` in the configuration folder, under
//! a file's full path or `app:<desktop id>`.
use crate::canvas::Canvas;
use crate::Rect;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

pub const NAMES: [&str; 84] = [
    "folder", "star", "heart", "home", "work", "school", "document", "book", "code", "terminal", "music", "headphones", "microphone", "film", "camera", "picture", "palette", "brush", "game", "dice",
    "download", "upload", "cloud", "globe", "link", "mail", "chat", "phone", "bell", "calendar", "clock", "chart", "money", "cart", "gift", "lock", "key", "shield", "user", "users",
    "gear", "wrench", "bolt", "flask", "rocket", "coffee", "leaf", "sun", "moon", "car", "plane", "pin", "flag", "bookmark", "trash", "archive", "disk", "printer", "wifi", "check",
    "sparkle", "compass", "puzzle", "monitor", "speaker", "pen", "calculator", "map", "bug", "database", "fire", "drop", "target", "grid", "list", "play", "atom", "crown", "diamond", "cube", "anchor", "bulb", "mountain", "eye",
];
/// (name, colour)
pub const COLORS: [(&str, [u8; 3]); 9] = [("blue", [60, 140, 240]), ("teal", [32, 168, 168]), ("green", [62, 168, 92]), ("yellow", [226, 168, 30]), ("orange", [232, 118, 40]), ("red", [214, 70, 80]), ("pink", [214, 86, 156]), ("purple", [132, 96, 214]), ("gray", [108, 118, 136])];

/// The parts of a choice, if both exist.
pub fn parse(choice: &str) -> Option<(&'static str, [u8; 3])> {
    let (name, colour) = choice.split_once(':').unwrap_or((choice, "blue"));
    Some((*NAMES.iter().find(|n| **n == name)?, COLORS.iter().find(|c| c.0 == colour)?.1))
}

fn mix(c: [u8; 3], to: u8, k: f32) -> [u8; 4] {
    let m = |v: u8| (v as f32 + (to as f32 - v as f32) * k) as u8;
    [m(c[0]), m(c[1]), m(c[2]), 255]
}

/// An app-style icon: the glyph in white on a coloured rounded square.
pub fn tile(c: &mut Canvas, r: Rect, choice: &str) {
    let Some((name, colour)) = parse(choice) else { return };
    c.fill_rrect(r, r.w * 0.26, mix(colour, 255, 0.12));
    c.fill_rrect(Rect::new(r.x, r.y + r.h * 0.45, r.w, r.h * 0.55), r.w * 0.26, [colour[0], colour[1], colour[2], 255]);
    c.fill_rrect(Rect::new(r.x, r.y + r.h * 0.42, r.w, r.h * 0.2), 0.0, [colour[0], colour[1], colour[2], 180]);
    glyph(c, Rect::new(r.x + r.w * 0.08, r.y + r.h * 0.08, r.w * 0.84, r.h * 0.84), name, [255, 255, 255, 255], [colour[0], colour[1], colour[2], 255]);
}

/// A folder in the chosen colour carrying the glyph (a plain one for "folder").
pub fn folder(c: &mut Canvas, r: Rect, choice: &str) {
    let Some((name, colour)) = parse(choice) else { return };
    let u = r.w.min(r.h);
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    c.fill_rrect(Rect::new(cx - u * 0.45, cy - u * 0.36, u * 0.38, u * 0.2), u * 0.06, mix(colour, 0, 0.18));
    c.fill_rrect(Rect::new(cx - u * 0.45, cy - u * 0.27, u * 0.9, u * 0.64), u * 0.09, [colour[0], colour[1], colour[2], 255]);
    // the mark would be a smudge on the smallest icons
    if name != "folder" && u >= 22.0 {
        glyph(c, Rect::new(cx - u * 0.27, cy - u * 0.22, u * 0.54, u * 0.54), name, [255, 255, 255, 240], [colour[0], colour[1], colour[2], 255]);
    }
}

/// Draw the shape `name` filling `r`; `bg` colours details cut out of it.
pub fn glyph(c: &mut Canvas, r: Rect, name: &str, ink: [u8; 4], bg: [u8; 4]) {
    let u = r.w.min(r.h);
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let p = |x: f32, y: f32| (cx + x * u, cy + y * u);
    let w = u * 0.085;
    macro_rules! line { ($a:expr, $b:expr, $c:expr, $d:expr) => { c.line(p($a, $b).0, p($a, $b).1, p($c, $d).0, p($c, $d).1, w, ink) }; }
    macro_rules! poly { ($($x:expr, $y:expr);+) => { c.fill_poly(&[$(p($x, $y)),+], ink) }; }
    macro_rules! rect { ($x:expr, $y:expr, $w:expr, $h:expr, $rad:expr) => { c.fill_rrect(Rect::new(p($x, $y).0, p($x, $y).1, $w * u, $h * u), $rad * u, ink) }; }
    macro_rules! cut { ($x:expr, $y:expr, $w:expr, $h:expr, $rad:expr) => { c.fill_rrect(Rect::new(p($x, $y).0, p($x, $y).1, $w * u, $h * u), $rad * u, bg) }; }
    macro_rules! dot { ($x:expr, $y:expr, $r:expr) => { c.fill_circle(p($x, $y).0, p($x, $y).1, $r * u, ink) }; }
    macro_rules! hole { ($x:expr, $y:expr, $r:expr) => { c.fill_circle(p($x, $y).0, p($x, $y).1, $r * u, bg) }; }
    macro_rules! ring { ($x:expr, $y:expr, $r:expr) => { c.stroke_rrect(Rect::new(p($x - $r, $y - $r).0, p($x - $r, $y - $r).1, 2.0 * $r * u, 2.0 * $r * u), $r * u, w, ink) }; }
    macro_rules! path { ($($x:expr, $y:expr);+) => { c.polyline(&[$(p($x, $y)),+], w, ink) }; }
    match name {
        "folder" => {
            rect!(-0.34, -0.27, 0.28, 0.16, 0.05);
            rect!(-0.34, -0.19, 0.68, 0.46, 0.07);
        }
        "star" => {
            let pts: Vec<(f32, f32)> = (0..10).map(|k| { let a = k as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2; let rr = if k % 2 == 0 { 0.38 } else { 0.165 }; p(a.cos() * rr, a.sin() * rr + 0.02) }).collect();
            c.fill_poly(&pts, ink);
        }
        "heart" => {
            dot!(-0.16, -0.11, 0.18);
            dot!(0.16, -0.11, 0.18);
            poly!(-0.325, -0.04; 0.325, -0.04; 0.0, 0.32);
        }
        "home" => {
            poly!(-0.38, -0.02; 0.0, -0.36; 0.38, -0.02);
            rect!(-0.26, -0.06, 0.52, 0.36, 0.04);
            cut!(-0.07, 0.08, 0.14, 0.22, 0.02);
        }
        "work" => {
            c.stroke_rrect(Rect::new(p(-0.14, -0.31).0, p(-0.14, -0.31).1, 0.28 * u, 0.2 * u), 0.05 * u, w, ink);
            rect!(-0.36, -0.18, 0.72, 0.48, 0.08);
            cut!(-0.36, 0.0, 0.72, 0.045, 0.0);
        }
        "school" => {
            poly!(-0.42, -0.1; 0.0, -0.3; 0.42, -0.1; 0.0, 0.1);
            poly!(-0.24, 0.03; 0.0, 0.15; 0.24, 0.03; 0.24, 0.22; 0.0, 0.31; -0.24, 0.22);
            line!(0.36, -0.08, 0.36, 0.18);
        }
        "document" => {
            poly!(-0.25, -0.36; 0.1, -0.36; 0.27, -0.19; 0.27, 0.36; -0.25, 0.36);
            for y in [-0.06, 0.08, 0.22] {
                cut!(-0.15, y, 0.32, 0.055, 0.02);
            }
        }
        "book" => {
            poly!(-0.37, -0.27; -0.03, -0.18; -0.03, 0.32; -0.37, 0.22);
            poly!(0.37, -0.27; 0.03, -0.18; 0.03, 0.32; 0.37, 0.22);
        }
        "code" => {
            path!(-0.18, -0.2; -0.38, 0.0; -0.18, 0.2);
            path!(0.18, -0.2; 0.38, 0.0; 0.18, 0.2);
            line!(0.08, -0.27, -0.08, 0.27);
        }
        "terminal" => {
            rect!(-0.38, -0.3, 0.76, 0.6, 0.09);
            c.polyline(&[p(-0.24, -0.12), p(-0.1, 0.0), p(-0.24, 0.12)], w, bg);
            c.line(p(0.0, 0.14).0, p(0.0, 0.14).1, p(0.2, 0.14).0, p(0.2, 0.14).1, w, bg);
        }
        "music" => {
            line!(-0.12, -0.24, -0.12, 0.22);
            line!(0.26, -0.32, 0.26, 0.14);
            poly!(-0.16, -0.26; 0.3, -0.38; 0.3, -0.24; -0.16, -0.12);
            dot!(-0.23, 0.23, 0.12);
            dot!(0.15, 0.15, 0.12);
        }
        "headphones" => {
            path!(-0.3, 0.12; -0.3, -0.06; -0.22, -0.24; 0.0, -0.31; 0.22, -0.24; 0.3, -0.06; 0.3, 0.12);
            rect!(-0.37, 0.02, 0.18, 0.3, 0.07);
            rect!(0.19, 0.02, 0.18, 0.3, 0.07);
        }
        "microphone" => {
            rect!(-0.12, -0.37, 0.24, 0.46, 0.12);
            path!(-0.24, -0.04; -0.2, 0.1; -0.08, 0.19; 0.08, 0.19; 0.2, 0.1; 0.24, -0.04);
            line!(0.0, 0.2, 0.0, 0.34);
            line!(-0.14, 0.35, 0.14, 0.35);
        }
        "film" => {
            rect!(-0.37, -0.3, 0.74, 0.6, 0.06);
            for k in 0..4 {
                let y = -0.24 + k as f32 * 0.14;
                cut!(-0.31, y, 0.08, 0.08, 0.01);
                cut!(0.23, y, 0.08, 0.08, 0.01);
            }
        }
        "camera" => {
            rect!(-0.18, -0.31, 0.36, 0.16, 0.04);
            rect!(-0.38, -0.2, 0.76, 0.5, 0.09);
            hole!(0.0, 0.05, 0.17);
            dot!(0.0, 0.05, 0.1);
        }
        "picture" => {
            rect!(-0.38, -0.29, 0.76, 0.58, 0.07);
            hole!(0.16, -0.11, 0.08);
            c.fill_poly(&[p(-0.31, 0.22), p(-0.1, -0.07), p(0.08, 0.22)], bg);
            c.fill_poly(&[p(-0.02, 0.22), p(0.15, 0.03), p(0.31, 0.22)], bg);
        }
        "palette" => {
            dot!(0.0, 0.0, 0.37);
            hole!(0.15, 0.17, 0.1);
            for (x, y) in [(-0.19, 0.04), (-0.12, -0.18), (0.1, -0.2), (0.22, -0.03)] {
                hole!(x, y, 0.065);
            }
        }
        "brush" => {
            c.line(p(0.32, -0.32).0, p(0.32, -0.32).1, p(-0.04, 0.04).0, p(-0.04, 0.04).1, 0.13 * u, ink);
            dot!(-0.15, 0.15, 0.13);
            poly!(-0.28, 0.16; -0.36, 0.35; -0.12, 0.28);
        }
        "game" => {
            rect!(-0.4, -0.2, 0.8, 0.46, 0.22);
            c.line(p(-0.27, 0.02).0, p(-0.27, 0.02).1, p(-0.1, 0.02).0, p(-0.1, 0.02).1, 0.06 * u, bg);
            c.line(p(-0.185, -0.065).0, p(-0.185, -0.065).1, p(-0.185, 0.105).0, p(-0.185, 0.105).1, 0.06 * u, bg);
            hole!(0.15, 0.07, 0.05);
            hole!(0.26, -0.03, 0.05);
        }
        "dice" => {
            rect!(-0.32, -0.32, 0.64, 0.64, 0.13);
            for (x, y) in [(-0.16, -0.16), (0.16, -0.16), (0.0, 0.0), (-0.16, 0.16), (0.16, 0.16)] {
                hole!(x, y, 0.065);
            }
        }
        "download" => {
            line!(0.0, -0.33, 0.0, 0.1);
            path!(-0.2, -0.08; 0.0, 0.14; 0.2, -0.08);
            path!(-0.34, 0.14; -0.34, 0.31; 0.34, 0.31; 0.34, 0.14);
        }
        "upload" => {
            line!(0.0, 0.14, 0.0, -0.3);
            path!(-0.2, -0.12; 0.0, -0.34; 0.2, -0.12);
            path!(-0.34, 0.14; -0.34, 0.31; 0.34, 0.31; 0.34, 0.14);
        }
        "cloud" => {
            dot!(-0.2, 0.07, 0.17);
            dot!(0.05, -0.08, 0.23);
            dot!(0.25, 0.1, 0.14);
            rect!(-0.2, 0.06, 0.46, 0.18, 0.04);
        }
        "globe" => {
            ring!(0.0, 0.0, 0.36);
            c.stroke_rrect(Rect::new(p(-0.16, -0.36).0, p(-0.16, -0.36).1, 0.32 * u, 0.72 * u), 0.16 * u, w * 0.8, ink);
            line!(-0.34, 0.0, 0.34, 0.0);
        }
        "link" => {
            c.stroke_rrect(Rect::new(p(-0.38, -0.12).0, p(-0.38, -0.12).1, 0.46 * u, 0.24 * u), 0.12 * u, w, ink);
            c.stroke_rrect(Rect::new(p(-0.08, -0.12).0, p(-0.08, -0.12).1, 0.46 * u, 0.24 * u), 0.12 * u, w, ink);
        }
        "mail" => {
            rect!(-0.38, -0.26, 0.76, 0.52, 0.07);
            c.polyline(&[p(-0.33, -0.19), p(0.0, 0.07), p(0.33, -0.19)], w * 0.8, bg);
        }
        "chat" => {
            rect!(-0.38, -0.31, 0.76, 0.5, 0.18);
            poly!(-0.2, 0.15; -0.27, 0.36; 0.04, 0.17);
            for x in [-0.17, 0.0, 0.17] {
                hole!(x, -0.06, 0.052);
            }
        }
        "phone" => {
            rect!(-0.21, -0.38, 0.42, 0.76, 0.09);
            cut!(-0.14, -0.27, 0.28, 0.48, 0.02);
            dot!(0.0, 0.29, 0.04);
        }
        "bell" => {
            dot!(0.0, -0.08, 0.22);
            poly!(-0.22, -0.08; 0.22, -0.08; 0.33, 0.2; -0.33, 0.2);
            dot!(0.0, 0.28, 0.08);
            dot!(0.0, -0.31, 0.06);
        }
        "calendar" => {
            rect!(-0.34, -0.27, 0.68, 0.6, 0.08);
            cut!(-0.28, -0.1, 0.56, 0.05, 0.0);
            line!(-0.17, -0.35, -0.17, -0.2);
            line!(0.17, -0.35, 0.17, -0.2);
            for y in [0.04, 0.18] {
                for x in [-0.17, 0.0, 0.17] {
                    hole!(x, y, 0.04);
                }
            }
        }
        "clock" => {
            ring!(0.0, 0.0, 0.35);
            path!(0.0, -0.2; 0.0, 0.0; 0.15, 0.09);
        }
        "chart" => {
            rect!(-0.33, 0.03, 0.16, 0.28, 0.03);
            rect!(-0.08, -0.14, 0.16, 0.45, 0.03);
            rect!(0.17, -0.32, 0.16, 0.63, 0.03);
        }
        "money" => {
            dot!(0.0, 0.0, 0.37);
            c.polyline(&[p(0.12, -0.14), p(-0.07, -0.16), p(-0.13, -0.07), p(0.12, 0.06), p(0.08, 0.16), p(-0.13, 0.14)], w * 0.8, bg);
            c.line(p(0.0, -0.25).0, p(0.0, -0.25).1, p(0.0, 0.25).0, p(0.0, 0.25).1, w * 0.6, bg);
        }
        "cart" => {
            path!(-0.4, -0.28; -0.27, -0.26; -0.14, 0.12; 0.24, 0.12);
            poly!(-0.23, -0.16; 0.38, -0.16; 0.27, 0.05; -0.16, 0.05);
            dot!(-0.11, 0.27, 0.075);
            dot!(0.2, 0.27, 0.075);
        }
        "gift" => {
            rect!(-0.36, -0.15, 0.72, 0.16, 0.03);
            rect!(-0.3, 0.05, 0.6, 0.3, 0.04);
            cut!(-0.045, -0.15, 0.09, 0.5, 0.0);
            ring!(-0.13, -0.25, 0.09);
            ring!(0.13, -0.25, 0.09);
        }
        "lock" => {
            c.stroke_rrect(Rect::new(p(-0.18, -0.36).0, p(-0.18, -0.36).1, 0.36 * u, 0.5 * u), 0.18 * u, w, ink);
            rect!(-0.28, -0.06, 0.56, 0.4, 0.07);
            hole!(0.0, 0.11, 0.06);
        }
        "key" => {
            dot!(-0.18, -0.12, 0.2);
            hole!(-0.22, -0.16, 0.075);
            c.line(p(-0.06, 0.0).0, p(-0.06, 0.0).1, p(0.31, 0.33).0, p(0.31, 0.33).1, 0.11 * u, ink);
            line!(0.22, 0.24, 0.33, 0.14);
        }
        "shield" => {
            poly!(-0.31, -0.28; 0.0, -0.38; 0.31, -0.28; 0.29, 0.07; 0.0, 0.37; -0.29, 0.07);
            c.polyline(&[p(-0.13, -0.02), p(-0.02, 0.1), p(0.16, -0.13)], w, bg);
        }
        "user" => {
            dot!(0.0, -0.17, 0.18);
            rect!(-0.3, 0.07, 0.6, 0.28, 0.14);
        }
        "users" => {
            dot!(-0.15, -0.14, 0.15);
            rect!(-0.4, 0.07, 0.5, 0.25, 0.12);
            dot!(0.2, -0.08, 0.12);
            rect!(0.14, 0.1, 0.27, 0.2, 0.1);
        }
        "gear" => {
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                c.line(p(a.cos() * 0.22, a.sin() * 0.22).0, p(a.cos() * 0.22, a.sin() * 0.22).1, p(a.cos() * 0.38, a.sin() * 0.38).0, p(a.cos() * 0.38, a.sin() * 0.38).1, 0.12 * u, ink);
            }
            dot!(0.0, 0.0, 0.28);
            hole!(0.0, 0.0, 0.12);
        }
        "wrench" => {
            dot!(-0.16, -0.16, 0.2);
            c.fill_poly(&[p(-0.16, -0.16), p(-0.38, -0.24), p(-0.24, -0.38)], bg);
            c.line(p(-0.08, -0.08).0, p(-0.08, -0.08).1, p(0.28, 0.28).0, p(0.28, 0.28).1, 0.15 * u, ink);
        }
        "bolt" => poly!(0.07, -0.4; -0.27, 0.07; -0.02, 0.07; -0.08, 0.4; 0.27, -0.09; 0.02, -0.09),
        "flask" => {
            line!(-0.16, -0.34, 0.16, -0.34);
            poly!(-0.1, -0.34; 0.1, -0.34; 0.1, -0.08; 0.33, 0.34; -0.33, 0.34; -0.1, -0.08);
            hole!(-0.05, 0.19, 0.055);
            hole!(0.13, 0.24, 0.04);
        }
        "rocket" => {
            poly!(0.0, -0.41; 0.16, -0.19; 0.16, 0.15; -0.16, 0.15; -0.16, -0.19);
            poly!(-0.16, -0.02; -0.31, 0.24; -0.16, 0.17);
            poly!(0.16, -0.02; 0.31, 0.24; 0.16, 0.17);
            poly!(-0.09, 0.21; 0.09, 0.21; 0.0, 0.4);
            hole!(0.0, -0.1, 0.07);
        }
        "coffee" => {
            rect!(-0.3, -0.1, 0.48, 0.42, 0.1);
            ring!(0.22, 0.06, 0.12);
            line!(-0.17, -0.34, -0.17, -0.2);
            line!(0.04, -0.34, 0.04, -0.2);
        }
        "leaf" => {
            poly!(-0.25, 0.22; -0.3, -0.05; -0.1, -0.27; 0.35, -0.36; 0.3, 0.07; 0.07, 0.27);
            c.line(p(-0.33, 0.35).0, p(-0.33, 0.35).1, p(0.18, -0.18).0, p(0.18, -0.18).1, w * 0.7, ink);
            c.line(p(-0.2, 0.2).0, p(-0.2, 0.2).1, p(0.16, -0.17).0, p(0.16, -0.17).1, w * 0.45, bg);
        }
        "sun" => {
            dot!(0.0, 0.0, 0.18);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                line!(a.cos() * 0.28, a.sin() * 0.28, a.cos() * 0.38, a.sin() * 0.38);
            }
        }
        "moon" => {
            dot!(-0.02, 0.0, 0.36);
            hole!(0.16, -0.12, 0.3);
        }
        "car" => {
            poly!(-0.24, -0.23; 0.24, -0.23; 0.34, 0.0; -0.34, 0.0);
            rect!(-0.39, -0.04, 0.78, 0.27, 0.08);
            dot!(-0.22, 0.25, 0.095);
            dot!(0.22, 0.25, 0.095);
            hole!(-0.24, 0.08, 0.05);
            hole!(0.24, 0.08, 0.05);
        }
        "plane" => {
            poly!(-0.05, -0.4; 0.05, -0.4; 0.07, 0.3; -0.07, 0.3);
            poly!(-0.4, 0.1; -0.05, -0.12; 0.05, -0.12; 0.4, 0.1; 0.4, 0.17; -0.4, 0.17);
            poly!(-0.2, 0.38; 0.0, 0.24; 0.2, 0.38);
        }
        "pin" => {
            dot!(0.0, -0.12, 0.25);
            poly!(-0.23, -0.03; 0.23, -0.03; 0.0, 0.39);
            hole!(0.0, -0.12, 0.1);
        }
        "flag" => {
            line!(-0.26, -0.36, -0.26, 0.37);
            poly!(-0.24, -0.34; 0.34, -0.24; 0.2, -0.08; 0.34, 0.08; -0.24, 0.02);
        }
        "bookmark" => poly!(-0.22, -0.36; 0.22, -0.36; 0.22, 0.37; 0.0, 0.18; -0.22, 0.37),
        "trash" => {
            rect!(-0.31, -0.25, 0.62, 0.1, 0.03);
            rect!(-0.12, -0.36, 0.24, 0.1, 0.04);
            poly!(-0.25, -0.11; 0.25, -0.11; 0.2, 0.36; -0.2, 0.36);
        }
        "archive" => {
            rect!(-0.38, -0.31, 0.76, 0.2, 0.04);
            rect!(-0.33, -0.07, 0.66, 0.39, 0.05);
            cut!(-0.13, 0.02, 0.26, 0.075, 0.03);
        }
        "disk" => {
            rect!(-0.37, -0.27, 0.74, 0.54, 0.11);
            hole!(0.2, 0.12, 0.055);
            cut!(-0.27, 0.095, 0.28, 0.05, 0.02);
        }
        "printer" => {
            rect!(-0.2, -0.37, 0.4, 0.22, 0.03);
            rect!(-0.38, -0.17, 0.76, 0.37, 0.08);
            cut!(-0.22, 0.04, 0.44, 0.34, 0.03);
            rect!(-0.18, 0.08, 0.36, 0.28, 0.02);
        }
        "wifi" => {
            path!(-0.38, -0.1; -0.2, -0.24; 0.0, -0.29; 0.2, -0.24; 0.38, -0.1);
            path!(-0.23, 0.07; -0.11, -0.02; 0.0, -0.05; 0.11, -0.02; 0.23, 0.07);
            dot!(0.0, 0.24, 0.085);
        }
        "sparkle" => {
            let star = |c: &mut Canvas, x: f32, y: f32, s: f32| c.fill_poly(&[p(x, y - s), p(x + s * 0.24, y - s * 0.24), p(x + s, y), p(x + s * 0.24, y + s * 0.24), p(x, y + s), p(x - s * 0.24, y + s * 0.24), p(x - s, y), p(x - s * 0.24, y - s * 0.24)], ink);
            star(c, -0.07, 0.04, 0.34);
            star(c, 0.24, -0.23, 0.15);
        }
        "compass" => {
            ring!(0.0, 0.0, 0.34);
            poly!(0.18, -0.18; 0.06, 0.06; -0.18, 0.18; -0.06, -0.06);
            hole!(0.0, 0.0, 0.04);
        }
        "puzzle" => {
            rect!(-0.3, -0.18, 0.46, 0.48, 0.05);
            dot!(-0.07, -0.21, 0.105);
            dot!(0.19, 0.06, 0.105);
            hole!(-0.3, 0.06, 0.085);
        }
        "monitor" => {
            rect!(-0.38, -0.29, 0.76, 0.48, 0.06);
            cut!(-0.31, -0.22, 0.62, 0.34, 0.02);
            rect!(-0.045, 0.18, 0.09, 0.1, 0.0);
            rect!(-0.18, 0.26, 0.36, 0.07, 0.03);
        }
        "speaker" => {
            rect!(-0.24, -0.36, 0.48, 0.72, 0.09);
            hole!(0.0, -0.18, 0.075);
            hole!(0.0, 0.12, 0.155);
            dot!(0.0, 0.12, 0.065);
        }
        "pen" => {
            poly!(-0.33, 0.33; -0.27, 0.13; 0.16, -0.3; 0.3, -0.16; -0.13, 0.27);
            c.line(p(0.2, -0.34).0, p(0.2, -0.34).1, p(0.34, -0.2).0, p(0.34, -0.2).1, w * 1.1, ink);
        }
        "calculator" => {
            rect!(-0.27, -0.37, 0.54, 0.74, 0.08);
            cut!(-0.18, -0.27, 0.36, 0.15, 0.025);
            for row in 0..3 {
                for col in 0..3 {
                    hole!(-0.13 + col as f32 * 0.13, 0.01 + row as f32 * 0.12, 0.04);
                }
            }
        }
        "map" => {
            poly!(-0.36, -0.22; -0.13, -0.31; -0.13, 0.22; -0.36, 0.31);
            poly!(-0.08, -0.31; 0.13, -0.22; 0.13, 0.31; -0.08, 0.22);
            poly!(0.18, -0.22; 0.36, -0.31; 0.36, 0.22; 0.18, 0.31);
        }
        "bug" => {
            // a beetle: head with feelers, a round back and six legs spread out
            rect!(-0.16, -0.11, 0.32, 0.46, 0.16);
            dot!(0.0, -0.18, 0.105);
            for side in [-1.0f32, 1.0] {
                path!(0.04 * side, -0.27; 0.17 * side, -0.38);
                path!(0.14 * side, 0.0; 0.26 * side, -0.04; 0.34 * side, -0.16);
                line!(0.15 * side, 0.13, 0.36 * side, 0.13);
                path!(0.14 * side, 0.24; 0.26 * side, 0.28; 0.32 * side, 0.39);
            }
        }
        "database" => {
            rect!(-0.29, -0.34, 0.58, 0.2, 0.1);
            rect!(-0.29, -0.09, 0.58, 0.19, 0.08);
            rect!(-0.29, 0.15, 0.58, 0.2, 0.1);
        }
        "fire" => {
            poly!(0.02, -0.39; 0.2, -0.16; 0.18, -0.04; 0.28, -0.14; 0.32, 0.12; 0.22, 0.29; 0.0, 0.37; -0.22, 0.29; -0.31, 0.1; -0.23, -0.12; -0.13, 0.0; -0.12, -0.2);
            c.fill_poly(&[p(0.01, 0.02), p(0.12, 0.18), p(0.08, 0.28), p(0.0, 0.31), p(-0.09, 0.27), p(-0.12, 0.17)], bg);
        }
        "drop" => {
            poly!(0.0, -0.39; 0.2, -0.08; 0.25, 0.06; 0.0, 0.1; -0.25, 0.06; -0.2, -0.08);
            dot!(0.0, 0.11, 0.255);
            hole!(-0.1, 0.14, 0.055);
        }
        "target" => {
            ring!(0.0, 0.0, 0.34);
            ring!(0.0, 0.0, 0.18);
            dot!(0.0, 0.0, 0.065);
        }
        "grid" => {
            for row in 0..2 {
                for col in 0..2 {
                    rect!(-0.33 + col as f32 * 0.36, -0.33 + row as f32 * 0.36, 0.3, 0.3, 0.07);
                }
            }
        }
        "list" => {
            for y in [-0.23f32, 0.0, 0.23] {
                dot!(-0.27, y, 0.065);
                line!(-0.11, y, 0.32, y);
            }
        }
        "play" => {
            ring!(0.0, 0.0, 0.35);
            poly!(-0.09, -0.17; 0.19, 0.0; -0.09, 0.17);
        }
        "atom" => {
            for turn in [0.0f32, 60.0, 120.0] {
                let (s, co) = turn.to_radians().sin_cos();
                let pts: Vec<(f32, f32)> = (0..=32).map(|i| {
                    let a = i as f32 / 32.0 * std::f32::consts::TAU;
                    let (x, y) = (0.37 * a.cos(), 0.14 * a.sin());
                    p(x * co - y * s, x * s + y * co)
                }).collect();
                c.polyline(&pts, w * 0.6, ink);
            }
            dot!(0.0, 0.0, 0.075);
        }
        "crown" => {
            poly!(-0.35, -0.23; -0.17, -0.03; 0.0, -0.3; 0.17, -0.03; 0.35, -0.23; 0.27, 0.18; -0.27, 0.18);
            rect!(-0.27, 0.22, 0.54, 0.09, 0.03);
        }
        "diamond" => {
            poly!(-0.2, -0.28; 0.2, -0.28; 0.37, -0.07; 0.0, 0.34; -0.37, -0.07);
            c.polyline(&[p(-0.35, -0.07), p(0.35, -0.07)], w * 0.5, bg);
            c.polyline(&[p(-0.1, -0.27), p(-0.14, -0.07), p(0.0, 0.3), p(0.14, -0.07), p(0.1, -0.27)], w * 0.4, bg);
        }
        "cube" => {
            poly!(0.0, -0.37; 0.33, -0.19; 0.0, -0.02; -0.33, -0.19);
            poly!(-0.33, -0.12; -0.035, 0.04; -0.035, 0.37; -0.33, 0.2);
            poly!(0.33, -0.12; 0.035, 0.04; 0.035, 0.37; 0.33, 0.2);
        }
        "anchor" => {
            ring!(0.0, -0.27, 0.09);
            line!(0.0, -0.18, 0.0, 0.33);
            line!(-0.17, -0.07, 0.17, -0.07);
            path!(-0.32, 0.05; -0.27, 0.22; -0.13, 0.31; 0.0, 0.34; 0.13, 0.31; 0.27, 0.22; 0.32, 0.05);
        }
        "bulb" => {
            dot!(0.0, -0.11, 0.25);
            poly!(-0.17, 0.02; 0.17, 0.02; 0.11, 0.2; -0.11, 0.2);
            rect!(-0.11, 0.23, 0.22, 0.055, 0.025);
            rect!(-0.08, 0.31, 0.16, 0.055, 0.025);
        }
        "mountain" => {
            poly!(-0.4, 0.27; -0.12, -0.23; 0.16, 0.27);
            poly!(0.0, 0.27; 0.19, -0.07; 0.4, 0.27);
            dot!(0.22, -0.25, 0.085);
        }
        "eye" => {
            let top: Vec<(f32, f32)> = (0..=16).map(|i| { let t = i as f32 / 16.0; p(-0.39 + 0.78 * t, -0.26 * (t * std::f32::consts::PI).sin()) }).collect();
            let low: Vec<(f32, f32)> = (0..=16).rev().map(|i| { let t = i as f32 / 16.0; p(-0.39 + 0.78 * t, 0.26 * (t * std::f32::consts::PI).sin()) }).collect();
            c.fill_poly(&[top, low].concat(), ink);
            hole!(0.0, 0.0, 0.14);
            dot!(0.0, 0.0, 0.065);
        }
        _ => {
            c.polyline(&[p(-0.28, 0.02), p(-0.08, 0.22), p(0.3, -0.2)], 0.13 * u, ink);
        }
    }
}

type Map = BTreeMap<String, String>;
struct Cache {
    file: PathBuf,
    map: Map,
    stamp: Option<SystemTime>,
    checked: Instant,
}
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn file() -> PathBuf {
    crate::settings::config_dir().join("icons.json")
}
fn read(p: &Path) -> Map {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The icon chosen for a key (a full path, or `app:<desktop id>`). Cheap enough to ask while drawing.
pub fn chosen(key: &str) -> Option<String> {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let path = file();
    // look at the file again now and then: another program may have changed it
    let stale = guard.as_ref().is_none_or(|c| c.file != path || c.checked.elapsed().as_millis() >= 800);
    if stale {
        let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        match guard.as_mut().filter(|c| c.file == path && c.stamp == stamp) {
            Some(c) => c.checked = Instant::now(),
            None => *guard = Some(Cache { map: read(&path), file: path, stamp, checked: Instant::now() }),
        }
    }
    guard.as_ref().and_then(|c| c.map.get(key).cloned())
}

fn change(path: &Path, apply: impl FnOnce(&mut Map)) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let lock = std::fs::File::create(path.with_extension("lock"))?;
    lock.lock()?;
    let mut map = read(&path);
    apply(&mut map);
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&map)?)?;
    std::fs::rename(tmp, path)?;
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(())
}

/// Give a key an icon, or take it back (`None`).
pub fn choose(key: &str, icon: Option<&str>) -> std::io::Result<()> {
    choose_in(&file(), key, icon)
}
fn choose_in(path: &Path, key: &str, icon: Option<&str>) -> std::io::Result<()> {
    change(path, |m| match icon {
        Some(i) if parse(i).is_some() => {
            m.insert(key.to_string(), i.to_string());
        }
        _ => {
            m.remove(key);
        }
    })
}
/// A file or folder was renamed or moved: its icon (and those inside it) go with it.
pub fn moved(from: &Path, to: &Path) {
    moved_in(&file(), from, to)
}
fn moved_in(path: &Path, from: &Path, to: &Path) {
    let from_text = from.display().to_string();
    let inside = format!("{from_text}/");
    if !read(path).keys().any(|k| *k == from_text || k.starts_with(&inside)) {
        return;
    }
    let _ = change(path, |m| {
        let keys: Vec<String> = m.keys().filter(|k| **k == from_text || k.starts_with(&inside)).cloned().collect();
        for k in keys {
            if let Some(v) = m.remove(&k) {
                m.insert(format!("{}{}", to.display(), &k[from_text.len()..]), v);
            }
        }
    });
}

/// The picker: a grid of every icon in the chosen colour and a row of colours. Returns the controls drawn, named
/// `icon:<name>` and `color:<name>`, and the height used.
pub fn picker(c: &mut Canvas, t: &crate::Tokens, area: Rect, current: Option<&str>, mouse: (f32, f32)) -> (Vec<(String, Rect)>, f32) {
    let mut hits = vec![];
    let (name, colour) = current.and_then(|v| v.split_once(':')).unwrap_or(("", "blue"));
    // the colours
    for (k, (cname, rgb)) in COLORS.iter().enumerate() {
        let r = Rect::new(area.x + k as f32 * 30.0, area.y, 24.0, 24.0);
        c.fill_circle(r.x + 12.0, r.y + 12.0, 10.0, [rgb[0], rgb[1], rgb[2], 255]);
        if *cname == colour || r.contains(mouse.0, mouse.1) {
            c.stroke_rrect(r.inset(-1.0), 13.0, 2.0, t.text);
        }
        hits.push((format!("color:{cname}"), r));
    }
    let top = area.y + 34.0;
    let cols = ((area.w / 40.0).floor() as usize).max(1);
    let rows = NAMES.len().div_ceil(cols);
    let step = (area.w / cols as f32).min(46.0);
    let cell = ((area.bottom() - top) / rows as f32).min(step).max(18.0);
    for (k, n) in NAMES.iter().enumerate() {
        let r = Rect::new(area.x + (k % cols) as f32 * step, top + (k / cols) as f32 * cell, cell - 6.0, cell - 6.0);
        if r.bottom() > area.bottom() + 0.5 {
            break;
        }
        tile(c, r, &format!("{n}:{colour}"));
        if *n == name || r.contains(mouse.0, mouse.1) {
            c.stroke_rrect(r.inset(-2.5), r.w * 0.3, 2.0, t.text);
        }
        hits.push((format!("icon:{n}"), r));
    }
    (hits, 34.0 + rows as f32 * cell)
}
/// The choice after pressing a picker control (`icon:` keeps the colour, `color:` keeps the icon).
pub fn picked(current: Option<&str>, control: &str) -> Option<String> {
    let (name, colour) = current.and_then(|v| v.split_once(':')).unwrap_or(("folder", "blue"));
    if let Some(n) = control.strip_prefix("icon:") {
        Some(format!("{n}:{colour}"))
    } else {
        control.strip_prefix("color:").map(|c| format!("{name}:{c}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::{Icon, SettingsGlyph};

    #[test]
    fn every_icon_draws_something_of_its_own() {
        let mut seen = std::collections::HashSet::new();
        for name in NAMES {
            let mut c = Canvas::new(48, 48);
            glyph(&mut c, Rect::new(0.0, 0.0, 48.0, 48.0), name, [255, 255, 255, 255], [10, 20, 30, 255]);
            assert!(c.pm.data().iter().any(|v| *v != 0), "{name} draws nothing");
            assert!(seen.insert(c.pm.data().to_vec()), "{name} looks like another");
            assert!(parse(&format!("{name}:red")).is_some());
        }
        assert!(parse("star:plaid").is_none() && parse("nothing:blue").is_none());
        assert_eq!(picked(Some("star:red"), "icon:key").as_deref(), Some("key:red"));
        assert_eq!(picked(Some("star:red"), "color:teal").as_deref(), Some("star:teal"));
    }

    #[test]
    fn export_icon_sheet() {
        let Ok(dir) = std::env::var("GLASS_SHOTS") else { return };
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = Canvas::new(12 * 72, 7 * 72);
        c.fill_rrect(Rect::new(0.0, 0.0, 12.0 * 72.0, 7.0 * 72.0), 0.0, [30, 32, 44, 255]);
        for (i, name) in NAMES.iter().enumerate() {
            let color = COLORS[i % COLORS.len()].0;
            tile(&mut c, Rect::new((i % 12) as f32 * 72.0 + 8.0, (i / 12) as f32 * 72.0 + 8.0, 56.0, 56.0), &format!("{name}:{color}"));
        }
        c.save_png(&Path::new(&dir).join("glyph-sheet.png")).unwrap();
        let apps = [Icon::Launcher, Icon::Settings, Icon::Notes, Icon::Files, Icon::Tasks, Icon::Photos, Icon::Viewer, Icon::Reader, Icon::Editor, Icon::Calendar, Icon::Markdown, Icon::Feedback, Icon::Software, Icon::Printer, Icon::Studio, Icon::Shield, Icon::Wave, Icon::Disc, Icon::Clipboard, Icon::Sync, Icon::Ssh, Icon::Remote, Icon::Keyring, Icon::Calculator, Icon::Clocks, Icon::Generic];
        let mut c = Canvas::new(10 * 108, 3 * 108);
        c.fill_rrect(Rect::new(0.0, 0.0, 1080.0, 324.0), 0.0, [30, 32, 44, 255]);
        for (i, a) in apps.into_iter().enumerate() {
            crate::icons::app_icon(&mut c, Rect::new((i % 10) as f32 * 108.0 + 8.0, (i / 10) as f32 * 108.0 + 8.0, 92.0, 92.0), a);
        }
        for (i, size) in [92.0f32, 40.0, 24.0].into_iter().enumerate() {
            crate::icons::settings_icon(&mut c, Rect::new(8.0 + i as f32 * 108.0, 224.0, size, size), SettingsGlyph::Accessibility);
        }
        c.save_png(&Path::new(&dir).join("app-icons.png")).unwrap();
    }

    #[test]
    fn choices_are_kept_and_follow_renames() {
        let dir = std::env::temp_dir().join(format!("glass-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = dir.join("icons.json");
        let get = |k: &str| read(&f).get(k).cloned();
        choose_in(&f, "/a/music", Some("music:pink")).unwrap();
        choose_in(&f, "/a/music/old", Some("disk:gray")).unwrap();
        choose_in(&f, "/a/musical", Some("star:blue")).unwrap();
        choose_in(&f, "app:x.desktop", Some("nonsense:blue")).unwrap();
        assert_eq!(get("app:x.desktop"), None);
        moved_in(&f, Path::new("/a/music"), Path::new("/b/songs"));
        assert_eq!(get("/b/songs").as_deref(), Some("music:pink"));
        assert_eq!(get("/b/songs/old").as_deref(), Some("disk:gray"));
        assert_eq!((get("/a/music"), get("/a/musical").as_deref()), (None, Some("star:blue")));
        choose_in(&f, "/b/songs", None).unwrap();
        assert_eq!(get("/b/songs"), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
