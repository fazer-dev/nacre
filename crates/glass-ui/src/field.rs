//! A text field for applications and the desktop: one line or wrapped lines, with the editor's keys, selection by
//! mouse, and a caret kept in sight.
use crate::edit::{self, Editor, Key, Mods, Outcome, Sel};
use crate::{Canvas, Face, Rect, Tokens};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const SIZE: f32 = 14.0;
const ROW: f32 = 21.0;
const PAD: f32 = 10.0;

pub struct Field {
    pub ed: Editor,
    pub multiline: bool,
    /// A password: dots are drawn, and the words never reach the clipboard.
    pub secret: bool,
    scroll: (f32, f32),
    /// Rows on screen as byte ranges (as last drawn).
    rows: Vec<(usize, usize)>,
    widths: HashMap<char, f32>,
    area: Rect,
    follow: bool,
    pressed: Option<(Instant, usize)>,
}

/// Break text into rows no wider than `width`, at spaces where possible. Every character is on exactly one row.
pub fn wrap(text: &str, width: f32, mut advance: impl FnMut(char) -> f32) -> Vec<(usize, usize)> {
    let mut rows = vec![];
    let mut line_start = 0;
    for line in text.split('\n') {
        let (mut start, mut w, mut space) = (0, 0.0, None::<(usize, f32)>);
        for (i, c) in line.char_indices() {
            let a = advance(c);
            if w + a > width && i > start && c != ' ' {
                let (cut, before) = space.filter(|s| s.0 > start).unwrap_or((i, w));
                rows.push((line_start + start, line_start + cut));
                start = cut;
                w -= before;
                space = None;
            }
            w += a;
            if c == ' ' {
                space = Some((i + 1, w));
            }
        }
        rows.push((line_start + start, line_start + line.len()));
        line_start += line.len() + 1;
    }
    rows
}

impl Field {
    pub fn new(text: &str, multiline: bool) -> Field {
        let mut ed = Editor::new(text);
        ed.auto_pairs = false;
        let end = ed.text().len();
        ed.select(end, end);
        Field { ed, multiline, secret: false, scroll: (0.0, 0.0), rows: vec![], widths: HashMap::new(), area: Rect::new(0.0, 0.0, 0.0, 0.0), follow: true, pressed: None }
    }
    pub fn text(&self) -> &str {
        self.ed.text()
    }
    pub fn set(&mut self, text: &str) {
        *self = Field { area: self.area, secret: self.secret, widths: std::mem::take(&mut self.widths), ..Field::new(text, self.multiline) };
    }
    /// A key for the field. The caller deals with `Outcome::Copy` / `Paste`, and with keys it keeps for itself (Enter
    /// in a one-line field, Tab, Escape).
    pub fn key(&mut self, key: Key, m: Mods) -> Outcome {
        if !self.multiline && matches!(key, Key::Enter | Key::Up | Key::Down | Key::Tab | Key::PageUp | Key::PageDown | Key::Escape) {
            return Outcome::Ignored;
        }
        if matches!(key, Key::Tab | Key::Escape) {
            return Outcome::Ignored;
        }
        let copies = m.ctrl && matches!(key, Key::Char('c' | 'C' | 'x' | 'X') | Key::Insert) || m.shift && key == Key::Delete;
        if self.secret && copies {
            return Outcome::Handled;
        }
        (self.follow, self.pressed) = (true, None);
        // up and down follow the rows on screen
        if self.multiline && !m.ctrl && !m.alt && matches!(key, Key::Up | Key::Down) && !self.rows.is_empty() {
            let head = self.ed.head();
            let row = self.row_of(head);
            let x = self.x_of(row, head);
            let to = match key {
                Key::Up if row == 0 => 0,
                Key::Down if row + 1 >= self.rows.len() => self.ed.text().len(),
                Key::Up => self.at_x(row - 1, x),
                _ => self.at_x(row + 1, x),
            };
            let anchor = if m.shift { self.ed.primary().anchor } else { to };
            self.ed.set_selections(vec![Sel::new(anchor, to)], 0);
            return Outcome::Handled;
        }
        edit::apply_key(&mut self.ed, key, m, 8)
    }
    pub fn paste(&mut self, text: &str) {
        let text = if self.multiline { text.to_string() } else { text.lines().next().unwrap_or("").to_string() };
        self.ed.paste(&text, false);
        (self.follow, self.pressed) = (true, None);
    }
    fn advance(&self, c: char) -> f32 {
        self.widths.get(&c).copied().unwrap_or(SIZE * 0.55)
    }
    fn row_of(&self, at: usize) -> usize {
        self.rows.iter().rposition(|r| r.0 <= at).unwrap_or(0)
    }
    fn x_of(&self, row: usize, at: usize) -> f32 {
        let r = self.rows.get(row).copied().unwrap_or((0, 0));
        self.ed.text().get(r.0..at.clamp(r.0, r.1)).map_or(0.0, |s| s.chars().map(|c| self.advance(c)).sum())
    }
    fn at_x(&self, row: usize, x: f32) -> usize {
        let r = self.rows[row.min(self.rows.len() - 1)];
        let mut w = 0.0;
        for (i, c) in self.ed.text()[r.0..r.1].char_indices() {
            let a = self.advance(c);
            if w + a / 2.0 > x {
                return r.0 + i;
            }
            w += a;
        }
        r.1
    }
    /// A press (`extend`: with Shift) or a drag at (x, y).
    pub fn point(&mut self, x: f32, y: f32, extend: bool) {
        if self.rows.is_empty() || self.rows.iter().any(|r| r.1 > self.ed.text().len()) {
            return;
        }
        let row = if self.multiline { ((y - self.area.y + self.scroll.1) / ROW).floor().max(0.0) as usize } else { 0 };
        let at = self.at_x(row.min(self.rows.len() - 1), x - self.area.x + self.scroll.0);
        self.follow = true;
        if !extend {
            // pressed twice in one place: the word there
            let now = Instant::now();
            let twice = self.pressed.is_some_and(|(t, p)| p == at && now.duration_since(t) < Duration::from_millis(450));
            self.pressed = Some((now, at));
            if twice {
                let w = crate::caret::word_at(self.ed.text(), at);
                // the words of a password are not to be seen: all of it
                let w = if self.secret { 0..self.ed.text().len() } else { w };
                return self.ed.select(w.start, w.end);
            }
        }
        let anchor = if extend { self.ed.primary().anchor } else { at };
        self.ed.select(anchor, at);
    }
    pub fn scroll_by(&mut self, lines: f32) {
        self.scroll.1 = (self.scroll.1 + lines * ROW).max(0.0);
    }
    pub fn draw(&mut self, c: &mut Canvas, t: &Tokens, r: Rect, placeholder: &str, focused: bool) {
        c.cursor_area(r, "text");
        c.fill_rrect(r, 9.0, t.wash(if focused { 22 } else { 14 }));
        c.stroke_rrect(r.inset(0.5), 9.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else { t.wash(46) });
        let area = Rect::new(r.x + PAD, r.y + if self.multiline { 7.0 } else { (r.h - ROW) / 2.0 }, (r.w - 2.0 * PAD).max(1.0), if self.multiline { (r.h - 14.0).max(ROW) } else { ROW });
        self.area = area;
        let dot = self.secret.then(|| c.text_width_face("•", SIZE, Face::Regular));
        for ch in self.ed.text().chars() {
            if let Some(w) = dot {
                self.widths.insert(ch, w);
            } else if !self.widths.contains_key(&ch) && ch != '\n' {
                let w = if ch == '\t' { c.text_width_face("    ", SIZE, Face::Regular) } else { c.text_width_face(ch.encode_utf8(&mut [0; 4]), SIZE, Face::Regular) };
                self.widths.insert(ch, w);
            }
        }
        self.rows = wrap(self.ed.text(), if self.multiline { area.w - 3.0 } else { f32::MAX }, |ch| self.widths.get(&ch).copied().unwrap_or(SIZE * 0.55));
        let head_row = self.row_of(self.ed.head());
        let head_x = self.x_of(head_row, self.ed.head());
        if std::mem::take(&mut self.follow) {
            let y = head_row as f32 * ROW;
            self.scroll.1 = self.scroll.1.clamp((y + ROW - area.h).max(0.0), y);
            // never scrolled further than the words reach (a long path replaced by a short one)
            let most = (self.rows.first().map_or(0.0, |r| self.x_of(0, r.1)) + 3.0 - area.w).max(0.0);
            self.scroll.0 = if self.multiline { 0.0 } else { self.scroll.0.clamp((head_x + 3.0 - area.w).max(0.0), head_x).min(most) };
        }
        self.scroll.1 = self.scroll.1.min((self.rows.len() as f32 * ROW - area.h).max(0.0));
        c.push_clip(Rect::new(area.x - 2.0, area.y, area.w + 4.0, area.h));
        if self.ed.text().is_empty() {
            let s = c.ellipsize(placeholder, SIZE, false, area.w);
            c.text(area.x + 2.0, area.y + 15.0, &s, SIZE, false, t.text_dim);
        }
        let sel = self.ed.primary();
        let first = (self.scroll.1 / ROW) as usize;
        let last = (((self.scroll.1 + area.h) / ROW) as usize + 1).min(self.rows.len());
        for k in first..last {
            let row = self.rows[k];
            let (x, y) = (area.x - self.scroll.0, area.y + k as f32 * ROW - self.scroll.1);
            if focused && !sel.is_empty() && sel.start() <= row.1 && sel.end() > row.0 {
                let (a, b) = (self.x_of(k, sel.start()), self.x_of(k, sel.end()) + if sel.end() > row.1 { 5.0 } else { 0.0 });
                c.fill_rrect(Rect::new(x + a, y + 1.0, (b - a).max(2.0), ROW - 2.0), 3.0, [t.accent[0], t.accent[1], t.accent[2], 110]);
            }
            let words = &self.ed.text()[row.0..row.1];
            let line = if self.secret { "•".repeat(words.chars().count()) } else { words.replace('\t', "    ") };
            c.text_face(x, y + 15.0, &line, SIZE, Face::Regular, t.text);
        }
        if focused {
            c.fill_rrect(Rect::new(area.x + head_x - self.scroll.0 - 0.5, area.y + head_row as f32 * ROW - self.scroll.1 + 2.0, 1.8, ROW - 4.0), 0.9, t.text);
        }
        c.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typing_moving_and_pointing() {
        let mut f = Field::new("", true);
        for ch in "one two".chars() {
            f.key(Key::Char(ch), Mods::default());
        }
        f.key(Key::Enter, Mods::default());
        f.paste("three\nfour");
        assert_eq!(f.text(), "one two\nthree\nfour");
        let mut c = Canvas::new(300, 120);
        let t = Tokens::from_settings(&crate::Settings::default());
        f.draw(&mut c, &t, Rect::new(0.0, 0.0, 300.0, 120.0), "", true);
        f.key(Key::Up, Mods::default());
        f.key(Key::Home, Mods::default());
        f.key(Key::Char('>'), Mods::default());
        assert_eq!(f.text(), "one two\n>three\nfour");
        f.point(11.0, 10.0, false);
        f.key(Key::Char('<'), Mods::default());
        assert!(f.text().starts_with("<one"), "{}", f.text());
        let mut one = Field::new("abc", false);
        assert_eq!(one.key(Key::Enter, Mods::default()), Outcome::Ignored);
        one.paste("d\ne");
        assert_eq!(one.text(), "abcd");
    }
}
