//! Markdown drawn as a formatted document: headings, emphasis, lists and check boxes, quotes, code, tables, links,
//! pictures, the small amount of HTML READMEs use, and text colours (`{red}…{/}`, `{#3af}…{/}`, or
//! `<span style="color:…">` / `<font color="…">`). Used by desktop sticky notes and the Markdown reader.
use crate::{Canvas, Face, Rect};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;
use std::sync::Arc;
use tiny_skia::Pixmap;

pub type Rgba = [u8; 4];

#[derive(Clone, Debug)]
pub struct Style {
    /// Body text size.
    pub size: f32,
    pub text: Rgba,
    pub dim: Rgba,
    pub accent: Rgba,
    /// Behind code and quotes.
    pub panel: Rgba,
    pub rule: Rgba,
    /// A single line end starts a new line (notes), rather than being a space (documents).
    pub breaks: bool,
}

/// Colours that can be named in a document: (name, on dark, on light).
pub const COLORS: [(&str, [u8; 3], [u8; 3]); 10] = [
    ("red", [255, 120, 120], [190, 30, 40]),
    ("orange", [255, 170, 90], [180, 85, 0]),
    ("yellow", [250, 214, 90], [135, 100, 0]),
    ("green", [120, 220, 145], [20, 125, 60]),
    ("teal", [95, 215, 210], [0, 115, 120]),
    ("blue", [120, 185, 255], [20, 90, 200]),
    ("purple", [195, 160, 255], [110, 60, 190]),
    ("pink", [255, 150, 205], [180, 35, 115]),
    ("gray", [170, 178, 195], [95, 100, 115]),
    ("white", [255, 255, 255], [20, 20, 25]),
];

/// A colour written as a name, `#rgb` or `#rrggbb`.
pub fn color(name: &str, light_background: bool) -> Option<Rgba> {
    let name = name.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
    if let Some(hex) = name.strip_prefix('#') {
        let v = u32::from_str_radix(hex, 16).ok()?;
        return match hex.len() {
            3 => Some([((v >> 8) & 15) as u8 * 17, ((v >> 4) & 15) as u8 * 17, (v & 15) as u8 * 17, 255]),
            6 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]),
            _ => None,
        };
    }
    let name = if name == "grey" { "gray" } else { &name };
    COLORS.iter().find(|c| c.0 == name).map(|c| {
        let v = if light_background { c.2 } else { c.1 };
        [v[0], v[1], v[2], 255]
    })
}

#[derive(Debug)]
enum Draw {
    Text { x: f32, y: f32, text: String, size: f32, face: Face, color: Rgba },
    Fill { rect: Rect, radius: f32, color: Rgba },
    Stroke { rect: Rect, radius: f32, color: Rgba },
    Line { from: (f32, f32), to: (f32, f32), width: f32, color: Rgba },
    Image { rect: Rect, image: Arc<Pixmap> },
}

/// A laid-out document; positions are relative to its top-left corner.
#[derive(Debug, Default)]
pub struct Doc {
    items: Vec<(f32, f32, Draw)>,
    pub height: f32,
    /// Where each link is, and its target.
    pub links: Vec<(Rect, String)>,
    /// Check boxes: where, the byte offset of the character between the brackets in the source, and whether ticked.
    pub tasks: Vec<(Rect, usize, bool)>,
    /// Headings: anchor name and height from the top.
    pub anchors: Vec<(String, f32)>,
    /// Headings in order: level (1 to 6), text and height from the top.
    pub headings: Vec<(u8, String, f32)>,
    /// Code blocks: where each is, and its text.
    pub code: Vec<(Rect, String)>,
}
impl Doc {
    fn push(&mut self, top: f32, bottom: f32, d: Draw) {
        self.items.push((top, bottom, d));
    }
    /// Draw with the top-left corner at (x, y); only what is inside `view` (screen coordinates) is drawn.
    pub fn draw(&self, c: &mut Canvas, x: f32, y: f32, view: Rect) {
        for (top, bottom, d) in &self.items {
            if y + bottom < view.y || y + top > view.bottom() {
                continue;
            }
            match d {
                Draw::Text { x: tx, y: ty, text, size, face, color } => {
                    c.text_face(x + tx, y + ty, text, *size, *face, *color);
                }
                Draw::Fill { rect, radius, color } => c.fill_rrect(Rect::new(x + rect.x, y + rect.y, rect.w, rect.h), *radius, *color),
                Draw::Stroke { rect, radius, color } => c.stroke_rrect(Rect::new(x + rect.x, y + rect.y, rect.w, rect.h), *radius, 1.2, *color),
                Draw::Line { from, to, width, color } => c.line(x + from.0, y + from.1, x + to.0, y + to.1, *width, *color),
                Draw::Image { rect, image } => {
                    let k = rect.w * c.scale() / image.width() as f32;
                    c.draw_image_k(x + rect.x, y + rect.y, image, k, 4.0);
                }
            }
        }
    }
    pub fn link_at(&self, x: f32, y: f32) -> Option<&str> {
        self.links.iter().find(|(r, _)| r.contains(x, y)).map(|(_, l)| l.as_str())
    }
    pub fn task_at(&self, x: f32, y: f32) -> Option<(usize, bool)> {
        self.tasks.iter().find(|(r, ..)| r.inset(-4.0).contains(x, y)).map(|(_, at, on)| (*at, *on))
    }
    /// The words of the document, line by line (tests, searching).
    pub fn lines(&self) -> Vec<String> {
        let mut out: Vec<(f32, String)> = vec![];
        for (_, _, d) in &self.items {
            if let Draw::Text { y, text, .. } = d {
                match out.last_mut() {
                    Some((ly, s)) if (*ly - y).abs() < 0.5 => s.push_str(text),
                    _ => out.push((*y, text.clone())),
                }
            }
        }
        out.into_iter().map(|(_, s)| s.trim().to_string()).collect()
    }
    /// Every place `query` appears (ignoring case), top to bottom; a match is one box per run of text it crosses.
    pub fn find(&self, c: &mut Canvas, query: &str) -> Vec<Vec<Rect>> {
        let lower = |s: &str| s.chars().map(|ch| ch.to_lowercase().next().unwrap_or(ch)).collect::<Vec<char>>();
        let needle = lower(query);
        if needle.is_empty() {
            return vec![];
        }
        // runs sharing a baseline make a line
        let mut lines: Vec<(f32, Vec<(f32, &str, f32, Face)>)> = vec![];
        for (_, _, d) in &self.items {
            if let Draw::Text { x, y, text, size, face, .. } = d {
                match lines.last_mut() {
                    Some((ly, runs)) if (*ly - y).abs() < 0.5 => runs.push((*x, text, *size, *face)),
                    _ => lines.push((*y, vec![(*x, text, *size, *face)])),
                }
            }
        }
        let mut found = vec![];
        for (y, runs) in lines {
            let mut chars = vec![];
            let mut at = vec![];
            for (k, run) in runs.iter().enumerate() {
                for (i, ch) in lower(run.1).into_iter().enumerate() {
                    chars.push(ch);
                    at.push((k, i));
                }
            }
            let mut from = 0;
            while from + needle.len() <= chars.len() && found.len() < 5000 {
                if chars[from..from + needle.len()] != needle[..] {
                    from += 1;
                    continue;
                }
                let mut boxes = vec![];
                let mut i = from;
                while i < from + needle.len() {
                    let (k, first) = at[i];
                    let mut end = i;
                    while end < from + needle.len() && at[end].0 == k {
                        end += 1;
                    }
                    let (x, text, size, face) = runs[k];
                    let before: String = text.chars().take(first).collect();
                    let part: String = text.chars().skip(first).take(end - i).collect();
                    let a = c.text_width_face(&before, size, face);
                    let w = c.text_width_face(&part, size, face);
                    boxes.push(Rect::new(x + a, y - size, w, size * 1.35));
                    i = end;
                }
                found.push(boxes);
                from += needle.len();
            }
        }
        found
    }
    /// The colour a word is drawn in (tests).
    pub fn color_of(&self, word: &str) -> Option<Rgba> {
        self.items.iter().find_map(|(_, _, d)| match d {
            Draw::Text { text, color, .. } if text.trim() == word => Some(*color),
            _ => None,
        })
    }
    pub fn face_of(&self, word: &str) -> Option<Face> {
        self.items.iter().find_map(|(_, _, d)| match d {
            Draw::Text { text, face, .. } if text.trim() == word => Some(*face),
            _ => None,
        })
    }
    pub fn images(&self) -> usize {
        self.items.iter().filter(|i| matches!(i.2, Draw::Image { .. })).count()
    }
}

/// Tick or untick the check box whose mark is at byte `at` of `source`.
pub fn toggle_task(source: &str, at: usize) -> Option<String> {
    let mark = source.get(at..at + 1)?;
    let new = match mark {
        " " => "x",
        "x" | "X" => " ",
        _ => return None,
    };
    Some(format!("{}{new}{}", &source[..at], &source[at + 1..]))
}

#[derive(Clone, Debug, Default)]
struct Look {
    bold: u32,
    italic: u32,
    strike: u32,
    underline: u32,
    code: u32,
    mark: u32,
    colors: Vec<Rgba>,
    links: Vec<usize>,
}

#[derive(Clone, Debug)]
enum Piece {
    Word { text: String, face: Face, size: f32, color: Rgba, back: Option<Rgba>, strike: bool, underline: bool, link: Option<usize> },
    Image { src: String, alt: String, width: Option<f32>, link: Option<usize> },
    Break,
}

struct Table {
    align: Vec<Alignment>,
    rows: Vec<Vec<Vec<Piece>>>,
}

struct Builder<'a> {
    c: &'a mut Canvas,
    s: &'a Style,
    images: &'a mut dyn FnMut(&str) -> Option<Arc<Pixmap>>,
    light: bool,
    width: f32,
    doc: Doc,
    y: f32,
    look: Look,
    urls: Vec<String>,
    pieces: Vec<Piece>,
    /// Heading level while inside one.
    heading: Option<u8>,
    centred: u32,
    /// (number of the next item, or none for bullets) for each open list.
    lists: Vec<Option<u64>>,
    quotes: Vec<f32>,
    code: Option<String>,
    table: Option<Table>,
    /// The bullet, number or check box waiting for its item's first line.
    marker: Option<Marker>,
    image: Option<(String, String)>,
}

enum Marker {
    Bullet,
    Number(u64),
    Task { done: bool, at: usize },
}

fn is_light(c: Rgba) -> bool {
    // dark text means a light background
    (c[0] as u32 * 3 + c[1] as u32 * 6 + c[2] as u32) / 10 < 128
}

/// A heading's anchor, as GitHub makes them.
pub fn anchor(text: &str) -> String {
    text.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_').map(|c| if c == ' ' { '-' } else { c }).collect()
}

fn decode_entities(s: &str) -> String {
    s.replace("&nbsp;", "\u{a0}").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&mdash;", "—").replace("&ndash;", "–").replace("&hellip;", "…").replace("&copy;", "©").replace("&middot;", "·").replace("&bull;", "•").replace("&rarr;", "→").replace("&amp;", "&")
}

/// The value of an attribute inside a tag's text (`href="x"`, `width=10`).
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = tag[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=').filter(|_| before_ok) else { continue };
        let rest = rest.trim_start();
        return Some(match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or("").to_string(),
            _ => rest.split(|c: char| c.is_whitespace() || c == '>' || c == '/').next().unwrap_or("").to_string(),
        });
    }
    None
}

impl Builder<'_> {
    fn base_size(&self) -> f32 {
        match self.heading {
            Some(l) => self.s.size * [1.85, 1.5, 1.28, 1.12, 1.0, 0.9][(l as usize).clamp(1, 6) - 1],
            None => self.s.size,
        }
    }
    fn indent(&self) -> f32 {
        self.lists.len() as f32 * self.s.size * 1.6 + self.quotes.len() as f32 * self.s.size * 1.1
    }
    fn word(&self, text: String) -> Piece {
        let l = &self.look;
        let code = l.code > 0;
        let bold = l.bold > 0 || self.heading.is_some();
        let face = match (code, bold, l.italic > 0) {
            (true, false, _) => Face::Mono,
            (true, true, _) => Face::MonoBold,
            (false, true, true) => Face::BoldItalic,
            (false, true, false) => Face::Bold,
            (false, false, true) => Face::Italic,
            (false, false, false) => Face::Regular,
        };
        let link = l.links.last().copied();
        let mut color = l.colors.last().copied().unwrap_or(if self.heading == Some(6) { self.s.dim } else { self.s.text });
        if link.is_some() && l.colors.is_empty() {
            color = self.s.accent;
        }
        let back = if l.mark > 0 { Some([255, 214, 70, 90]) } else if code { Some(self.s.panel) } else { None };
        let size = self.base_size() * if code { 0.92 } else { 1.0 };
        Piece::Word { text, face, size, color, back, strike: l.strike > 0, underline: l.underline > 0 || link.is_some(), link }
    }
    /// Text of the current block: split into words and the spaces between them, with `{colour}` marks applied.
    fn text(&mut self, text: &str) {
        if self.look.code > 0 {
            return self.words(text);
        }
        let mut rest = text;
        while let Some(i) = rest.find('{') {
            let tail = &rest[i + 1..];
            let Some(end) = tail.find('}').filter(|&e| e <= 20) else {
                self.words(&rest[..i + 1]);
                rest = tail;
                continue;
            };
            let name = &tail[..end];
            if name == "/" && !self.look.colors.is_empty() {
                self.words(&rest[..i]);
                self.look.colors.pop();
            } else if let Some(col) = color(name, self.light) {
                self.words(&rest[..i]);
                self.look.colors.push(col);
            } else {
                self.words(&rest[..i + end + 2]);
            }
            rest = &tail[end + 1..];
        }
        self.words(rest);
    }
    fn words(&mut self, text: &str) {
        let mut start = 0;
        let mut space = None;
        for (i, ch) in text.char_indices() {
            let s = ch == ' ' || ch == '\n' || ch == '\t';
            if space.is_some_and(|p| p != s) {
                let p = self.word(text[start..i].replace(['\n', '\t'], " "));
                self.pieces.push(p);
                start = i;
            }
            space = Some(s);
        }
        if start < text.len() {
            let p = self.word(text[start..].replace(['\n', '\t'], " "));
            self.pieces.push(p);
        }
    }

    // ------------------------------------------------------------------ HTML
    fn html(&mut self, html: &str) {
        let mut rest = html;
        while !rest.is_empty() {
            match rest.find('<') {
                Some(0) => {
                    if let Some(after) = rest.strip_prefix("<!--") {
                        rest = after.find("-->").map(|e| &after[e + 3..]).unwrap_or("");
                        continue;
                    }
                    // "<" that does not start a tag is text
                    let tag_like = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
                    match rest.find('>').filter(|_| tag_like) {
                        Some(e) => {
                            self.tag(&rest[1..e]);
                            rest = &rest[e + 1..];
                        }
                        None => {
                            self.text("<");
                            rest = &rest[1..];
                        }
                    }
                }
                other => {
                    let end = other.unwrap_or(rest.len());
                    let t = decode_entities(&rest[..end]);
                    // layout white space between tags means nothing
                    if !t.trim().is_empty() {
                        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                        let lead = rest[..end].starts_with(char::is_whitespace) && !self.pieces.is_empty();
                        let trail = rest[..end].ends_with(char::is_whitespace);
                        self.text(&format!("{}{t}{}", if lead { " " } else { "" }, if trail { " " } else { "" }));
                    }
                    rest = &rest[end..];
                }
            }
        }
    }
    fn tag(&mut self, tag: &str) {
        let closing = tag.starts_with('/');
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let step = |v: &mut u32| if closing { *v = v.saturating_sub(1) } else { *v += 1 };
        match name.as_str() {
            "b" | "strong" => step(&mut self.look.bold),
            "i" | "em" => step(&mut self.look.italic),
            "u" | "ins" => step(&mut self.look.underline),
            "s" | "del" | "strike" => step(&mut self.look.strike),
            "code" | "kbd" | "tt" | "samp" => step(&mut self.look.code),
            "mark" => step(&mut self.look.mark),
            "br" => self.pieces.push(Piece::Break),
            "span" | "font" => {
                if closing {
                    self.look.colors.pop();
                } else {
                    let named = attribute(tag, "color").or_else(|| attribute(tag, "style").and_then(|s| s.split(';').find_map(|d| d.trim().strip_prefix("color:").map(|v| v.trim().to_string()))));
                    // a span without a colour still has its closing tag
                    let col = named.and_then(|n| color(&n, self.light)).or_else(|| self.look.colors.last().copied()).unwrap_or(self.s.text);
                    self.look.colors.push(col);
                }
            }
            "a" => {
                if closing {
                    self.look.links.pop();
                } else if let Some(h) = attribute(tag, "href") {
                    self.urls.push(h);
                    self.look.links.push(self.urls.len() - 1);
                }
            }
            "img" => {
                if let Some(src) = attribute(tag, "src") {
                    let width = attribute(tag, "width").and_then(|w| w.trim_end_matches("px").parse().ok());
                    self.pieces.push(Piece::Image { src, alt: attribute(tag, "alt").unwrap_or_default(), width, link: self.look.links.last().copied() });
                }
            }
            "p" | "div" | "center" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr" | "li" | "details" | "summary" => {
                self.flush(true);
                let heading = name.strip_prefix('h').and_then(|n| n.parse::<u8>().ok());
                if closing {
                    if heading.is_some() {
                        self.heading = None;
                    }
                    if name == "center" || self.centred > 0 && matches!(name.as_str(), "p" | "div") || heading.is_some() && self.centred > 0 {
                        self.centred = self.centred.saturating_sub(1);
                    }
                } else {
                    self.heading = heading.or(self.heading);
                    if name == "center" || attribute(tag, "align").is_some_and(|a| a.eq_ignore_ascii_case("center")) {
                        self.centred += 1;
                    }
                    if name == "li" {
                        self.marker = Some(Marker::Bullet);
                    }
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ layout
    /// Break pieces into lines no wider than `width` and place them from (x, self.y). Returns the height used.
    fn place(&mut self, pieces: Vec<Piece>, x: f32, width: f32, align: Alignment) -> f32 {
        let top = self.y;
        let width = width.max(self.s.size * 3.0);
        // (piece, width)
        let mut line: Vec<(Piece, f32)> = vec![];
        let mut used = 0.0;
        let mut queue: std::collections::VecDeque<Piece> = pieces.into();
        while let Some(p) = queue.pop_front() {
            match p {
                Piece::Break => {
                    self.emit(std::mem::take(&mut line), x, width, align);
                    used = 0.0;
                }
                Piece::Image { ref src, ref alt, width: wanted, link } => {
                    match (self.images)(src) {
                        Some(img) => {
                            let natural = wanted.unwrap_or(img.width() as f32).min(width);
                            // badges sit in a line; big pictures take their own
                            let h = natural * img.height() as f32 / img.width().max(1) as f32;
                            let h_limit = 900.0;
                            let (w, h) = if h > h_limit { (natural * h_limit / h, h_limit) } else { (natural, h) };
                            if used + w > width && !line.is_empty() {
                                self.emit(std::mem::take(&mut line), x, width, align);
                                used = 0.0;
                            }
                            used += w + 4.0;
                            line.push((Piece::Image { src: src.clone(), alt: alt.clone(), width: Some(w), link }, h));
                        }
                        // not available: its description
                        None => {
                            let label = format!("▣ {}", if alt.is_empty() { "picture" } else { alt });
                            let mut word = self.word(label);
                            if let Piece::Word { color, link: l, underline, .. } = &mut word {
                                *color = self.s.dim;
                                *l = link;
                                *underline = link.is_some();
                            }
                            queue.push_front(word);
                        }
                    }
                }
                Piece::Word { ref text, face, size, .. } => {
                    let space = text.trim().is_empty();
                    if space && line.is_empty() {
                        continue;
                    }
                    let w = self.c.text_width_face(text, size, face);
                    if used + w > width + 0.5 && !line.is_empty() {
                        self.emit(std::mem::take(&mut line), x, width, align);
                        used = 0.0;
                        if space {
                            continue;
                        }
                    }
                    if w > width && !space {
                        // a very long word is cut to fit
                        let mut cut = 0;
                        let mut part = 0.0;
                        for (i, ch) in text.char_indices() {
                            let cw = self.c.text_width_face(&text[i..i + ch.len_utf8()], size, face);
                            if part + cw > width && i > 0 {
                                break;
                            }
                            part += cw;
                            cut = i + ch.len_utf8();
                        }
                        let (mut head, mut tail) = (p.clone(), p.clone());
                        if let (Piece::Word { text: a, .. }, Piece::Word { text: b, .. }) = (&mut head, &mut tail) {
                            *b = a.split_off(cut);
                        }
                        line.push((head, part));
                        self.emit(std::mem::take(&mut line), x, width, align);
                        used = 0.0;
                        queue.push_front(tail);
                        continue;
                    }
                    used += w;
                    line.push((p, w));
                }
            }
        }
        self.emit(line, x, width, align);
        self.y - top
    }
    fn emit(&mut self, mut line: Vec<(Piece, f32)>, x: f32, width: f32, align: Alignment) {
        while line.last().is_some_and(|(p, _)| matches!(p, Piece::Word { text, .. } if text.trim().is_empty())) {
            line.pop();
        }
        if line.is_empty() {
            return;
        }
        let size = line.iter().filter_map(|(p, _)| if let Piece::Word { size, .. } = p { Some(*size) } else { None }).fold(0.0f32, f32::max);
        let picture = line.iter().filter_map(|(p, h)| matches!(p, Piece::Image { .. }).then_some(*h)).fold(0.0f32, f32::max);
        let text_h = if size > 0.0 { size * 1.5 } else { 0.0 };
        let h = text_h.max(picture + 4.0);
        let total: f32 = line.iter().map(|(p, w)| match p {
            Piece::Image { width, .. } => width.unwrap_or(0.0) + 4.0,
            _ => *w,
        }).sum();
        let mut cx = x + match align {
            Alignment::Center => ((width - total) / 2.0).max(0.0),
            Alignment::Right => (width - total).max(0.0),
            _ => 0.0,
        };
        let top = self.y;
        let baseline = top + (h - text_h) + size * 1.1;
        for (p, w) in line {
            match p {
                Piece::Word { text, face, size, color, back, strike, underline, link } => {
                    if let Some(b) = back {
                        self.doc.push(top, top + h, Draw::Fill { rect: Rect::new(cx - 1.0, baseline - size, w + 2.0, size * 1.32), radius: 3.0, color: b });
                    }
                    if underline {
                        self.doc.push(top, top + h, Draw::Line { from: (cx, baseline + 2.5), to: (cx + w, baseline + 2.5), width: 1.0, color: [color[0], color[1], color[2], 170] });
                    }
                    self.doc.push(top, top + h, Draw::Text { x: cx, y: baseline, text, size, face, color });
                    if strike {
                        self.doc.push(top, top + h, Draw::Line { from: (cx, baseline - size * 0.3), to: (cx + w, baseline - size * 0.3), width: 1.3, color });
                    }
                    if let Some(l) = link {
                        self.doc.links.push((Rect::new(cx, top, w, h), self.urls[l].clone()));
                    }
                    cx += w;
                }
                Piece::Image { src, width, link, .. } => {
                    if let (Some(img), Some(iw)) = ((self.images)(&src), width) {
                        let r = Rect::new(cx, top + (h - w) / 2.0, iw, w);
                        self.doc.push(top, top + h, Draw::Image { rect: r, image: img });
                        if let Some(l) = link {
                            self.doc.links.push((r, self.urls[l].clone()));
                        }
                        cx += iw + 4.0;
                    }
                }
                Piece::Break => {}
            }
        }
        self.y += h;
    }
    /// The quote bars beside the lines from `top` to here.
    fn bars(&mut self, top: f32) {
        for (k, _) in self.quotes.clone().iter().enumerate() {
            let x = k as f32 * self.s.size * 1.1 + self.lists.len() as f32 * self.s.size * 1.6;
            let y = self.y;
            self.doc.push(top, y, Draw::Fill { rect: Rect::new(x, top - 2.0, 3.0, y - top + 4.0), radius: 1.5, color: self.s.rule });
        }
    }
    /// End the current run of text (a paragraph, a heading, a list item's line).
    fn flush(&mut self, gap: bool) {
        let pieces = std::mem::take(&mut self.pieces);
        let visible = pieces.iter().any(|p| !matches!(p, Piece::Word { text, .. } if text.trim().is_empty()));
        if !visible && self.marker.is_none() {
            return;
        }
        let top = self.y;
        let x = self.indent();
        let align = if self.centred > 0 { Alignment::Center } else { Alignment::None };
        let marker = self.marker.take();
        let size = self.base_size();
        let mut shift = 0.0;
        if let Some(m) = &marker {
            let (mx, mid) = (x - self.s.size * 1.2, top + size * 0.75);
            match m {
                Marker::Bullet => self.doc.push(top, top + size * 1.5, Draw::Fill { rect: Rect::new(mx + self.s.size * 0.4, mid - 2.5, 5.0, 5.0), radius: 2.5, color: self.s.dim }),
                Marker::Number(n) => {
                    let label = format!("{n}.");
                    let w = self.c.text_width_face(&label, size, Face::Regular);
                    self.doc.push(top, top + size * 1.5, Draw::Text { x: x - w - 6.0, y: top + size * 1.1, text: label, size, face: Face::Regular, color: self.s.dim });
                }
                Marker::Task { done, at } => {
                    let side = size * 1.05;
                    let r = Rect::new(x - side - 5.0, mid - side / 2.0 + 0.5, side, side);
                    if *done {
                        self.doc.push(top, top + size * 1.5, Draw::Fill { rect: r, radius: 4.0, color: self.s.accent });
                        let white = [255, 255, 255, 255];
                        self.doc.push(top, top + size * 1.5, Draw::Line { from: (r.x + side * 0.22, r.y + side * 0.52), to: (r.x + side * 0.43, r.y + side * 0.73), width: 1.8, color: white });
                        self.doc.push(top, top + size * 1.5, Draw::Line { from: (r.x + side * 0.43, r.y + side * 0.73), to: (r.x + side * 0.8, r.y + side * 0.3), width: 1.8, color: white });
                    } else {
                        self.doc.push(top, top + size * 1.5, Draw::Stroke { rect: r.inset(0.5), radius: 4.0, color: self.s.dim });
                    }
                    self.doc.tasks.push((r, *at, *done));
                    shift = 1.0;
                }
            }
        }
        let heading_text: String = pieces.iter().filter_map(|p| if let Piece::Word { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        let width = self.width - x - shift;
        self.place(pieces, x + shift, width, align);
        if self.y <= top {
            self.y = top + size * 1.5;
        }
        if let Some(level) = self.heading {
            self.doc.anchors.push((anchor(&heading_text), top));
            self.doc.headings.push((level, heading_text.trim().to_string(), top));
            if level <= 2 {
                let y = self.y + 3.0;
                self.doc.push(y, y + 1.0, Draw::Fill { rect: Rect::new(x, y, width, 1.0), radius: 0.0, color: self.s.rule });
                self.y += 6.0;
            }
        }
        self.bars(top);
        if gap {
            self.y += self.s.size * if self.lists.is_empty() { 0.65 } else { 0.15 };
        }
    }
    fn code_block(&mut self, text: &str) {
        let x = self.indent();
        let width = self.width - x;
        let size = self.s.size * 0.9;
        let pad = self.s.size * 0.7;
        let top = self.y;
        let start = self.doc.items.len();
        self.y += pad;
        let lh = size * 1.45;
        let advance = self.c.text_width_face("m", size, Face::Mono).max(1.0);
        let columns = (((width - 2.0 * pad) / advance).floor() as usize).max(8);
        for line in text.strip_suffix('\n').unwrap_or(text).split('\n') {
            let chars: Vec<char> = line.replace('\t', "    ").chars().filter(|c| !c.is_control()).collect();
            for chunk in if chars.is_empty() { vec![&chars[..]] } else { chars.chunks(columns).collect() } {
                let y = self.y;
                self.doc.push(y, y + lh, Draw::Text { x: x + pad, y: y + size * 1.08, text: chunk.iter().collect(), size, face: Face::Mono, color: self.s.text });
                self.y += lh;
            }
        }
        self.y += pad;
        let bottom = self.y;
        self.doc.code.push((Rect::new(x, top, width, bottom - top), text.strip_suffix('\n').unwrap_or(text).to_string()));
        self.doc.items.insert(start, (top, bottom, Draw::Fill { rect: Rect::new(x, top, width, bottom - top), radius: 8.0, color: self.s.panel }));
        self.bars(top);
        self.y += self.s.size * 0.65;
    }
    fn draw_table(&mut self, table: Table) {
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return;
        }
        let x = self.indent();
        let width = self.width - x;
        let pad = self.s.size * 0.55;
        let mut natural = vec![self.s.size * 2.0; columns];
        for row in &table.rows {
            for (k, cell) in row.iter().enumerate() {
                let w: f32 = cell.iter().map(|p| match p {
                    Piece::Word { text, face, size, .. } => self.c.text_width_face(text, *size, *face),
                    Piece::Image { width, .. } => width.unwrap_or(80.0),
                    Piece::Break => 0.0,
                }).sum();
                natural[k] = natural[k].max(w + 2.0 * pad + 1.0);
            }
        }
        let total: f32 = natural.iter().sum();
        // narrow columns keep their width; wide ones share what is left
        if total > width {
            let share = width / columns as f32;
            let small: f32 = natural.iter().filter(|&&w| w <= share).sum();
            let big: f32 = total - small;
            for w in natural.iter_mut().filter(|w| **w > share) {
                *w = ((width - small) * *w / big).max(self.s.size * 3.0);
            }
        }
        let table_w: f32 = natural.iter().sum::<f32>().min(width.max(columns as f32 * self.s.size * 3.0));
        for (r, row) in table.rows.into_iter().enumerate() {
            let top = self.y;
            let start = self.doc.items.len();
            let mut bottom = top + self.s.size * 1.5 + pad;
            let mut cx = x;
            for (k, cell) in row.into_iter().enumerate() {
                self.y = top + pad / 2.0;
                self.place(cell, cx + pad, natural[k] - 2.0 * pad, table.align.get(k).copied().unwrap_or(Alignment::None));
                bottom = bottom.max(self.y + pad / 2.0);
                cx += natural[k];
            }
            if r == 0 {
                self.doc.items.insert(start, (top, bottom, Draw::Fill { rect: Rect::new(x, top, table_w, bottom - top), radius: 0.0, color: self.s.panel }));
            }
            self.doc.push(top, bottom + 1.0, Draw::Fill { rect: Rect::new(x, bottom, table_w, 1.0), radius: 0.0, color: self.s.rule });
            self.y = bottom + 1.0;
        }
        self.y += self.s.size * 0.65;
    }

    fn event(&mut self, e: Event, range: Range<usize>, source: &str) {
        match e {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {}
                Tag::Heading { level, .. } => {
                    self.flush(true);
                    if self.y > 0.0 {
                        self.y += self.s.size * 0.35;
                    }
                    self.heading = Some(match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    });
                }
                Tag::BlockQuote(_) => {
                    self.flush(true);
                    self.quotes.push(self.y);
                }
                Tag::CodeBlock(kind) => {
                    self.flush(false);
                    let _ = matches!(kind, CodeBlockKind::Fenced(_));
                    self.code = Some(String::new());
                }
                Tag::List(first) => {
                    self.flush(false);
                    self.lists.push(first);
                }
                Tag::Item => {
                    self.flush(false);
                    self.marker = Some(match self.lists.last_mut() {
                        Some(Some(n)) => {
                            let m = Marker::Number(*n);
                            *n += 1;
                            m
                        }
                        _ => Marker::Bullet,
                    });
                }
                Tag::FootnoteDefinition(name) => {
                    self.flush(true);
                    self.words(&format!("[{name}] "));
                }
                Tag::Table(align) => {
                    self.flush(true);
                    self.table = Some(Table { align, rows: vec![] });
                }
                Tag::TableHead | Tag::TableRow => {
                    if let Some(t) = self.table.as_mut() {
                        t.rows.push(vec![]);
                    }
                    if matches!(tag, Tag::TableHead) {
                        self.look.bold += 1;
                    }
                }
                Tag::TableCell => self.pieces.clear(),
                Tag::Emphasis => self.look.italic += 1,
                Tag::Strong => self.look.bold += 1,
                Tag::Strikethrough => self.look.strike += 1,
                Tag::Link { dest_url, .. } => {
                    self.urls.push(dest_url.to_string());
                    self.look.links.push(self.urls.len() - 1);
                }
                Tag::Image { dest_url, .. } => self.image = Some((dest_url.to_string(), String::new())),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => {
                    self.flush(true);
                    self.reset_inline();
                }
                TagEnd::Heading(_) => {
                    self.flush(true);
                    self.heading = None;
                    self.reset_inline();
                }
                TagEnd::BlockQuote(_) => {
                    self.flush(true);
                    self.quotes.pop();
                }
                TagEnd::CodeBlock => {
                    if let Some(t) = self.code.take() {
                        self.code_block(&t);
                    }
                }
                TagEnd::List(_) => {
                    self.flush(false);
                    self.lists.pop();
                    if self.lists.is_empty() {
                        self.y += self.s.size * 0.5;
                    }
                }
                TagEnd::Item => {
                    self.flush(true);
                    self.reset_inline();
                }
                TagEnd::TableCell => {
                    let cell = std::mem::take(&mut self.pieces);
                    if let Some(row) = self.table.as_mut().and_then(|t| t.rows.last_mut()) {
                        row.push(cell);
                    }
                }
                TagEnd::TableHead => self.look.bold = self.look.bold.saturating_sub(1),
                TagEnd::Table => {
                    if let Some(t) = self.table.take() {
                        self.draw_table(t);
                    }
                }
                TagEnd::FootnoteDefinition => self.flush(true),
                TagEnd::Emphasis => self.look.italic = self.look.italic.saturating_sub(1),
                TagEnd::Strong => self.look.bold = self.look.bold.saturating_sub(1),
                TagEnd::Strikethrough => self.look.strike = self.look.strike.saturating_sub(1),
                TagEnd::Link => {
                    self.look.links.pop();
                }
                TagEnd::Image => {
                    if let Some((src, alt)) = self.image.take() {
                        let link = self.look.links.last().copied();
                        self.pieces.push(Piece::Image { src, alt, width: None, link });
                    }
                }
                TagEnd::HtmlBlock => self.flush(true),
                _ => {}
            },
            Event::Text(t) => {
                if let Some(code) = self.code.as_mut() {
                    code.push_str(&t);
                } else if let Some((_, alt)) = self.image.as_mut() {
                    alt.push_str(&t);
                } else {
                    self.text(&t);
                }
            }
            Event::Code(t) => {
                self.look.code += 1;
                self.words(&t);
                self.look.code -= 1;
            }
            Event::Html(h) | Event::InlineHtml(h) => self.html(&h),
            Event::SoftBreak if self.s.breaks => self.pieces.push(Piece::Break),
            Event::SoftBreak => self.words(" "),
            Event::HardBreak => self.pieces.push(Piece::Break),
            Event::Rule => {
                self.flush(true);
                let y = self.y + 4.0;
                let x = self.indent();
                self.doc.push(y, y + 2.0, Draw::Fill { rect: Rect::new(x, y, self.width - x, 1.5), radius: 0.7, color: self.s.rule });
                self.y += 8.0 + self.s.size * 0.65;
            }
            Event::TaskListMarker(done) => {
                // the character between the brackets
                if let Some(i) = source.get(range.clone()).and_then(|s| s.find('[')) {
                    self.marker = Some(Marker::Task { done, at: range.start + i + 1 });
                }
            }
            Event::FootnoteReference(name) => self.words(&format!("[{name}]")),
            _ => {}
        }
    }
    /// Colours and tags left open do not run into the next block.
    fn reset_inline(&mut self) {
        self.look.colors.clear();
        self.look.mark = 0;
    }
}

/// Documents longer than this are cut off (with a note).
const MAX_SOURCE: usize = 1_500_000;

/// Lay out `source` for a column `width` wide. `images` loads the pictures it refers to.
pub fn layout(c: &mut Canvas, source: &str, width: f32, style: &Style, images: &mut dyn FnMut(&str) -> Option<Arc<Pixmap>>) -> Doc {
    let mut cut = source.len().min(MAX_SOURCE);
    while !source.is_char_boundary(cut) {
        cut -= 1;
    }
    let src = &source[..cut];
    let mut b = Builder { c, s: style, images, light: is_light(style.text), width: width.max(40.0), doc: Doc::default(), y: 0.0, look: Look::default(), urls: vec![], pieces: vec![], heading: None, centred: 0, lists: vec![], quotes: vec![], code: None, table: None, marker: None, image: None };
    let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_GFM | Options::ENABLE_HEADING_ATTRIBUTES;
    for (e, range) in Parser::new_ext(src, options).into_offset_iter() {
        b.event(e, range, src);
    }
    b.flush(false);
    if cut < source.len() {
        b.words("… (the rest of this very long document is not shown)");
        b.flush(false);
    }
    b.doc.height = b.y;
    b.doc
}

#[cfg(test)]
mod tests {
    use super::*;
    fn style() -> Style {
        Style { size: 14.0, text: [235, 238, 245, 255], dim: [160, 168, 185, 255], accent: [64, 156, 255, 255], panel: [255, 255, 255, 20], rule: [255, 255, 255, 50], breaks: false }
    }
    fn doc(src: &str, width: f32) -> Doc {
        let mut c = Canvas::new(8, 8);
        layout(&mut c, src, width, &style(), &mut |p| (p == "pic.png").then(|| Arc::new(Pixmap::new(40, 20).unwrap())))
    }

    #[test]
    fn a_readme_is_formatted_not_shown_raw() {
        let src = "# Title\n\nSome **bold** and *slanted* `code` with a [link](docs/x.md).\n\n- one\n- two\n\n1. first\n\n```sh\ncargo build\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n> quoted\n\n---\n![Logo](pic.png)\n![Missing](no.png)\n";
        let d = doc(src, 500.0);
        let lines = d.lines().join("\n");
        for raw in ["# Title", "**", "```", "|---|", "![", "](docs"] {
            assert!(!lines.contains(raw), "raw markdown shown: {raw}\n{lines}");
        }
        for want in ["Title", "Some bold and slanted code with a link.", "one", "first", "cargo build", "quoted", "▣ Missing"] {
            assert!(lines.contains(want), "missing {want}:\n{lines}");
        }
        assert_eq!((d.face_of("bold"), d.face_of("slanted"), d.face_of("code"), d.face_of("Title")), (Some(Face::Bold), Some(Face::Italic), Some(Face::Mono), Some(Face::Bold)));
        assert_eq!(d.links.len(), 1);
        assert_eq!(d.links[0].1, "docs/x.md");
        assert_eq!(d.anchors[0].0, "title");
        assert_eq!(d.images(), 1);
        assert!(d.height > 200.0);
    }
    #[test]
    fn colours_by_mark_or_html_and_check_boxes() {
        let src = "{red}alarm{/} and <span style=\"color:#00ff00\">grass</span> <font color=blue>sea</font> {not a colour} plain\n\n- [ ] milk\n- [x] bread\n";
        let d = doc(src, 400.0);
        assert_eq!(d.color_of("alarm"), color("red", false));
        assert_eq!(d.color_of("grass"), Some([0, 255, 0, 255]));
        assert_eq!(d.color_of("sea"), color("blue", false));
        assert_eq!(d.color_of("plain"), Some(style().text));
        assert!(d.lines()[0].contains("{not a colour}"), "{:?}", d.lines());
        assert_eq!(d.tasks.len(), 2);
        assert_eq!((d.tasks[0].2, d.tasks[1].2), (false, true));
        let ticked = toggle_task(src, d.tasks[0].1).unwrap();
        assert!(ticked.contains("- [x] milk") && ticked.contains("- [x] bread"), "{ticked}");
        assert!(toggle_task(&ticked, d.tasks[1].1).unwrap().contains("- [ ] bread"));
        assert!(color("#abc", true) == Some([170, 187, 204, 255]) && color("nope", true).is_none() && color("#12", false).is_none());
    }
    #[test]
    fn headings_code_blocks_and_find() {
        let mut c = Canvas::new(8, 8);
        let d = layout(&mut c, "# One\n\nfind **me** and ME\n\n## Two\n\n```sh\nrun me\n```\n", 400.0, &style(), &mut |_| None);
        let h: Vec<_> = d.headings.iter().map(|h| (h.0, h.1.as_str())).collect();
        assert_eq!(h, [(1, "One"), (2, "Two")]);
        assert!(d.headings[1].2 > d.headings[0].2);
        assert_eq!(d.code.len(), 1);
        assert_eq!(d.code[0].1, "run me");
        assert_eq!(d.find(&mut c, "me").len(), 3, "any case, plain and bold and code");
        let across = d.find(&mut c, "find me and");
        assert!(across.len() == 1 && across[0].len() >= 2 && across[0][1].x > across[0][0].x, "{across:?}");
        assert!(d.find(&mut c, "").is_empty() && d.find(&mut c, "absent").is_empty());
    }

    #[test]
    fn single_line_ends_break_only_for_notes() {
        let mut c = Canvas::new(8, 8);
        let lines = |c: &mut Canvas, breaks| layout(c, "one\ntwo", 300.0, &Style { breaks, ..style() }, &mut |_| None).lines();
        assert_eq!(lines(&mut c, false), ["one two"]);
        assert_eq!(lines(&mut c, true), ["one", "two"]);
    }

    #[test]
    fn readme_html_wrapping_and_hostile_input() {
        let src = "<p align=\"center\">\n  <img src=\"pic.png\" width=\"20\" alt=\"logo\">\n</p>\n<h1 align=\"center\">Project</h1>\n<!-- hidden -->\n<details><summary>More</summary>inside &amp; out</details>\n";
        let d = doc(src, 300.0);
        let lines = d.lines().join("\n");
        assert!(lines.contains("Project") && lines.contains("inside & out") && !lines.contains('<') && !lines.contains("hidden"), "{lines}");
        assert_eq!(d.images(), 1);
        // narrow columns wrap, including words longer than the column
        let long = doc(&format!("word {}", "a".repeat(400)), 120.0);
        assert!(long.lines().len() > 3);
        // nothing crashes on broken input
        for s in ["<", "<<<>>>", "{", "{/}", "<a href=>x</a>", "|a|\n|-|", "- [", "![](", "<span style=\"color:\">x", "```", "\u{0}\u{1}"] {
            doc(s, 10.0);
        }
        assert_eq!(anchor("Hello, World! 2"), "hello-world-2");
    }
}
