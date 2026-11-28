//! Text beyond what the interface font covers: other scripts (found in the system's Noto fonts), colour emoji,
//! right-to-left text and the joining and reordering that Arabic, Indic and other scripts need.
//!
//! Fonts are read when first needed and kept; glyphs are drawn from outlines one at a time (large Chinese, Japanese
//! and Korean fonts are never processed as a whole).
use std::collections::HashMap;
use std::sync::Mutex;
use tiny_skia::Pixmap;

/// A fallback font: its file and, for collections, which face.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontId(pub u16);

struct Loaded {
    data: &'static [u8],
    index: u32,
}

/// Which face of the CJK collection suits the user's language (the same characters are drawn differently).
fn cjk_face() -> u32 {
    let lang = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default();
    match lang.as_str() {
        l if l.starts_with("ja") => 0,
        l if l.starts_with("ko") => 1,
        l if l.starts_with("zh_TW") => 3,
        l if l.starts_with("zh_HK") || l.starts_with("zh_MO") => 4,
        _ => 2,
    }
}

const NOTO: &str = "/usr/share/fonts/noto";
const CJK: [&str; 2] = ["/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"];
const EMOJI: [&str; 3] = ["/usr/share/fonts/noto/NotoColorEmoji.ttf", "/usr/share/fonts/noto-color-emoji/NotoColorEmoji.ttf", "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf"];

/// Unicode ranges and the Noto Sans family that covers them.
const SCRIPTS: &[(u32, u32, &str)] = &[
    (0x0530, 0x058F, "Armenian"), (0x0590, 0x05FF, "Hebrew"), (0x0600, 0x06FF, "Arabic"), (0x0700, 0x074F, "Syriac"), (0x0750, 0x077F, "Arabic"), (0x0780, 0x07BF, "Thaana"), (0x08A0, 0x08FF, "Arabic"),
    (0x0900, 0x097F, "Devanagari"), (0x0980, 0x09FF, "Bengali"), (0x0A00, 0x0A7F, "Gurmukhi"), (0x0A80, 0x0AFF, "Gujarati"), (0x0B00, 0x0B7F, "Oriya"), (0x0B80, 0x0BFF, "Tamil"), (0x0C00, 0x0C7F, "Telugu"),
    (0x0C80, 0x0CFF, "Kannada"), (0x0D00, 0x0D7F, "Malayalam"), (0x0D80, 0x0DFF, "Sinhala"), (0x0E00, 0x0E7F, "Thai"), (0x0E80, 0x0EFF, "Lao"), (0x1000, 0x109F, "Myanmar"), (0x10A0, 0x10FF, "Georgian"),
    (0x1200, 0x139F, "Ethiopic"), (0x13A0, 0x13FF, "Cherokee"), (0x1400, 0x167F, "CanadianAboriginal"), (0x1780, 0x17FF, "Khmer"), (0x1800, 0x18AF, "Mongolian"), (0xFB1D, 0xFB4F, "Hebrew"), (0xFB50, 0xFDFF, "Arabic"), (0xFE70, 0xFEFF, "Arabic"),
];

fn is_cjk(c: u32) -> bool {
    matches!(c, 0x1100..=0x11FF | 0x2E80..=0x2FDF | 0x2FF0..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xF900..=0xFAFF | 0xFE10..=0xFE1F | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x1B000..=0x1B16F | 0x20000..=0x3FFFF)
}
/// Characters usually shown as pictures.
pub fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2300..=0x23FF)
}
/// Joiners, selectors and marks that stay with the character before them.
fn sticks(c: char) -> bool {
    matches!(c as u32, 0x200C | 0x200D | 0xFE00..=0xFE0F | 0x20E3 | 0xE0020..=0xE007F | 0x1F3FB..=0x1F3FF | 0x0300..=0x036F)
        || matches!(unicode_properties_mark(c), true)
}
fn unicode_properties_mark(c: char) -> bool {
    use unicode_script::{Script, UnicodeScript};
    c.script() == Script::Inherited
}

/// A character of a script whose letters join, reorder or run right to left: only a font made for the script, shaped,
/// draws it properly (a general font that merely has the glyph does not).
pub fn is_complex(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0x0900..=0x0DFF | 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x1800..=0x18AF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}
/// Does drawing this text need shaping (as opposed to one glyph per character, left to right)?
pub fn needs_shaping(s: &str) -> bool {
    s.chars().any(|c| {
        let n = c as u32;
        matches!(n, 0x0590..=0x08FF | 0x0900..=0x0DFF | 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x1800..=0x18AF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x200D | 0xFE0F | 0x20E3 | 0x1F1E6..=0x1F1FF | 0x1F3FB..=0x1F3FF | 0x0300..=0x036F)
    })
}

#[derive(Default)]
struct Store {
    paths: Vec<(String, u32)>,
    loaded: Vec<Option<Loaded>>,
}
static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// The font of a file (read once, kept for the life of the program).
fn open(path: &str, index: u32) -> Option<FontId> {
    let mut guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let store = guard.get_or_insert_with(Store::default);
    if let Some(i) = store.paths.iter().position(|p| p.0 == path && p.1 == index) {
        return store.loaded[i].as_ref().map(|_| FontId(i as u16));
    }
    let loaded = std::fs::read(path).ok().and_then(|bytes| {
        let data: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        ttf_parser::Face::parse(data, index).ok().map(|_| Loaded { data, index })
    });
    let ok = loaded.is_some();
    store.paths.push((path.to_string(), index));
    store.loaded.push(loaded);
    ok.then(|| FontId(store.loaded.len() as u16 - 1))
}
fn data(f: FontId) -> Option<(&'static [u8], u32)> {
    let guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref()?.loaded.get(f.0 as usize)?.as_ref().map(|l| (l.data, l.index))
}
fn has(f: FontId, c: char) -> bool {
    data(f).and_then(|(d, i)| ttf_parser::Face::parse(d, i).ok()).is_some_and(|face| face.glyph_index(c).is_some())
}

/// A system font with this character.
pub fn font_for(c: char) -> Option<FontId> {
    let n = c as u32;
    let first = |paths: &[&str], index: u32| paths.iter().find_map(|p| open(p, index)).filter(|f| has(*f, c));
    if is_emoji(c) {
        if let Some(f) = first(&EMOJI, 0) {
            return Some(f);
        }
    }
    if is_cjk(n) {
        if let Some(f) = first(&CJK, cjk_face()) {
            return Some(f);
        }
    }
    if let Some((_, _, name)) = SCRIPTS.iter().find(|r| n >= r.0 && n <= r.1) {
        if let Some(f) = first(&[&format!("{NOTO}/NotoSans{name}-Regular.ttf")], 0) {
            return Some(f);
        }
    }
    let rest = [format!("{NOTO}/NotoSansSymbols2-Regular.ttf"), format!("{NOTO}/NotoSansSymbols-Regular.ttf"), format!("{NOTO}/NotoSansMath-Regular.ttf"), "/usr/share/fonts/TTF/DejaVuSans.ttf".into()];
    rest.iter().find_map(|p| open(p, 0).filter(|f| has(*f, c))).or_else(|| first(&EMOJI, 0)).or_else(|| first(&CJK, cjk_face()))
}

/// A piece of a line, in the order it is shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    /// Characters the interface's own fonts draw.
    Own(String),
    /// Characters for a fallback font; `rtl`: written right to left.
    Other { font: FontId, text: String, rtl: bool },
}

/// Split a line into runs in visual order. `own` says whether the interface fonts have a character.
pub fn runs(s: &str, mut own: impl FnMut(char) -> bool) -> Vec<Run> {
    let bidi = unicode_bidi::BidiInfo::new(s, None);
    let mut pieces: Vec<(std::ops::Range<usize>, bool)> = vec![];
    for para in &bidi.paragraphs {
        let (levels, visual) = bidi.visual_runs(para, para.range.clone());
        for r in visual {
            let rtl = levels[r.start].is_rtl();
            pieces.push((r, rtl));
        }
    }
    let mut out: Vec<Run> = vec![];
    let mut chosen: HashMap<char, Option<FontId>> = HashMap::new();
    for (range, rtl) in pieces {
        // within one direction: group by the font each character needs
        let mut group: Vec<(Option<FontId>, String)> = vec![];
        let chars: Vec<char> = s[range].chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            let next_is_selector = chars.get(i + 1) == Some(&'\u{FE0F}') || chars.get(i + 1) == Some(&'\u{20E3}');
            let prev = group.last().map(|g| g.0);
            let font = if sticks(c) && prev.is_some() {
                prev.flatten()
            } else if next_is_selector || chars.get(i.wrapping_sub(1)) == Some(&'\u{200D}') {
                // "❤️" and the parts of a joined emoji come from the emoji font
                *chosen.entry(c).or_insert_with(|| EMOJI.iter().find_map(|p| open(p, 0)).filter(|f| has(*f, c)).or_else(|| font_for(c)))
            } else if own(c) && !(is_emoji(c) && c as u32 >= 0x1F000) {
                None
            } else {
                // spaces and punctuation inside a foreign run stay with it, so words keep their shaping
                match prev.flatten() {
                    Some(f) if (c == ' ' || c.is_ascii_punctuation()) && has(f, c) => Some(f),
                    _ => *chosen.entry(c).or_insert_with(|| font_for(c)),
                }
            };
            match group.last_mut() {
                Some(g) if g.0 == font => g.1.push(c),
                _ => group.push((font, c.to_string())),
            }
        }
        // a right-to-left stretch lays its groups out from the right
        if rtl {
            group.reverse();
        }
        for (font, text) in group {
            out.push(match font {
                Some(font) => Run::Other { font, text, rtl },
                // the interface fonts draw one glyph per character: put right-to-left leftovers in visual order
                None => Run::Own(if rtl { text.chars().rev().collect() } else { text }),
            });
        }
    }
    out
}

/// A placed glyph of a shaped run: its number, and where it goes relative to the run's start (pixels, y downwards).
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub glyph: u16,
    pub x: f32,
    pub y: f32,
}

/// Shape a run: its glyphs and total advance at `size` pixels per em.
pub fn shape(font: FontId, text: &str, rtl: bool, size: f32) -> (Vec<Placed>, f32) {
    let Some((bytes, index)) = data(font) else { return (vec![], 0.0) };
    let Some(face) = rustybuzz::Face::from_slice(bytes, index) else { return (vec![], 0.0) };
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    buffer.set_direction(if rtl { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
    let shaped = rustybuzz::shape(&face, &[], buffer);
    let k = size / face.units_per_em() as f32;
    let colour = is_colour(font);
    let mut pen = 0.0;
    let mut out = vec![];
    for (g, p) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        out.push(Placed { glyph: g.glyph_id as u16, x: pen + p.x_offset as f32 * k, y: -(p.y_offset as f32) * k });
        // emoji pictures are a little wider than their font claims at text sizes
        pen += if colour && p.x_advance != 0 { size * 1.22 } else { p.x_advance as f32 * k };
    }
    (out, pen)
}

/// Is this a font of pictures?
pub fn is_colour(font: FontId) -> bool {
    data(font).and_then(|(d, i)| ttf_parser::Face::parse(d, i).ok()).is_some_and(|f| f.tables().cbdt.is_some() || f.tables().sbix.is_some())
}

/// A coverage mask for an outline glyph: (left, bottom relative to the baseline, width, height, alpha).
pub fn mask(font: FontId, glyph: u16, size: f32) -> Option<(i32, i32, usize, usize, Vec<u8>)> {
    let (bytes, index) = data(font)?;
    let face = ttf_parser::Face::parse(bytes, index).ok()?;
    let id = ttf_parser::GlyphId(glyph);
    let mut path = Path::default();
    let b = face.outline_glyph(id, &mut path)?;
    let k = size / face.units_per_em() as f32;
    let (left, bottom) = ((b.x_min as f32 * k).floor(), (b.y_min as f32 * k).floor());
    let (right, top) = ((b.x_max as f32 * k).ceil(), (b.y_max as f32 * k).ceil());
    let (w, h) = ((right - left).max(1.0) as usize, (top - bottom).max(1.0) as usize);
    if w > 2048 || h > 2048 {
        return None;
    }
    let at = |p: (f32, f32)| ab_glyph_rasterizer::point(p.0 * k - left, top - p.1 * k);
    let mut r = ab_glyph_rasterizer::Rasterizer::new(w, h);
    for s in &path.segments {
        match *s {
            Segment::Line(a, b) => r.draw_line(at(a), at(b)),
            Segment::Quad(a, b, c) => r.draw_quad(at(a), at(b), at(c)),
            Segment::Cubic(a, b, c, d) => r.draw_cubic(at(a), at(b), at(c), at(d)),
        }
    }
    let mut out = vec![0u8; w * h];
    r.for_each_pixel(|i, v| out[i] = (v.clamp(0.0, 1.0) * 255.0) as u8);
    Some((left as i32, bottom as i32, w, h, out))
}

/// An emoji picture, scaled to suit text of `size` pixels.
pub fn picture(font: FontId, glyph: u16, size: f32) -> Option<Pixmap> {
    let (bytes, index) = data(font)?;
    let face = ttf_parser::Face::parse(bytes, index).ok()?;
    let img = face.glyph_raster_image(ttf_parser::GlyphId(glyph), size.ceil().min(512.0) as u16)?;
    if img.format != ttf_parser::RasterImageFormat::PNG {
        return None;
    }
    let src = Pixmap::decode_png(img.data).ok()?;
    let h = (size * 1.18).round().max(1.0);
    let k = h / src.height() as f32;
    let w = (src.width() as f32 * k).round().max(1.0);
    let mut out = Pixmap::new(w as u32, h as u32)?;
    let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
    out.draw_pixmap(0, 0, src.as_ref(), &paint, tiny_skia::Transform::from_scale(w / src.width() as f32, k), None);
    Some(out)
}

#[derive(Default)]
struct Path {
    segments: Vec<Segment>,
    start: (f32, f32),
    at: (f32, f32),
}
enum Segment {
    Line((f32, f32), (f32, f32)),
    Quad((f32, f32), (f32, f32), (f32, f32)),
    Cubic((f32, f32), (f32, f32), (f32, f32), (f32, f32)),
}
impl ttf_parser::OutlineBuilder for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        (self.start, self.at) = ((x, y), (x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.segments.push(Segment::Line(self.at, (x, y)));
        self.at = (x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.segments.push(Segment::Quad(self.at, (x1, y1), (x, y)));
        self.at = (x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.segments.push(Segment::Cubic(self.at, (x1, y1), (x2, y2), (x, y)));
        self.at = (x, y);
    }
    fn close(&mut self) {
        if self.at != self.start {
            self.segments.push(Segment::Line(self.at, self.start));
            self.at = self.start;
        }
    }
}
