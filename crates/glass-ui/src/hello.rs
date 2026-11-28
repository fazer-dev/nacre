//! The welcome screen: "hello" written by hand, stroke by stroke, in one language after another, in colours that run
//! along the pen's path, with a hint underneath in the same language.
//!
//! The handwriting is drawn here, not taken from a font: every letter is a path the pen follows (points a smooth curve
//! passes through; a point given twice is a sharp turn). Latin and Russian words are joined cursive; Chinese, Japanese
//! and Korean are written in their stroke order.
use crate::{Canvas, Rect};
use tiny_skia::Pixmap;

type P = (f32, f32);

/// A cursive letter: its connected path, separate marks (dots, crosses) added after the word, and its width.
struct Letter {
    c: char,
    path: &'static [P],
    marks: &'static [&'static [P]],
    w: f32,
}
macro_rules! letter {
    ($c:literal, $w:literal, [$($p:expr),*] $(, marks [$([$($m:expr),*]),*])?) => {
        Letter { c: $c, w: $w, path: &[$($p),*], marks: &[$($(&[$($m),*]),*)?] }
    };
}
// x to the right, y up; the baseline is 0 and small letters are 1 high
const LETTERS: &[Letter] = &[
    letter!('a', 1.1, [(0.0, 0.25), (0.38, 0.8), (0.74, 0.93), (0.5, 0.98), (0.24, 0.7), (0.2, 0.26), (0.4, 0.05), (0.62, 0.25), (0.76, 0.75), (0.8, 0.98), (0.8, 0.98), (0.74, 0.5), (0.74, 0.15), (0.88, 0.03), (1.1, 0.25)]),
    letter!('b', 0.98, [(0.0, 0.2), (0.3, 0.7), (0.52, 1.5), (0.46, 1.95), (0.3, 1.82), (0.22, 1.2), (0.21, 0.5), (0.22, 0.1), (0.4, 0.02), (0.66, 0.16), (0.72, 0.46), (0.6, 0.64), (0.5, 0.5), (0.66, 0.4), (0.98, 0.5)]),
    letter!('c', 0.9, [(0.0, 0.3), (0.34, 0.76), (0.65, 0.98), (0.78, 0.86), (0.68, 0.82), (0.52, 0.95), (0.27, 0.68), (0.22, 0.32), (0.36, 0.06), (0.62, 0.05), (0.9, 0.28)]),
    letter!('e', 0.92, [(0.0, 0.25), (0.34, 0.45), (0.62, 0.72), (0.6, 0.97), (0.41, 0.98), (0.23, 0.72), (0.2, 0.36), (0.34, 0.09), (0.58, 0.04), (0.8, 0.17), (0.92, 0.3)]),
    letter!('h', 1.18, [(0.0, 0.15), (0.34, 0.76), (0.55, 1.52), (0.47, 1.96), (0.3, 1.78), (0.27, 1.2), (0.28, 0.6), (0.28, 0.0), (0.28, 0.0), (0.38, 0.46), (0.58, 0.86), (0.76, 0.97), (0.88, 0.78), (0.84, 0.38), (0.86, 0.08), (1.0, 0.04), (1.18, 0.26)]),
    letter!('i', 0.72, [(0.0, 0.25), (0.24, 0.68), (0.4, 0.98), (0.4, 0.98), (0.32, 0.5), (0.31, 0.16), (0.44, 0.03), (0.6, 0.15), (0.72, 0.3)], marks [[(0.47, 1.34), (0.5, 1.4)]]),
    letter!('j', 0.62, [(0.0, 0.25), (0.24, 0.68), (0.42, 0.98), (0.42, 0.98), (0.32, 0.25), (0.17, -0.62), (-0.08, -0.86), (-0.17, -0.66), (0.08, -0.36), (0.42, 0.04), (0.62, 0.3)], marks [[(0.5, 1.34), (0.53, 1.4)]]),
    letter!('l', 0.76, [(0.0, 0.2), (0.3, 0.7), (0.52, 1.5), (0.46, 1.95), (0.29, 1.82), (0.22, 1.3), (0.21, 0.6), (0.27, 0.12), (0.45, 0.03), (0.64, 0.17), (0.76, 0.3)]),
    letter!('m', 1.5, [(0.0, 0.3), (0.18, 0.76), (0.34, 0.98), (0.43, 0.8), (0.38, 0.3), (0.34, 0.0), (0.34, 0.0), (0.45, 0.55), (0.62, 0.92), (0.78, 0.96), (0.83, 0.7), (0.76, 0.25), (0.74, 0.0), (0.74, 0.0), (0.86, 0.55), (1.02, 0.92), (1.18, 0.96), (1.23, 0.7), (1.18, 0.3), (1.2, 0.08), (1.34, 0.04), (1.5, 0.28)]),
    letter!('n', 1.14, [(0.0, 0.3), (0.18, 0.76), (0.34, 0.98), (0.43, 0.8), (0.38, 0.3), (0.34, 0.0), (0.34, 0.0), (0.46, 0.55), (0.64, 0.92), (0.82, 0.96), (0.87, 0.7), (0.82, 0.3), (0.84, 0.08), (0.98, 0.04), (1.14, 0.28)]),
    letter!('o', 1.02, [(0.0, 0.3), (0.3, 0.74), (0.56, 0.97), (0.34, 0.86), (0.2, 0.52), (0.24, 0.18), (0.45, 0.03), (0.7, 0.16), (0.8, 0.52), (0.72, 0.86), (0.56, 0.97), (0.56, 0.97), (0.62, 0.76), (0.82, 0.66), (1.02, 0.74)]),
    letter!('p', 0.96, [(0.0, 0.3), (0.2, 0.74), (0.34, 1.06), (0.34, 1.06), (0.26, 0.3), (0.16, -0.5), (0.1, -0.92), (0.1, -0.92), (0.22, -0.1), (0.34, 0.55), (0.52, 0.92), (0.76, 0.9), (0.8, 0.55), (0.62, 0.13), (0.38, 0.1), (0.64, 0.04), (0.96, 0.28)]),
    letter!('r', 0.96, [(0.0, 0.25), (0.2, 0.66), (0.32, 1.08), (0.32, 1.08), (0.4, 0.9), (0.68, 0.94), (0.68, 0.94), (0.58, 0.55), (0.57, 0.2), (0.68, 0.03), (0.83, 0.1), (0.96, 0.3)]),
    letter!('s', 0.92, [(0.0, 0.25), (0.28, 0.65), (0.46, 1.04), (0.46, 1.04), (0.52, 0.64), (0.65, 0.36), (0.56, 0.08), (0.34, 0.02), (0.18, 0.14), (0.42, 0.12), (0.7, 0.14), (0.92, 0.3)]),
    letter!('t', 0.82, [(0.0, 0.25), (0.22, 0.65), (0.4, 1.2), (0.47, 1.6), (0.47, 1.6), (0.38, 0.9), (0.32, 0.35), (0.36, 0.08), (0.52, 0.04), (0.7, 0.16), (0.82, 0.3)], marks [[(0.14, 1.1), (0.4, 1.13), (0.68, 1.16)]]),
    letter!('u', 1.08, [(0.0, 0.3), (0.2, 0.74), (0.35, 0.98), (0.35, 0.98), (0.28, 0.5), (0.28, 0.15), (0.42, 0.03), (0.6, 0.18), (0.76, 0.6), (0.83, 0.98), (0.83, 0.98), (0.74, 0.45), (0.76, 0.1), (0.9, 0.03), (1.08, 0.28)]),
    letter!('y', 1.1, [(0.0, 0.3), (0.2, 0.74), (0.35, 0.98), (0.35, 0.98), (0.28, 0.45), (0.34, 0.1), (0.54, 0.1), (0.72, 0.45), (0.83, 0.98), (0.83, 0.98), (0.72, 0.2), (0.6, -0.55), (0.36, -0.9), (0.18, -0.76), (0.34, -0.45), (0.74, -0.05), (1.1, 0.28)]),
];
const ACUTE: &[P] = &[(0.5, 1.24), (0.62, 1.4), (0.74, 1.56)];

/// Hand-written characters of other scripts: strokes in writing order, and the width.
struct Glyph {
    c: char,
    strokes: &'static [&'static [P]],
    w: f32,
}
macro_rules! glyph {
    ($c:literal, $w:literal, $([$($p:expr),*]),+) => {
        Glyph { c: $c, w: $w, strokes: &[$(&[$($p),*]),+] }
    };
}
const GLYPHS: &[Glyph] = &[
    glyph!('你', 1.95, [(0.42, 1.8), (0.3, 1.45), (0.04, 1.05)], [(0.24, 1.3), (0.24, 0.6), (0.24, -0.1)], [(0.82, 1.78), (0.72, 1.5), (0.55, 1.22)], [(0.68, 1.45), (1.2, 1.46), (1.62, 1.47), (1.62, 1.47), (1.45, 1.18)], [(1.1, 1.36), (1.1, 0.6), (1.1, 0.02), (1.1, 0.02), (0.9, 0.13)], [(0.82, 0.95), (0.72, 0.65), (0.55, 0.35)], [(1.4, 0.95), (1.52, 0.65), (1.7, 0.38)]),
    glyph!('好', 1.95, [(0.46, 1.82), (0.34, 1.35), (0.18, 0.92), (0.18, 0.92), (0.45, 0.6), (0.72, 0.05)], [(0.68, 1.32), (0.6, 0.72), (0.38, 0.28), (0.05, 0.0)], [(0.03, 1.15), (0.4, 1.19), (0.8, 1.22)], [(0.98, 1.58), (1.35, 1.6), (1.7, 1.63), (1.7, 1.63), (1.34, 1.16)], [(1.34, 1.2), (1.38, 0.6), (1.36, 0.02), (1.36, 0.02), (1.14, 0.14)], [(0.9, 0.8), (1.35, 0.83), (1.85, 0.87)]),
    glyph!('こ', 1.4, [(0.3, 1.33), (0.68, 1.38), (1.02, 1.28)], [(0.24, 0.56), (0.36, 0.24), (0.68, 0.13), (1.12, 0.2)]),
    glyph!('ん', 1.4, [(0.78, 1.48), (0.5, 0.85), (0.14, 0.05), (0.14, 0.05), (0.42, 0.55), (0.62, 0.66), (0.72, 0.4), (0.78, 0.12), (0.98, 0.08), (1.24, 0.45)]),
    glyph!('に', 1.45, [(0.24, 1.35), (0.15, 0.72), (0.2, 0.1), (0.2, 0.1), (0.34, 0.38)], [(0.66, 1.08), (0.9, 1.1), (1.16, 1.12)], [(0.64, 0.46), (0.72, 0.24), (0.94, 0.15), (1.24, 0.2)]),
    glyph!('ち', 1.4, [(0.18, 1.14), (0.64, 1.19), (1.1, 1.28)], [(0.68, 1.5), (0.5, 0.98), (0.3, 0.48), (0.3, 0.48), (0.64, 0.74), (0.96, 0.72), (1.1, 0.45), (0.9, 0.16), (0.48, 0.03)]),
    glyph!('は', 1.5, [(0.24, 1.35), (0.15, 0.72), (0.2, 0.1), (0.2, 0.1), (0.32, 0.36)], [(0.54, 1.04), (0.92, 1.08), (1.32, 1.12)], [(0.94, 1.42), (0.95, 0.9), (0.95, 0.44), (0.84, 0.17), (0.64, 0.2), (0.68, 0.4), (0.9, 0.44), (1.12, 0.33), (1.34, 0.12)]),
    glyph!('안', 1.95, [(0.52, 1.72), (0.22, 1.58), (0.16, 1.27), (0.36, 1.03), (0.68, 1.05), (0.88, 1.3), (0.82, 1.6), (0.52, 1.72)], [(1.38, 1.8), (1.38, 1.28), (1.38, 0.72)], [(1.38, 1.3), (1.55, 1.3), (1.74, 1.3)], [(0.34, 0.66), (0.34, 0.4), (0.34, 0.14), (0.34, 0.14), (0.95, 0.14), (1.62, 0.17)]),
    glyph!('녕', 1.9, [(0.16, 1.7), (0.16, 1.36), (0.16, 1.04), (0.16, 1.04), (0.45, 1.05), (0.84, 1.1)], [(0.88, 1.56), (1.12, 1.56), (1.4, 1.56)], [(0.88, 1.23), (1.12, 1.23), (1.4, 1.23)], [(1.42, 1.82), (1.42, 1.3), (1.42, 0.74)], [(0.86, 0.68), (0.56, 0.58), (0.5, 0.34), (0.7, 0.1), (1.0, 0.1), (1.2, 0.32), (1.14, 0.58), (0.86, 0.68)]),
];

/// A greeting: the language, what is written (cursive letters for Latin and Russian shapes), and the hint.
pub struct Greeting {
    pub language: &'static str,
    /// What it says.
    pub word: &'static str,
    /// The letters the pen forms (Russian cursive shares shapes with Latin: п is written like n, т like m).
    written: &'static str,
    pub hint: &'static str,
}
macro_rules! greet {
    ($l:literal, $w:literal, $f:literal, $h:literal) => {
        Greeting { language: $l, word: $w, written: $f, hint: $h }
    };
}
pub const GREETINGS: [Greeting; 15] = [
    greet!("English", "hello", "hello", "press any key to begin startup"),
    greet!("Español", "hola", "hola", "pulsa cualquier tecla para empezar"),
    greet!("Français", "bonjour", "bonjour", "appuyez sur une touche pour commencer"),
    greet!("中文", "你好", "你好", "按任意键开始启动"),
    greet!("Deutsch", "hallo", "hallo", "Beliebige Taste drücken, um zu beginnen"),
    greet!("日本語", "こんにちは", "こんにちは", "何かキーを押して開始してください"),
    greet!("Italiano", "ciao", "ciao", "premi un tasto per iniziare"),
    greet!("한국어", "안녕", "안녕", "아무 키나 눌러 시작하세요"),
    greet!("Português", "olá", "olá", "prima qualquer tecla para começar"),
    greet!("Русский", "привет", "npubem", "нажмите любую клавишу, чтобы начать"),
    greet!("Türkçe", "merhaba", "merhaba", "başlamak için bir tuşa basın"),
    greet!("ʻŌlelo Hawaiʻi", "aloha", "aloha", "kaomi i kekahi pihi e hoʻomaka"),
    greet!("Svenska", "hej", "hej", "tryck på valfri tangent för att börja"),
    greet!("Suomi", "hei", "hei", "aloita painamalla mitä tahansa näppäintä"),
    greet!("Bahasa Indonesia", "halo", "halo", "tekan sembarang tombol untuk memulai"),
];

/// A smooth curve through the points (a repeated point turns sharply), in small steps.
fn smooth(points: &[P], out: &mut Vec<P>) {
    if points.is_empty() {
        return;
    }
    let get = |i: isize| points[i.clamp(0, points.len() as isize - 1) as usize];
    for i in 0..points.len().saturating_sub(1) {
        let (p0, p1, p2, p3) = (get(i as isize - 1), get(i as isize), get(i as isize + 1), get(i as isize + 2));
        if p1 == p2 {
            continue;
        }
        // a corner: the neighbour beyond it does not pull the curve
        let p0 = if p0 == p1 { (2.0 * p1.0 - p2.0, 2.0 * p1.1 - p2.1) } else { p0 };
        let p3 = if p3 == p2 { (2.0 * p2.0 - p1.0, 2.0 * p2.1 - p1.1) } else { p3 };
        // centripetal spacing keeps loops from overshooting
        let knot = |a: P, b: P| (b.0 - a.0).hypot(b.1 - a.1).sqrt().max(1e-4);
        let (t1, t2, t3) = (knot(p0, p1), knot(p0, p1) + knot(p1, p2), knot(p0, p1) + knot(p1, p2) + knot(p2, p3));
        let steps = (((p2.0 - p1.0).hypot(p2.1 - p1.1) * 40.0) as usize).max(3);
        for s in 0..steps {
            let t = t1 + (t2 - t1) * s as f32 / steps as f32;
            let lerp = |a: P, b: P, ta: f32, tb: f32| {
                let f = (t - ta) / (tb - ta);
                (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)
            };
            let a1 = lerp(p0, p1, 0.0, t1);
            let a2 = lerp(p1, p2, t1, t2);
            let a3 = lerp(p2, p3, t2, t3);
            let b1 = lerp(a1, a2, 0.0, t2);
            let b2 = lerp(a2, a3, t1, t3);
            out.push(lerp(b1, b2, t1, t2));
        }
    }
    out.push(points[points.len() - 1]);
}

/// The pen's strokes for a greeting, and the box around them: (strokes, width, bottom, top).
pub fn strokes(g: &Greeting) -> (Vec<Vec<P>>, f32, f32, f32) {
    let mut out: Vec<Vec<P>> = vec![];
    let mut x = 0.0f32;
    let mut joined: Vec<P> = vec![];
    let mut marks: Vec<Vec<P>> = vec![];
    let flush = |joined: &mut Vec<P>, out: &mut Vec<Vec<P>>| {
        if !joined.is_empty() {
            let mut v = vec![];
            smooth(joined, &mut v);
            out.push(v);
            joined.clear();
        }
    };
    for ch in g.written.chars() {
        let (base, accent) = match ch {
            'á' => ('a', Some(ACUTE)),
            other => (other, None),
        };
        if let Some(l) = LETTERS.iter().find(|l| l.c == base) {
            // letters lean a little, as handwriting does
            let at = |p: &P| (x + p.0 + p.1 * 0.16, p.1);
            // the previous letter's way out leads straight into this one: its own way in is left off
            let skip = usize::from(!joined.is_empty());
            joined.extend(l.path.iter().skip(skip).map(at));
            for m in l.marks.iter().copied().chain(accent) {
                let mut v = vec![];
                smooth(&m.iter().map(at).collect::<Vec<_>>(), &mut v);
                marks.push(v);
            }
            x += l.w;
        } else if let Some(gl) = GLYPHS.iter().find(|gl| gl.c == ch) {
            flush(&mut joined, &mut out);
            for stroke in gl.strokes {
                let mut v = vec![];
                smooth(&stroke.iter().map(|p| (x + p.0, p.1)).collect::<Vec<_>>(), &mut v);
                out.push(v);
            }
            x += gl.w;
        }
    }
    flush(&mut joined, &mut out);
    out.extend(marks);
    let all = || out.iter().flatten();
    let (x0, x1) = (all().map(|p| p.0).fold(f32::MAX, f32::min), all().map(|p| p.0).fold(f32::MIN, f32::max));
    let (y0, y1) = (all().map(|p| p.1).fold(f32::MAX, f32::min), all().map(|p| p.1).fold(f32::MIN, f32::max));
    for p in out.iter_mut().flatten() {
        p.0 -= x0;
    }
    (out, x1 - x0, y0, y1)
}

fn rainbow(t: f32) -> [u8; 3] {
    // a soft round of hues, like light through a shell
    const STOPS: [[f32; 3]; 7] = [[255.0, 94.0, 120.0], [255.0, 160.0, 72.0], [255.0, 214.0, 92.0], [102.0, 222.0, 140.0], [78.0, 196.0, 255.0], [136.0, 132.0, 255.0], [226.0, 112.0, 232.0]];
    let t = t.rem_euclid(1.0) * STOPS.len() as f32;
    let i = t as usize % STOPS.len();
    let j = (i + 1) % STOPS.len();
    let f = t - t.floor();
    [0, 1, 2].map(|k| (STOPS[i][k] + (STOPS[j][k] - STOPS[i][k]) * f) as u8)
}

fn length(path: &[P]) -> f32 {
    path.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum()
}
/// Seconds to write a greeting, to rest on it, and to fade it away.
pub fn timing(g: &Greeting) -> (f32, f32, f32) {
    let (s, ..) = strokes(g);
    let len: f32 = s.iter().map(|p| length(p)).sum();
    ((len * 0.17 + s.len() as f32 * 0.06).clamp(1.6, 3.8), 1.5, 0.6)
}
/// Which greeting shows at time `t`, and how far into its turn it is.
pub fn at(t: f32) -> (usize, f32) {
    let spans: Vec<f32> = GREETINGS.iter().map(|g| {
        let (a, b, c) = timing(g);
        a + b + c
    }).collect();
    let mut t = t.max(0.0) % spans.iter().sum::<f32>();
    for (i, s) in spans.iter().enumerate() {
        if t < *s {
            return (i, t);
        }
        t -= s;
    }
    (0, 0.0)
}

/// Write a greeting into `area`: `done` of the way (0 to 1), at `fade` opacity.
pub fn write(c: &mut Canvas, g: &Greeting, area: Rect, done: f32, fade: f32) {
    let (paths, w, y0, y1) = strokes(g);
    // every word is set at the same size unless it is too wide
    let unit = (area.w / w.max(1.0)).min(area.h / (y1 - y0).max(3.0));
    let (ox, base) = (area.x + (area.w - w * unit) / 2.0, area.y + area.h / 2.0 + (y1 + y0) / 2.0 * unit);
    let pen = (unit * 0.13).max(2.0);
    let total: f32 = paths.iter().map(|p| length(p) + 0.35).sum();
    let mut left = done.clamp(0.0, 1.0) * total;
    let mut tip = None;
    let mut gone = 0.0;
    for path in &paths {
        if left <= 0.0 {
            break;
        }
        let mut drawn: Vec<(P, f32)> = vec![];
        let mut along = 0.0;
        for (i, p) in path.iter().enumerate() {
            if i > 0 {
                let step = (p.0 - path[i - 1].0).hypot(p.1 - path[i - 1].1);
                if along + step > left {
                    break;
                }
                along += step;
            }
            drawn.push(((ox + p.0 * unit, base - p.1 * unit), (gone + along) / total));
        }
        // soft light around the ink, then the ink itself, in short coloured stretches
        for (size, strength) in [(2.5f32, 0.08f32), (1.7, 0.10), (1.0, 1.0)] {
            let alpha = (255.0 * strength * fade) as u8;
            // long stretches for the faint light, so its joints do not show
            let chunk = if strength < 1.0 { 28 } else { 5 };
            let mut i = 0;
            while i + 1 < drawn.len() {
                let end = (i + chunk).min(drawn.len() - 1);
                let color = rainbow(drawn[(i + end) / 2].1 * 0.92 + 0.02);
                let color = [color[0], color[1], color[2], alpha];
                let points: Vec<P> = drawn[i..=end].iter().map(|d| d.0).collect();
                c.polyline(&points, pen * size, color);
                // round joints and ends (only where the ink is solid, so light does not pile up)
                if strength >= 1.0 {
                    c.fill_circle(points[0].0, points[0].1, pen / 2.0, color);
                    c.fill_circle(points[points.len() - 1].0, points[points.len() - 1].1, pen / 2.0, color);
                }
                i = end;
            }
            // a dot or a very short mark
            if drawn.len() == 1 {
                let color = rainbow(drawn[0].1);
                c.fill_circle(drawn[0].0.0, drawn[0].0.1, pen * size / 2.0, [color[0], color[1], color[2], alpha]);
            }
        }
        if let Some((p, s)) = drawn.last() {
            tip = Some((*p, *s));
        }
        left -= length(path) + 0.35;
        gone += length(path) + 0.35;
    }
    if done < 1.0 {
        if let Some((p, _)) = tip {
            c.fill_circle(p.0, p.1, pen * 0.85, [255, 255, 255, (60.0 * fade) as u8]);
            c.fill_circle(p.0, p.1, pen * 0.28, [255, 255, 255, (230.0 * fade) as u8]);
        }
    }
}

/// The welcome screen's backdrop, made once for a size: deep colours, softly lit.
pub fn backdrop(w: u32, h: u32) -> Pixmap {
    let small = crate::art::render("art/mesh/first-light", (w / 6).max(2), (h / 6).max(2)).unwrap_or_else(|| Pixmap::new(2, 2).expect("tiny"));
    let mut pm = Pixmap::new(w.max(1), h.max(1)).expect("backdrop");
    let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
    pm.draw_pixmap(0, 0, small.as_ref(), &paint, tiny_skia::Transform::from_scale(w as f32 / small.width() as f32, h as f32 / small.height() as f32), None);
    // dim it, more toward the edges, so the writing shines
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    for (i, px) in pm.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % w as usize) as f32, (i / w as usize) as f32);
        let d = ((x - cx) / cx.max(1.0)).powi(2) + ((y - cy) / cy.max(1.0)).powi(2);
        let k = 0.34 - 0.13 * d.min(1.6);
        for v in px.iter_mut().take(3) {
            *v = (f32::from(*v) * k) as u8;
        }
        px[3] = 255;
    }
    pm
}

/// Draw the whole screen at time `t` (seconds since it appeared). `size`: logical width and height.
pub fn draw(c: &mut Canvas, size: (f32, f32), t: f32) {
    let (w, h) = size;
    let (i, into) = at(t);
    let g = &GREETINGS[i];
    let (writing, rest, away) = timing(g);
    let progress = {
        // the hand starts gently and settles
        let x = (into / writing).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x) * 0.5 + x * 0.5
    };
    let fade = if into > writing + rest { (1.0 - (into - writing - rest) / away).clamp(0.0, 1.0) } else { 1.0 };
    write(c, g, Rect::new(w * 0.14, h * 0.2, w * 0.72, h * 0.46), progress, fade);
    // the hint, in the same language, breathing gently
    let appear = (into / 0.5).clamp(0.0, 1.0) * fade;
    let breathe = 0.72 + 0.28 * (t * 2.2).sin();
    let size = (h * 0.024).clamp(13.0, 24.0);
    let tw = c.text_width(g.hint, size, false);
    c.text((w - tw) / 2.0, h - (h * 0.1).max(48.0), g.hint, size, false, [255, 255, 255, (235.0 * appear * breathe) as u8]);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_greeting_is_written_stroke_by_stroke() {
        for g in &GREETINGS {
            // every character has its handwriting
            for ch in g.written.chars() {
                assert!(ch == 'á' || LETTERS.iter().any(|l| l.c == ch) || GLYPHS.iter().any(|x| x.c == ch), "{}: no strokes for {ch}", g.language);
            }
            let (s, w, y0, y1) = strokes(g);
            assert!(!s.is_empty() && w > 1.0 && y1 > y0 && y1 <= 2.1 && y0 >= -1.0, "{} {w} {y0} {y1}", g.language);
            assert!(s.iter().all(|p| p.iter().all(|q| q.0.is_finite() && q.1.is_finite() && q.0 >= -0.001 && q.0 <= w + 0.001)), "{}", g.language);
            let ink = |done: f32| {
                let mut c = Canvas::new(480, 270);
                write(&mut c, g, Rect::new(20.0, 20.0, 440.0, 230.0), done, 1.0);
                c.pm.data().chunks_exact(4).filter(|p| p[3] > 200).count()
            };
            let (none, half, all) = (ink(0.0), ink(0.5), ink(1.0));
            assert!(none == 0 && half > 100 && all > half * 13 / 10, "{}: {none} {half} {all}", g.language);
        }
        // the languages take turns, and come round again
        assert_eq!(at(0.0).0, 0);
        let (a, b, c) = timing(&GREETINGS[0]);
        assert_eq!(at(a + b + c + 0.1).0, 1);
        let all: f32 = GREETINGS.iter().map(|g| { let (a, b, c) = timing(g); a + b + c }).sum();
        assert_eq!(at(all + 0.05).0, 0);
    }
}
