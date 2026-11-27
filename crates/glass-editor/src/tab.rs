//! One open file: its text, how it is laid out in rows, and its colouring.
use crate::files::{self, Stamp};
use crate::syntax::{Kind, Language, State};
use glass_ui::edit::{Editor, Key, Mods, Sel};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Colouring is off for files larger than this.
const MAX_COLOURED: usize = 3 << 20;

/// Characters that take two columns (East Asian wide forms and emoji).
fn wide(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF | 0x20000..=0x3FFFD)
}
/// The column after drawing `c` at column `at`.
pub fn advance(at: usize, c: char, tab: usize) -> usize {
    match c {
        '\t' => (at / tab + 1) * tab,
        '\u{300}'..='\u{36f}' | '\u{200b}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}' => at,
        c if wide(c) => at + 2,
        _ => at + 1,
    }
}

/// A row on screen: part of a line, as offsets into the text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

pub struct Tab {
    pub id: u64,
    pub path: Option<PathBuf>,
    /// Name of a file not yet saved.
    pub untitled: String,
    pub ed: Editor,
    pub lang: &'static Language,
    /// The file on disk as last read or written.
    pub disk: Stamp,
    /// It changed on disk while there were unsaved edits here.
    pub conflict: bool,
    pub read_only: Option<&'static str>,
    /// Scroll position in pixels.
    pub scroll: (f32, f32),
    /// Keep the caret in sight at the next draw.
    pub follow: bool,
    /// Rows when wrapping, for (revision, columns).
    rows: Vec<Row>,
    wrapped: Option<(u64, usize)>,
    /// Columns per row when wrapping (0: no wrapping).
    pub wrap: usize,
    /// Colouring state entering each line, as far as it has been needed.
    states: Vec<State>,
    /// The column up and down try to keep, when wrapping.
    goal: Option<usize>,
    /// The revision last written to the backup folder.
    pub backed_up: Option<u64>,
    /// Longest line in columns, for the revision it was measured at.
    widest: (u64, usize),
}

impl Tab {
    pub fn new(id: u64, path: Option<PathBuf>, text: &str) -> Tab {
        let ed = Editor::new(text);
        let lang = path.as_deref().map_or(Language::plain(), |p| Language::of(p, ed.line(0)));
        let mut t = Tab { id, path, untitled: String::new(), ed, lang, disk: None, conflict: false, read_only: None, scroll: (0.0, 0.0), follow: true, rows: vec![], wrapped: None, wrap: 0, states: vec![State::Normal], goal: None, backed_up: None, widest: (u64::MAX, 0) };
        t.set_language(lang);
        t
    }
    pub fn open(id: u64, path: &Path) -> Result<Tab, String> {
        let loaded = files::load(path)?;
        let mut t = Tab::new(id, Some(path.to_path_buf()), &loaded.text);
        t.disk = loaded.stamp;
        t.read_only = loaded.read_only;
        Ok(t)
    }
    pub fn set_language(&mut self, lang: &'static Language) {
        self.lang = lang;
        self.ed.comment = lang.comment();
        self.ed.markdown = lang.is_markdown();
        self.ed.auto_pairs = !matches!(lang.name, "Plain Text" | "Markdown");
        self.ed.colon_indent = matches!(lang.name, "Python" | "YAML");
        self.states = vec![State::Normal];
    }
    pub fn name(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name()).map_or_else(|| self.untitled.clone(), |n| n.to_string_lossy().into_owned())
    }
    pub fn is_dirty(&self) -> bool {
        self.ed.is_dirty()
    }

    // ---- rows ----
    /// Bring the layout up to date with the text.
    pub fn layout(&mut self) {
        if let Some(from) = self.ed.take_changed_from() {
            // colouring before the first changed line stands
            let line = self.ed.line_of(from.min(self.ed.text().len()));
            self.states.truncate(line + 1);
        }
        if self.wrap == 0 {
            self.wrapped = None;
            self.rows = vec![];
            return;
        }
        let key = (self.ed.revision, self.wrap);
        if self.wrapped == Some(key) {
            return;
        }
        self.wrapped = Some(key);
        let mut rows = vec![];
        let tab = self.ed.tab_width;
        for line in 0..self.ed.line_count() {
            let base = self.ed.line_start(line);
            let s = self.ed.line(line);
            let (mut start, mut col, mut space) = (0, 0, None::<usize>);
            for (i, c) in s.char_indices() {
                let next = advance(col, c, tab);
                if next > self.wrap && i > start && c != ' ' {
                    let cut = space.filter(|&p| p > start).unwrap_or(i);
                    rows.push(Row { line, start: base + start, end: base + cut });
                    start = cut;
                    col = s[start..i].chars().fold(0, |a, c| advance(a, c, tab));
                    space = None;
                }
                col = advance(col, c, tab);
                if c == ' ' || c == '\t' {
                    space = Some(i + c.len_utf8());
                }
            }
            rows.push(Row { line, start: base + start, end: base + s.len() });
        }
        self.rows = rows;
    }
    /// The wrapped rows describe the text as it is now. Between an edit and the next `layout` lines stand in for them.
    fn laid_out(&self) -> bool {
        self.wrapped.is_some_and(|w| w.0 == self.ed.revision)
    }
    pub fn row_count(&self) -> usize {
        if self.laid_out() { self.rows.len() } else { self.ed.line_count() }
    }
    pub fn row(&self, i: usize) -> Row {
        if self.laid_out() {
            self.rows[i.min(self.rows.len() - 1)]
        } else {
            let line = i.min(self.ed.line_count() - 1);
            Row { line, start: self.ed.line_start(line), end: self.ed.line_end(line) }
        }
    }
    pub fn row_of(&self, at: usize) -> usize {
        if self.laid_out() {
            self.rows.partition_point(|r| r.start <= at).saturating_sub(1)
        } else {
            self.ed.line_of(at)
        }
    }
    /// The screen column of an offset within its row.
    pub fn column(&self, row: Row, at: usize) -> usize {
        let at = at.clamp(row.start, row.end);
        self.ed.text()[row.start..at].chars().fold(0, |a, c| advance(a, c, self.ed.tab_width))
    }
    /// The offset nearest a column (fractional: the pointer) on a row.
    pub fn offset_at(&self, row: usize, column: f32) -> usize {
        let r = self.row(row);
        let mut col = 0;
        for (i, c) in self.ed.text()[r.start..r.end].char_indices() {
            let next = advance(col, c, self.ed.tab_width);
            if column < (col + next) as f32 / 2.0 {
                return r.start + i;
            }
            col = next;
        }
        // the end of a wrapped row is the start of the next: stay on this one
        let continues = row + 1 < self.row_count() && self.row(row + 1).start == r.end;
        if continues && r.end > r.start { r.end - self.ed.text()[r.start..r.end].chars().next_back().map_or(0, char::len_utf8) } else { r.end }
    }
    /// The widest line in columns (for horizontal scrolling).
    pub fn widest(&mut self) -> usize {
        if self.widest.0 != self.ed.revision {
            let tab = self.ed.tab_width;
            let w = (0..self.ed.line_count()).map(|l| {
                let s = self.ed.line(l);
                if s.len() * tab.max(2) < 80 { 0 } else { s.chars().fold(0, |a, c| advance(a, c, tab)) }
            });
            self.widest = (self.ed.revision, w.max().unwrap_or(0).max(80));
        }
        self.widest.1
    }
    /// While wrapping, Up, Down, Home and End follow the rows on screen. Returns whether the key was used.
    pub fn visual_key(&mut self, key: Key, m: Mods, page: usize) -> bool {
        let vertical = matches!(key, Key::Up | Key::Down | Key::PageUp | Key::PageDown);
        if !vertical {
            self.goal = None;
        }
        if self.wrap == 0 || m.ctrl || m.alt || !(vertical || matches!(key, Key::Home | Key::End)) {
            return false;
        }
        self.layout();
        let first = self.ed.primary();
        let goal = self.goal.unwrap_or_else(|| self.column(self.row(self.row_of(first.head)), first.head));
        let many = self.ed.selections().len() > 1;
        let step = if matches!(key, Key::PageUp | Key::PageDown) { page.max(2) - 1 } else { 1 };
        let sels: Vec<Sel> = self
            .ed
            .selections()
            .iter()
            .map(|s| {
                let i = self.row_of(s.head);
                let r = self.row(i);
                let column = if many { self.column(r, s.head) } else { goal };
                let to = match key {
                    Key::Home => {
                        let indented = r.start + self.ed.text()[r.start..r.end].len() - self.ed.text()[r.start..r.end].trim_start().len();
                        if s.head == indented { r.start } else { indented }
                    }
                    Key::End => self.offset_at(i, f32::MAX),
                    Key::Up | Key::PageUp if i == 0 => 0,
                    Key::Down | Key::PageDown if i + 1 >= self.row_count() => self.ed.text().len(),
                    Key::Up | Key::PageUp => self.offset_at(i.saturating_sub(step), column as f32),
                    _ => self.offset_at((i + step).min(self.row_count() - 1), column as f32),
                };
                Sel::new(if m.shift { s.anchor } else { to }, to)
            })
            .collect();
        self.ed.set_selections(sels, 0);
        self.goal = vertical.then_some(goal);
        true
    }

    // ---- colouring ----
    /// The coloured spans of a line (offsets within the line).
    pub fn colours(&mut self, line: usize) -> Vec<(Range<usize>, Kind)> {
        if self.ed.text().len() > MAX_COLOURED {
            return vec![(0..self.ed.line(line).len(), Kind::Text)];
        }
        while self.states.len() <= line {
            let l = self.states.len() - 1;
            let next = self.lang.highlight(self.ed.line(l), self.states[l]).1;
            self.states.push(next);
        }
        self.lang.highlight(self.ed.line(line), self.states[line]).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_rows_and_wrapped_movement() {
        let mut t = Tab::new(1, None, "\tab\n漢字x\none two three four\n");
        t.layout();
        assert_eq!(t.row_count(), 4);
        let r = t.row(0);
        assert_eq!((t.column(r, r.start + 1), t.column(r, r.end)), (4, 6));
        let r = t.row(1);
        assert_eq!(t.column(r, r.end), 5, "wide characters take two columns");
        assert_eq!(t.offset_at(1, 2.2), r.start + 3);
        t.wrap = 8;
        t.layout();
        let rows: Vec<&str> = (0..t.row_count()).map(|i| &t.ed.text()[t.row(i).start..t.row(i).end]).collect();
        assert_eq!(rows, ["\tab", "漢字x", "one two ", "three ", "four", ""]);
        let at = t.row(2).start + 5;
        t.ed.select(at, at);
        assert!(t.visual_key(Key::Down, Mods::default(), 10));
        assert_eq!(t.ed.head(), t.row(3).start + 5);
        t.visual_key(Key::Down, Mods::default(), 10);
        assert_eq!(t.ed.head(), t.row(4).end);
        t.visual_key(Key::Up, Mods::default(), 10);
        assert_eq!(t.ed.head(), t.row(3).start + 5, "the column comes back");
        t.visual_key(Key::Home, Mods::default(), 10);
        assert_eq!(t.ed.head(), t.row(3).start);
        t.visual_key(Key::End, Mods::default(), 10);
        assert_eq!(t.row_of(t.ed.head()), 3, "End stays on the wrapped row");
    }

    #[test]
    fn rows_are_safe_to_ask_for_after_an_edit() {
        let mut t = Tab::new(1, None, "a long line that wraps several times over\nshort\n");
        t.wrap = 8;
        t.layout();
        t.ed.select_all();
        t.ed.insert("x");
        for i in 0..20 {
            let r = t.row(i);
            assert!(r.end <= t.ed.text().len());
            t.column(r, t.offset_at(i.min(t.row_count() - 1), 3.0));
        }
    }

    #[test]
    fn colouring_follows_edits() {
        let mut t = Tab::new(1, Some("a.rs".into()), "let a;\nlet b;\nlet c;\n");
        t.layout();
        assert_eq!(t.colours(2)[0].1, Kind::Keyword);
        // opening a comment on the first line recolours what follows
        t.ed.select(0, 0);
        t.ed.insert("/*");
        t.layout();
        assert_eq!(t.colours(2), vec![(0..6, Kind::Comment)]);
        t.ed.undo();
        t.layout();
        assert_eq!(t.colours(2)[0].1, Kind::Keyword);
    }
}
