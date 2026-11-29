//! The cursor of a one-line text box whose words its owner keeps as a plain `String`. Clicking puts the cursor
//! between the letters clicked, dragging and Shift select, a double click takes a word. Nothing of the words is kept
//! here (passwords go through it), only where the cursor is and where the letters were last drawn.
use crate::edit::{Key, Mods, Outcome};
use crate::{Canvas, Rect};
use std::ops::Range;
use std::time::{Duration, Instant};

const DOT: char = '•';
const TWICE: Duration = Duration::from_millis(450);

/// Where the boundaries between the letters of one line were last drawn.
#[derive(Clone, Debug, Default)]
pub struct Stops(Vec<(usize, f32)>);
impl Stops {
    /// Measure `text` starting at `x`. With `secret` every letter is drawn as a dot.
    pub fn measure(c: &mut Canvas, text: &str, size: f32, medium: bool, x: f32, secret: bool) -> Stops {
        let mut stops = Vec::with_capacity(text.len() + 1);
        stops.push((0, x));
        // joined and right-to-left scripts are only as wide as the whole run before them
        let whole = !secret && !text.is_ascii() && text.len() <= 512;
        let dot = if secret { c.text_width(DOT.encode_utf8(&mut [0; 4]), size, medium) } else { 0.0 };
        let mut at = x;
        for (i, ch) in text.char_indices() {
            let end = i + ch.len_utf8();
            at = if whole {
                x + c.text_width(&text[..end], size, medium)
            } else if secret {
                at + dot
            } else {
                at + c.text_width(ch.encode_utf8(&mut [0; 4]), size, medium)
            };
            stops.push((end, at));
        }
        Stops(stops)
    }
    /// Where the cursor before byte `i` is.
    pub fn x_of(&self, i: usize) -> f32 {
        self.0.iter().rev().find(|s| s.0 <= i).or(self.0.first()).map_or(0.0, |s| s.1)
    }
    /// The boundary nearest to `x`.
    pub fn at(&self, x: f32) -> usize {
        self.0.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(0, |s| s.0)
    }
    pub fn width(&self) -> f32 {
        self.0.last().map_or(0.0, |l| l.1 - self.0[0].1)
    }
}

/// One line as it is drawn: scrolled just enough to keep the cursor in sight, remembering where the letters are.
#[derive(Clone, Debug, Default)]
pub struct Line {
    stops: Stops,
    scroll: f32,
}
impl Line {
    /// Place `text` in a space `w` wide starting at `left`, the cursor before byte `head`. Returns where to start
    /// drawing the words.
    #[allow(clippy::too_many_arguments)]
    pub fn place(&mut self, c: &mut Canvas, text: &str, size: f32, left: f32, w: f32, head: usize, focused: bool, secret: bool) -> f32 {
        let stops = Stops::measure(c, text, size, false, 0.0, secret);
        let hx = stops.x_of(head);
        let most = (stops.width() + 2.0 - w).max(0.0);
        // (a space narrower than the cursor itself must not upset the sums)
        self.scroll = if focused { self.scroll.min(hx.max(0.0)).max((hx + 2.0 - w).max(0.0)).min(most) } else { 0.0 };
        let x = left - self.scroll;
        self.stops = Stops(stops.0.iter().map(|s| (s.0, s.1 + x)).collect());
        x
    }
    /// Where the cursor before byte `i` is.
    pub fn x_of(&self, i: usize) -> f32 {
        self.stops.x_of(i)
    }
    pub fn width(&self) -> f32 {
        self.stops.width()
    }
    /// The boundary in `text` nearest to `x`; the end if other words were drawn.
    pub fn at(&self, text: &str, x: f32) -> usize {
        if self.stops.0.last().is_some_and(|s| s.0 == text.len()) { floor(text, self.stops.at(x)) } else { text.len() }
    }
}

/// The word (or the run of other marks) around byte `at`.
pub fn word_at(text: &str, at: usize) -> Range<usize> {
    let kind = |c: char| if c.is_alphanumeric() || c == '_' { 0 } else if c.is_whitespace() { 1 } else { 2 };
    let at = floor(text, at);
    let Some(k) = text[at..].chars().next().or_else(|| text[..at].chars().next_back()).map(kind) else { return 0..0 };
    let start = text[..at].char_indices().rev().take_while(|(_, c)| kind(*c) == k).last().map_or(at, |(i, _)| i);
    let end = text[at..].char_indices().find(|(_, c)| kind(*c) != k).map_or(text.len(), |(i, _)| at + i);
    start..end
}
fn floor(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}
fn before(text: &str, at: usize, word: bool) -> usize {
    if !word {
        return text[..at].char_indices().next_back().map_or(0, |(i, _)| i);
    }
    let trimmed = text[..at].trim_end_matches(|c: char| !c.is_alphanumeric());
    trimmed.trim_end_matches(char::is_alphanumeric).len()
}
fn after(text: &str, at: usize, word: bool) -> usize {
    if !word {
        return text[at..].chars().next().map_or(at, |c| at + c.len_utf8());
    }
    let rest = text[at..].trim_start_matches(|c: char| !c.is_alphanumeric());
    text.len() - rest.trim_start_matches(char::is_alphanumeric).len()
}

/// How a box's words are drawn.
#[derive(Clone, Copy, Debug)]
pub struct Style<'a> {
    pub size: f32,
    pub color: [u8; 4],
    pub accent: [u8; 4],
    /// Shown while there are no words.
    pub hint: &'a str,
    pub hint_color: [u8; 4],
    pub secret: bool,
    /// False in the dark half of a blinking cursor.
    pub blink: bool,
}
impl<'a> Style<'a> {
    pub fn new(t: &crate::Tokens, size: f32, hint: &'a str) -> Style<'a> {
        Style { size, color: t.text, accent: t.accent, hint, hint_color: t.text_dim, secret: false, blink: true }
    }
    pub fn secret(mut self, yes: bool) -> Self {
        self.secret = yes;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct Caret {
    /// (anchor, head); `None`: at the end, where a box starts.
    sel: Option<(usize, usize)>,
    /// The length of the words the cursor was placed in: other words put it back at the end.
    len: usize,
    line: Line,
    held: bool,
    pressed: Option<(Instant, usize)>,
}

impl Caret {
    /// Back to the end (the box now holds something else).
    pub fn reset(&mut self) {
        *self = Caret::default();
    }
    fn ends(&self, text: &str) -> (usize, usize) {
        match self.sel {
            Some((a, h)) if self.len == text.len() => (floor(text, a), floor(text, h)),
            _ => (text.len(), text.len()),
        }
    }
    pub fn head(&self, text: &str) -> usize {
        self.ends(text).1
    }
    pub fn selection(&self, text: &str) -> Range<usize> {
        let (a, h) = self.ends(text);
        a.min(h)..a.max(h)
    }
    pub fn select(&mut self, text: &str, anchor: usize, head: usize) {
        (self.sel, self.len) = (Some((floor(text, anchor), floor(text, head))), text.len());
    }
    pub fn select_all(&mut self, text: &str) {
        self.select(text, 0, text.len());
    }

    /// The pointer went down at `x` (`extend`: with Shift).
    pub fn press(&mut self, text: &str, x: f32, extend: bool) {
        let at = self.line.at(text, x);
        let now = Instant::now();
        let twice = !extend && self.pressed.is_some_and(|(t, p)| p == at && now.duration_since(t) < TWICE);
        self.pressed = Some((now, at));
        if twice {
            let w = word_at(text, at);
            self.select(text, w.start, w.end);
            self.held = false;
            return;
        }
        let anchor = if extend { self.ends(text).0 } else { at };
        self.select(text, anchor, at);
        self.held = true;
    }
    /// The pointer moved to `x` while held down: select up to there.
    pub fn drag(&mut self, text: &str, x: f32) -> bool {
        if !self.held {
            return false;
        }
        let at = self.line.at(text, x);
        let (a, h) = self.ends(text);
        if at == h {
            return false;
        }
        self.select(text, a, at);
        true
    }
    pub fn release(&mut self) {
        self.held = false;
    }
    pub fn held(&self) -> bool {
        self.held
    }

    fn splice(&mut self, text: &mut String, r: Range<usize>, with: &str) {
        let at = r.start + with.len();
        text.replace_range(r, with);
        self.select(text, at, at);
        // typing in between: the next press is not the second of two
        self.pressed = None;
    }
    /// Type or paste at the cursor, over the selection. At most `max` letters are kept; line breaks are dropped.
    pub fn insert(&mut self, text: &mut String, typed: &str, max: usize) {
        let r = self.selection(text);
        let kept = text[..r.start].chars().count() + text[r.end..].chars().count();
        let new: String = typed.chars().filter(|c| !c.is_control()).take(max.saturating_sub(kept)).collect();
        if !new.is_empty() {
            self.splice(text, r, &new);
        }
    }
    pub fn backspace(&mut self, text: &mut String, word: bool) {
        let mut r = self.selection(text);
        if r.is_empty() {
            r.start = before(text, r.start, word);
        }
        self.splice(text, r, "");
    }
    pub fn delete(&mut self, text: &mut String, word: bool) {
        let mut r = self.selection(text);
        if r.is_empty() {
            r.end = after(text, r.end, word);
        }
        self.splice(text, r, "");
    }
    fn go(&mut self, text: &str, to: usize, extend: bool) {
        let anchor = if extend { self.ends(text).0 } else { to };
        self.select(text, anchor, to);
    }
    /// A key for the box. Enter, Tab, Escape, Up and Down are the caller's. `secret` keeps the words off the
    /// clipboard.
    pub fn key(&mut self, text: &mut String, key: Key, m: Mods, max: usize, secret: bool) -> Outcome {
        let r = self.selection(text);
        let head = self.head(text);
        self.pressed = None;
        match key {
            Key::Left if !m.alt => {
                let to = if !m.shift && !r.is_empty() { r.start } else { before(text, head, m.ctrl) };
                self.go(text, to, m.shift);
            }
            Key::Right if !m.alt => {
                let to = if !m.shift && !r.is_empty() { r.end } else { after(text, head, m.ctrl) };
                self.go(text, to, m.shift);
            }
            Key::Home => self.go(text, 0, m.shift),
            Key::End => self.go(text, text.len(), m.shift),
            Key::Backspace => self.backspace(text, m.ctrl),
            Key::Delete if m.shift => {
                if secret || r.is_empty() {
                    return Outcome::Handled;
                }
                let cut = text[r.clone()].to_string();
                self.splice(text, r, "");
                return Outcome::Copy(cut, false);
            }
            Key::Delete => self.delete(text, m.ctrl),
            Key::Insert if m.shift => return Outcome::Paste,
            Key::Char(c) if m.ctrl && !m.alt => match c.to_ascii_lowercase() {
                'a' => self.select_all(text),
                'c' | 'x' => {
                    if secret || r.is_empty() {
                        return Outcome::Handled;
                    }
                    let taken = text[r.clone()].to_string();
                    if c.eq_ignore_ascii_case(&'x') {
                        self.splice(text, r, "");
                    }
                    return Outcome::Copy(taken, false);
                }
                'v' => return Outcome::Paste,
                _ => return Outcome::Ignored,
            },
            // AltGr arrives as Ctrl+Alt on some layouts and types a character
            Key::Char(c) if m.ctrl == m.alt && !c.is_control() => self.insert(text, c.encode_utf8(&mut [0; 4]), max),
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    /// Draw the words inside `area` (the box less its padding), the selection and the cursor.
    pub fn draw(&mut self, c: &mut Canvas, area: Rect, text: &str, style: &Style, focused: bool) {
        let size = style.size;
        let base = area.y + area.h / 2.0 + size * 0.36;
        let head = self.head(text);
        let x = self.line.place(c, text, size, area.x, area.w, head, focused, style.secret);
        c.push_clip(Rect::new(area.x - 1.0, area.y - 2.0, area.w + 3.0, area.h + 4.0));
        let r = self.selection(text);
        if focused && !r.is_empty() {
            let (a, b) = (self.line.x_of(r.start), self.line.x_of(r.end));
            c.fill_rrect(Rect::new(a, base - size, (b - a).max(2.0), size * 1.35), 3.0, [style.accent[0], style.accent[1], style.accent[2], 110]);
        }
        if text.is_empty() {
            if !style.hint.is_empty() {
                let hint = c.ellipsize(style.hint, size - 0.5, false, area.w - 4.0);
                c.text(area.x + if focused { 3.0 } else { 0.0 }, base, &hint, size - 0.5, false, style.hint_color);
            }
        } else {
            let shown = if style.secret { DOT.to_string().repeat(text.chars().count()) } else { text.to_string() };
            if !focused && self.line.width() > area.w {
                let cut = c.ellipsize(&shown, size, false, area.w);
                c.text(x, base, &cut, size, false, style.color);
            } else {
                c.text(x, base, &shown, size, false, style.color);
            }
        }
        if focused && style.blink {
            c.fill_rrect(Rect::new(self.line.x_of(head) - 0.3, base - size, 1.6, size * 1.35), 0.8, style.color);
        }
        c.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn drawn(text: &str, secret: bool) -> (Canvas, Caret, crate::Tokens) {
        let mut c = Canvas::new(400, 60);
        let t = crate::Tokens::from_settings(&crate::Settings::default());
        let mut k = Caret::default();
        k.draw(&mut c, Rect::new(10.0, 10.0, 360.0, 30.0), text, &Style::new(&t, 14.0, "").secret(secret), true);
        (c, k, t)
    }
    #[test]
    fn a_click_puts_the_cursor_between_the_letters_clicked() {
        let mut s = String::from("/home/ada/notes.txt");
        let (mut c, mut k, _) = drawn(&s, false);
        assert_eq!(k.head(&s), s.len(), "a box starts with the cursor at the end");
        let x = 10.0 + c.text_width("/home/", 14.0, false);
        k.press(&s, x + 1.0, false);
        k.release();
        assert_eq!(k.head(&s), 6);
        k.insert(&mut s, "x", 100);
        assert_eq!(s, "/home/xada/notes.txt");
        k.backspace(&mut s, false);
        k.key(&mut s, Key::Delete, Mods::default(), 100, false);
        assert_eq!(s, "/home/da/notes.txt");
        // far left and far right
        k.draw(&mut c, Rect::new(10.0, 10.0, 360.0, 30.0), &s, &Style::new(&crate::Tokens::from_settings(&crate::Settings::default()), 14.0, ""), true);
        k.press(&s, -100.0, false);
        assert_eq!(k.head(&s), 0);
        k.press(&s, 900.0, false);
        assert_eq!(k.head(&s), s.len());
    }
    #[test]
    fn dragging_shift_and_double_click_select() {
        let mut s = String::from("one two three");
        let (mut c, mut k, _) = drawn(&s, false);
        let at = |c: &mut Canvas, n: usize| 10.0 + c.text_width(&"one two three"[..n], 14.0, false);
        let (a, b) = (at(&mut c, 4), at(&mut c, 7));
        k.press(&s, a, false);
        assert!(k.drag(&s, b));
        k.release();
        assert!(!k.drag(&s, 0.0), "nothing is selected once let go");
        assert_eq!(k.selection(&s), 4..7);
        assert_eq!(k.key(&mut s, Key::Char('c'), Mods { ctrl: true, ..Default::default() }, 100, false), Outcome::Copy("two".into(), false));
        k.insert(&mut s, "2", 100);
        assert_eq!(s, "one 2 three");
        // a word at a time
        k.key(&mut s, Key::Right, Mods { ctrl: true, shift: true, ..Default::default() }, 100, false);
        assert_eq!(&s[k.selection(&s)], " three");
        let (_, mut k, _) = drawn(&s, false);
        let x = at(&mut c, 1);
        k.press(&s, x, false);
        k.press(&s, x, false);
        assert_eq!(&s[k.selection(&s)], "one");
    }
    #[test]
    fn secrets_other_words_and_limits() {
        let mut s = String::from("pässword");
        let (mut c, mut k, _) = drawn(&s, true);
        let dot = c.text_width("•", 14.0, false);
        k.press(&s, 10.0 + dot * 2.0 + 1.0, false);
        assert_eq!(k.head(&s), "pä".len(), "a letter each dot, however many bytes");
        k.select_all(&s);
        assert_eq!(k.key(&mut s, Key::Char('c'), Mods { ctrl: true, ..Default::default() }, 100, true), Outcome::Handled);
        assert_eq!(k.key(&mut s, Key::Delete, Mods { shift: true, ..Default::default() }, 100, true), Outcome::Handled);
        assert_eq!(s, "pässword", "a password never reaches the clipboard");
        // words replaced from outside: the cursor is at their end again
        k.select(&s, 1, 1);
        s = "another".into();
        assert_eq!(k.head(&s), s.len() - if s.len() == 9 { 8 } else { 0 });
        k.insert(&mut s, "\nabc\u{7}def", 10);
        assert_eq!(s, "anotherabc", "line breaks dropped, no longer than allowed");
        assert_eq!(k.key(&mut s, Key::Enter, Mods::default(), 100, false), Outcome::Ignored);
    }
}
