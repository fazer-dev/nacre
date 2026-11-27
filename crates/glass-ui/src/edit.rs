//! The text-editing core shared by sticky notes and the text editor: multiple selections, the editing commands of
//! VS Code, undo and redo, and find and replace. It knows nothing about drawing, so every command is testable.
//! Positions are byte offsets into the text and always lie on character boundaries; line ends are `\n` (a file's
//! `\r\n` ends are remembered and written back).
use std::ops::Range;

/// A selection; `head` is where the caret is, `anchor` the other end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sel {
    pub anchor: usize,
    pub head: usize,
    /// The column the caret tries to return to while moving up and down.
    goal: Option<usize>,
}
impl Sel {
    pub fn caret(at: usize) -> Sel {
        Sel { anchor: at, head: at, goal: None }
    }
    pub fn new(anchor: usize, head: usize) -> Sel {
        Sel { anchor, head, goal: None }
    }
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    /// Up or down a number of lines.
    Up(usize),
    Down(usize),
    /// First press: the first character after the indent; again: the very start.
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
}

/// A key press, independent of the windowing system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Backspace,
    Delete,
    Insert,
    Escape,
    Tab,
    F(u8),
    /// A character key: what it types, or with Ctrl the key's own character.
    Char(char),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// What became of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Not an editing key.
    Ignored,
    Handled,
    /// Put this on the clipboard (the flag goes back into `paste`).
    Copy(String, bool),
    /// Get the clipboard and call `paste`.
    Paste,
}

/// The editing keys of VS Code. `page` is how many lines the view shows. Commands that belong to an application
/// (save, find, open) are not here: handle those first.
pub fn apply_key(e: &mut Editor, key: Key, m: Mods, page: usize) -> Outcome {
    use Key::*;
    let Mods { ctrl, shift, alt } = m;
    match key {
        Up | Down => {
            let down = key == Down;
            if ctrl && alt {
                e.add_cursor_vertical(down);
            } else if alt && shift {
                e.duplicate_lines(down);
            } else if alt {
                e.move_lines(down);
            } else if ctrl {
                return Outcome::Ignored; // scrolling is the view's
            } else {
                e.move_by(if down { Motion::Down(1) } else { Motion::Up(1) }, shift);
            }
        }
        Left | Right => {
            if alt {
                return Outcome::Ignored;
            }
            let right = key == Right;
            e.move_by(
                match (ctrl, right) {
                    (true, true) => Motion::WordRight,
                    (true, false) => Motion::WordLeft,
                    (false, true) => Motion::Right,
                    (false, false) => Motion::Left,
                },
                shift,
            );
        }
        Home => e.move_by(if ctrl { Motion::DocStart } else { Motion::LineStart }, shift),
        End => e.move_by(if ctrl { Motion::DocEnd } else { Motion::LineEnd }, shift),
        PageUp | PageDown if !ctrl && !alt => {
            let n = page.max(2) - 1;
            e.move_by(if key == PageDown { Motion::Down(n) } else { Motion::Up(n) }, shift);
        }
        Enter if ctrl => e.insert_line(!shift),
        Enter if !alt => e.newline(),
        Backspace => e.backspace(ctrl),
        Delete if shift && !ctrl => {
            let (text, linewise) = e.cut();
            return Outcome::Copy(text, linewise);
        }
        Delete => e.delete(ctrl),
        Insert if ctrl => {
            let (text, linewise) = e.copy();
            return Outcome::Copy(text, linewise);
        }
        Insert if shift => return Outcome::Paste,
        Escape => {
            if !e.collapse() {
                return Outcome::Ignored;
            }
        }
        Tab if !ctrl && !alt => {
            if shift {
                e.outdent();
            } else {
                e.tab();
            }
        }
        Char(c) if ctrl && !alt => match (c.to_ascii_lowercase(), shift) {
            ('a', false) => e.select_all(),
            ('c', false) => {
                let (text, linewise) = e.copy();
                return Outcome::Copy(text, linewise);
            }
            ('x', false) => {
                let (text, linewise) = e.cut();
                return Outcome::Copy(text, linewise);
            }
            ('v', _) => return Outcome::Paste,
            ('z', false) => {
                e.undo();
            }
            ('z', true) | ('y', false) => {
                e.redo();
            }
            ('d', false) => e.add_next_occurrence(),
            ('l', true) => e.select_all_occurrences(),
            ('l', false) => e.select_line(),
            ('k', true) => e.delete_lines(),
            ('/', _) => e.toggle_comment(),
            (']', _) => e.indent(),
            ('[', _) => e.outdent(),
            _ => return Outcome::Ignored,
        },
        // AltGr arrives as Ctrl+Alt on some layouts and types a character
        Char(c) if ctrl == alt && !c.is_control() => e.insert(c.encode_utf8(&mut [0; 4])),
        _ => return Outcome::Ignored,
    }
    Outcome::Handled
}

/// What to search for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
}
impl Query {
    pub fn pattern(&self) -> Result<regex::Regex, String> {
        let mut p = if self.regex { self.text.clone() } else { regex::escape(&self.text) };
        if self.whole_word {
            p = format!(r"\b(?:{p})\b");
        }
        regex::RegexBuilder::new(&p)
            .case_insensitive(!self.match_case)
            .multi_line(true)
            .size_limit(1 << 22)
            .build()
            .map_err(|e| e.to_string().lines().last().unwrap_or("invalid pattern").trim().to_string())
    }
    /// All matches, up to `limit` (empty matches are skipped).
    pub fn find(&self, text: &str, limit: usize) -> Result<Vec<Range<usize>>, String> {
        if self.text.is_empty() {
            return Ok(vec![]);
        }
        Ok(self.pattern()?.find_iter(text).filter(|m| !m.is_empty()).take(limit).map(|m| m.range()).collect())
    }
    /// What the match `found` becomes: in regex mode `$1` and friends refer to its groups.
    pub fn replacement(&self, text: &str, found: Range<usize>, with: &str) -> String {
        if self.regex {
            if let Some(c) = self.pattern().ok().and_then(|p| p.captures_at(text, found.start)) {
                if c.get(0).is_some_and(|m| m.range() == found) {
                    let mut out = String::new();
                    c.expand(&with.replace("\\n", "\n").replace("\\t", "\t"), &mut out);
                    return out;
                }
            }
        }
        with.to_string()
    }
}

/// One replacement, at an offset valid at the moment it was applied.
#[derive(Clone, Debug)]
struct Change {
    at: usize,
    old: String,
    new: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Typing,
    Erasing,
    Other,
}
#[derive(Clone, Debug)]
struct Step {
    changes: Vec<Change>,
    before: (Vec<Sel>, usize),
    after: (Vec<Sel>, usize),
    kind: Kind,
    id: u64,
}

const MAX_UNDO: usize = 1000;

#[derive(Debug)]
pub struct Editor {
    text: String,
    /// Where each line starts.
    lines: Vec<usize>,
    /// Sorted, not overlapping, never empty.
    sels: Vec<Sel>,
    /// The selection the view follows.
    primary: usize,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The next step may not join the previous one.
    sealed: bool,
    next_id: u64,
    saved: u64,
    /// Changes whenever the text does (for caches).
    pub revision: u64,
    pub tab_width: usize,
    /// Indent with tab characters instead of spaces.
    pub hard_tabs: bool,
    /// Line comment (`//`) or, with a second part, a pair wrapped around each line (`<!--`, `-->`).
    pub comment: Option<(String, String)>,
    /// Typing an opening bracket or quote adds its partner.
    pub auto_pairs: bool,
    /// The file used `\r\n` line ends.
    pub crlf: bool,
    /// Markdown: Enter carries a list, check box or quote on to the next line.
    pub markdown: bool,
    saved_crlf: bool,
    /// A line ending in `:` indents the next (Python, YAML).
    pub colon_indent: bool,
    /// The earliest offset changed since `take_changed_from`.
    changed_from: Option<usize>,
}
impl Default for Editor {
    fn default() -> Self {
        Editor::new("")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Punct,
}
fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}
fn closer(open: char) -> Option<char> {
    Some(match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '"' => '"',
        '\'' => '\'',
        '`' => '`',
        _ => return None,
    })
}
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect()
}

impl Editor {
    pub fn new(source: &str) -> Editor {
        let crlf = source.contains("\r\n");
        let text = if crlf { source.replace("\r\n", "\n") } else { source.to_string() };
        let lines = line_starts(&text);
        let mut e = Editor { text, lines, sels: vec![Sel::caret(0)], primary: 0, undo: vec![], redo: vec![], sealed: false, next_id: 1, saved: 0, revision: 0, tab_width: 4, hard_tabs: false, comment: None, auto_pairs: true, crlf, markdown: false, saved_crlf: crlf, changed_from: None, colon_indent: false };
        e.detect_indent();
        e
    }
    /// Take the indent style from the text: tabs, or the smallest common run of leading spaces.
    fn detect_indent(&mut self) {
        let (mut tabs, mut spaced, mut narrow) = (0, 0, 0);
        for line in self.text.lines().take(2000) {
            if line.starts_with('\t') {
                tabs += 1;
            } else {
                let n = line.len() - line.trim_start_matches(' ').len();
                if n >= 2 && n < line.len() {
                    spaced += 1;
                    if n % 4 == 2 {
                        narrow += 1;
                    }
                }
            }
        }
        if tabs > spaced {
            self.hard_tabs = true;
        } else if narrow > 0 && narrow * 5 >= spaced {
            self.tab_width = 2;
        }
    }

    // ---- reading ----
    pub fn text(&self) -> &str {
        &self.text
    }
    /// The text as it should be written to the file.
    pub fn file_text(&self) -> String {
        if self.crlf { self.text.replace('\n', "\r\n") } else { self.text.clone() }
    }
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
    pub fn line_start(&self, line: usize) -> usize {
        self.lines[line.min(self.lines.len() - 1)]
    }
    /// The end of a line, before its `\n`.
    pub fn line_end(&self, line: usize) -> usize {
        self.lines.get(line + 1).map(|&n| n - 1).unwrap_or(self.text.len())
    }
    pub fn line(&self, line: usize) -> &str {
        &self.text[self.line_start(line)..self.line_end(line)]
    }
    pub fn line_of(&self, at: usize) -> usize {
        match self.lines.binary_search(&at) {
            Ok(i) => i,
            Err(i) => i - 1,
        }
    }
    /// (line, characters from the start of the line), both from zero.
    pub fn position(&self, at: usize) -> (usize, usize) {
        let at = self.floor(at);
        let line = self.line_of(at);
        (line, self.text[self.lines[line]..at].chars().count())
    }
    /// The offset of a character position, clamped to the text.
    pub fn offset(&self, line: usize, column: usize) -> usize {
        let line = line.min(self.lines.len() - 1);
        let s = self.line(line);
        self.line_start(line) + s.char_indices().nth(column).map(|(i, _)| i).unwrap_or(s.len())
    }
    /// The column on screen, with tabs reaching the next stop.
    fn visual_column(&self, at: usize) -> usize {
        let start = self.lines[self.line_of(at)];
        self.text[start..at].chars().fold(0, |v, c| if c == '\t' { (v / self.tab_width + 1) * self.tab_width } else { v + 1 })
    }
    fn offset_at_visual(&self, line: usize, column: usize) -> usize {
        let mut v = 0;
        for (i, c) in self.line(line).char_indices() {
            let next = if c == '\t' { (v / self.tab_width + 1) * self.tab_width } else { v + 1 };
            if next > column {
                return self.lines[line] + i;
            }
            v = next;
        }
        self.line_end(line)
    }
    fn floor(&self, at: usize) -> usize {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }
    fn before(&self, at: usize) -> Option<char> {
        self.text[..at].chars().next_back()
    }
    fn after(&self, at: usize) -> Option<char> {
        self.text[at..].chars().next()
    }
    fn prev(&self, at: usize) -> usize {
        at - self.before(at).map_or(0, char::len_utf8)
    }
    fn next(&self, at: usize) -> usize {
        at + self.after(at).map_or(0, char::len_utf8)
    }
    pub fn word_left(&self, at: usize) -> usize {
        let mut p = at;
        while self.before(p).is_some_and(|c| class(c) == Class::Space) {
            p = self.prev(p);
        }
        if let Some(k) = self.before(p).map(class) {
            while self.before(p).is_some_and(|c| class(c) == k) {
                p = self.prev(p);
            }
        }
        p
    }
    pub fn word_right(&self, at: usize) -> usize {
        let mut p = at;
        while self.after(p).is_some_and(|c| class(c) == Class::Space) {
            p = self.next(p);
        }
        if let Some(k) = self.after(p).map(class) {
            while self.after(p).is_some_and(|c| class(c) == k) {
                p = self.next(p);
            }
        }
        p
    }
    /// The word (or run of spaces or punctuation) at a position.
    pub fn word_at(&self, at: usize) -> Range<usize> {
        let at = self.floor(at);
        let here = self.after(at).filter(|&c| c != '\n').map(class);
        let left = self.before(at).filter(|&c| c != '\n').map(class);
        // at the end of a word, the word to the left is meant
        let k = match (left, here) {
            (Some(Class::Word), h) if h != Some(Class::Word) => Class::Word,
            (_, Some(k)) => k,
            (Some(k), None) => k,
            (None, None) => return at..at,
        };
        let same = |c: char| c != '\n' && class(c) == k;
        let (mut a, mut b) = (at, at);
        while self.before(a).is_some_and(same) {
            a = self.prev(a);
        }
        while self.after(b).is_some_and(same) {
            b = self.next(b);
        }
        a..b
    }

    fn note_change(&mut self, at: usize) {
        self.changed_from = Some(self.changed_from.map_or(at, |c| c.min(at)));
    }
    /// Where the text first changed since this was last asked (for incremental colouring).
    pub fn take_changed_from(&mut self) -> Option<usize> {
        self.changed_from.take()
    }
    /// The bracket beside `at` and its partner, as their offsets.
    pub fn matching_bracket(&self, at: usize) -> Option<(usize, usize)> {
        const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
        let at = self.floor(at);
        let pair_of = |c: char| PAIRS.iter().find(|p| p.0 == c || p.1 == c).copied();
        let (pos, c) = self.after(at).filter(|&c| pair_of(c).is_some()).map(|c| (at, c)).or_else(|| self.before(at).filter(|&c| pair_of(c).is_some()).map(|c| (self.prev(at), c)))?;
        let (open, close) = pair_of(c)?;
        let mut depth = 0usize;
        // far-off partners are not worth a scan on every frame
        const REACH: usize = 200_000;
        let found = if c == open {
            self.text[pos..].char_indices().take(REACH).find_map(|(i, x)| {
                if x == open {
                    depth += 1;
                } else if x == close {
                    depth -= 1;
                }
                (depth == 0).then_some(pos + i)
            })
        } else {
            self.text[..pos + 1].char_indices().rev().take(REACH).find_map(|(i, x)| {
                if x == close {
                    depth += 1;
                } else if x == open {
                    depth -= 1;
                }
                (depth == 0).then_some(i)
            })
        };
        found.map(|f| (pos, f))
    }
    /// Remove spaces and tabs at the ends of lines.
    pub fn trim_line_ends(&mut self) {
        let edits = (0..self.lines.len())
            .filter_map(|l| {
                let line = self.line(l);
                let keep = line.trim_end_matches([' ', '\t']).len();
                (keep < line.len()).then(|| (self.lines[l] + keep..self.line_end(l), String::new()))
            })
            .collect();
        self.edit_keeping(edits);
    }

    // ---- selections ----
    pub fn selections(&self) -> &[Sel] {
        &self.sels
    }
    pub fn primary(&self) -> Sel {
        self.sels[self.primary]
    }
    /// The caret the view should keep in sight.
    pub fn head(&self) -> usize {
        self.primary().head
    }
    /// Sort, clamp and merge the selections, keeping track of the primary one.
    fn normalize(&mut self) {
        if self.sels.is_empty() {
            self.sels.push(Sel::caret(0));
        }
        self.primary = self.primary.min(self.sels.len() - 1);
        for i in 0..self.sels.len() {
            let s = self.sels[i];
            let (a, h) = (self.floor(s.anchor), self.floor(s.head));
            self.sels[i] = Sel { anchor: a, head: h, goal: s.goal };
        }
        let mine = self.sels[self.primary];
        self.sels.sort_by_key(|s| (s.start(), s.end()));
        let mut out: Vec<Sel> = Vec::with_capacity(self.sels.len());
        for s in std::mem::take(&mut self.sels) {
            match out.last_mut() {
                Some(l) if s.start() < l.end() || s.start() == l.start() || (s.start() == l.end() && (s.is_empty() || l.is_empty())) => {
                    let (a, b) = (l.start().min(s.start()), l.end().max(s.end()));
                    let backwards = l.head < l.anchor;
                    *l = if backwards { Sel::new(b, a) } else { Sel { anchor: a, head: b, goal: l.goal } };
                }
                _ => out.push(s),
            }
        }
        self.sels = out;
        self.primary = self.sels.iter().position(|s| s.start() <= mine.head && mine.head <= s.end()).unwrap_or(0);
    }
    pub fn set_selections(&mut self, sels: Vec<Sel>, primary: usize) {
        self.sels = sels;
        self.primary = primary;
        self.sealed = true;
        self.normalize();
    }
    pub fn select(&mut self, anchor: usize, head: usize) {
        self.set_selections(vec![Sel::new(anchor, head)], 0);
    }
    /// A click: place the caret, or with `extend` move only the selection's head.
    pub fn click(&mut self, at: usize, extend: bool) {
        let anchor = if extend { self.primary().anchor } else { at };
        self.select(anchor, at);
    }
    /// Alt+click: another caret (or remove the one that is there).
    pub fn add_caret(&mut self, at: usize) {
        let at = self.floor(at);
        if self.sels.len() > 1 {
            if let Some(i) = self.sels.iter().position(|s| s.start() <= at && at <= s.end()) {
                self.sels.remove(i);
                self.primary = self.sels.len() - 1;
                self.sealed = true;
                return;
            }
        }
        self.sels.push(Sel::caret(at));
        self.primary = self.sels.len() - 1;
        self.sealed = true;
        self.normalize();
    }
    /// Double click.
    pub fn select_word(&mut self, at: usize) {
        let w = self.word_at(at);
        self.select(w.start, w.end);
    }
    /// Ctrl+L: whole lines, extending downwards each time.
    pub fn select_line(&mut self) {
        let sels = self
            .sels
            .iter()
            .map(|s| {
                let first = self.line_of(s.start());
                // a selection of whole lines ends at the next line's start, so this takes one more each time
                let next = self.line_of(s.end()) + 1;
                Sel::new(self.lines[first], self.lines.get(next).copied().unwrap_or(self.text.len()))
            })
            .collect();
        self.set_selections(sels, self.primary);
    }
    pub fn select_all(&mut self) {
        self.select(0, self.text.len());
    }
    /// Escape: back to one caret. Returns false when there was nothing to drop.
    pub fn collapse(&mut self) -> bool {
        if self.sels.len() > 1 {
            let p = self.primary();
            self.set_selections(vec![p], 0);
            true
        } else if !self.sels[0].is_empty() {
            let h = self.sels[0].head;
            self.select(h, h);
            true
        } else {
            false
        }
    }
    /// Ctrl+D: select the word, then each further occurrence of it.
    pub fn add_next_occurrence(&mut self) {
        let p = self.primary();
        if p.is_empty() {
            let w = self.word_at(p.head);
            if !w.is_empty() {
                self.sels[self.primary] = Sel::new(w.start, w.end);
                self.normalize();
            }
            return;
        }
        let needle = self.text[p.range()].to_string();
        let from = self.primary().end();
        let taken = |at: usize, s: &[Sel]| s.iter().any(|x| at < x.end() && at + needle.len() > x.start());
        let found = self.text[from..].match_indices(&needle).map(|(i, _)| i + from).chain(self.text[..from].match_indices(&needle).map(|(i, _)| i)).find(|&i| !taken(i, &self.sels));
        if let Some(i) = found {
            self.sels.push(Sel::new(i, i + needle.len()));
            self.primary = self.sels.len() - 1;
            self.normalize();
        }
    }
    /// Ctrl+Shift+L: every occurrence of the selection or word.
    pub fn select_all_occurrences(&mut self) {
        let p = self.primary();
        let r = if p.is_empty() { self.word_at(p.head) } else { p.range() };
        if r.is_empty() {
            return;
        }
        let needle = self.text[r.clone()].to_string();
        let sels: Vec<Sel> = self.text.match_indices(&needle).take(10_000).map(|(i, _)| Sel::new(i, i + needle.len())).collect();
        let primary = sels.iter().position(|s| s.start() == r.start).unwrap_or(0);
        self.set_selections(sels, primary);
    }
    /// Ctrl+Alt+Up/Down: a caret on the line above or below.
    pub fn add_cursor_vertical(&mut self, down: bool) {
        let edge = if down { self.sels.len() - 1 } else { 0 };
        let s = self.sels[edge];
        let line = self.line_of(s.head);
        if (down && line + 1 >= self.lines.len()) || (!down && line == 0) {
            return;
        }
        let goal = s.goal.unwrap_or_else(|| self.visual_column(s.head));
        let at = self.offset_at_visual(if down { line + 1 } else { line - 1 }, goal);
        self.sels.push(Sel { anchor: at, head: at, goal: Some(goal) });
        self.primary = self.sels.len() - 1;
        self.sealed = true;
        self.normalize();
    }

    /// Move every caret; with `extend` the selections grow.
    pub fn move_by(&mut self, m: Motion, extend: bool) {
        self.sealed = true;
        for i in 0..self.sels.len() {
            let s = self.sels[i];
            let mut goal = None;
            // a plain arrow key on a selection goes to its edge
            let from = match m {
                Motion::Up(_) if !extend => s.start(),
                Motion::Down(_) if !extend => s.end(),
                _ => s.head,
            };
            let to = match m {
                Motion::Left if !extend && !s.is_empty() => s.start(),
                Motion::Right if !extend && !s.is_empty() => s.end(),
                Motion::Left => self.prev(s.head),
                Motion::Right => self.next(s.head),
                Motion::WordLeft => self.word_left(s.head),
                Motion::WordRight => self.word_right(s.head),
                Motion::Up(n) | Motion::Down(n) => {
                    let g = s.goal.unwrap_or_else(|| self.visual_column(from));
                    goal = Some(g);
                    let line = self.line_of(from);
                    match m {
                        Motion::Up(_) if line == 0 => 0,
                        Motion::Up(_) => self.offset_at_visual(line.saturating_sub(n), g),
                        _ if line + 1 >= self.lines.len() => self.text.len(),
                        _ => self.offset_at_visual((line + n).min(self.lines.len() - 1), g),
                    }
                }
                Motion::LineStart => {
                    let line = self.line_of(s.head);
                    let start = self.lines[line];
                    let indented = start + self.indent_of(line).len();
                    if s.head == indented { start } else { indented }
                }
                Motion::LineEnd => self.line_end(self.line_of(s.head)),
                Motion::DocStart => 0,
                Motion::DocEnd => self.text.len(),
            };
            self.sels[i] = Sel { anchor: if extend { s.anchor } else { to }, head: to, goal };
        }
        self.normalize();
    }
    fn indent_of(&self, line: usize) -> &str {
        let s = self.line(line);
        &s[..s.len() - s.trim_start_matches([' ', '\t']).len()]
    }
    fn indent_unit(&self) -> String {
        if self.hard_tabs { "\t".into() } else { " ".repeat(self.tab_width) }
    }

    // ---- changing ----
    /// Replace ranges (sorted, not overlapping, in current offsets) as one step, then set the selections.
    fn apply(&mut self, edits: Vec<(Range<usize>, String)>, sels: Vec<Sel>, primary: usize, kind: Kind) {
        let edits: Vec<_> = edits.into_iter().filter(|(r, n)| !r.is_empty() || !n.is_empty()).collect();
        let before = (self.sels.clone(), self.primary);
        let mut changes = Vec::with_capacity(edits.len());
        // from the end, so earlier offsets stay valid
        for (r, new) in edits.into_iter().rev() {
            if self.text[r.clone()] == new {
                continue;
            }
            let old = self.text[r.clone()].to_string();
            self.text.replace_range(r.clone(), &new);
            self.note_change(r.start);
            changes.push(Change { at: r.start, old, new });
        }
        if !changes.is_empty() {
            self.lines = line_starts(&self.text);
        }
        self.sels = sels;
        self.primary = primary;
        self.normalize();
        if changes.is_empty() {
            return;
        }
        self.revision += 1;
        self.redo.clear();
        let id = self.next_id;
        self.next_id += 1;
        let after = (self.sels.clone(), self.primary);
        let join = !self.sealed && kind != Kind::Other && self.undo.last().is_some_and(|l| l.kind == kind && l.after == before);
        // a space after a word starts a new undo step, so undo takes back a word at a time
        let new_word = kind == Kind::Typing && changes.iter().all(|c| c.new == " " || c.new == "\n") && self.undo.last().and_then(|l| l.changes.last()).is_some_and(|c| !c.new.ends_with(' '));
        match self.undo.last_mut() {
            Some(last) if join && !new_word => {
                last.changes.extend(changes);
                last.after = after;
                last.id = id;
            }
            _ => self.undo.push(Step { changes, before, after, kind, id }),
        }
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.sealed = false;
    }
    /// For each selection: what range to replace, with what, and where the selection ends up within the new text.
    fn edit_each(&mut self, kind: Kind, mut f: impl FnMut(&Editor, usize, Sel) -> (Range<usize>, String, Range<usize>)) {
        let mut edits: Vec<(Range<usize>, String)> = vec![];
        let mut sels = vec![];
        let mut delta: isize = 0;
        let mut done = 0;
        for (i, &s) in self.sels.iter().enumerate() {
            let (mut r, new, caret) = f(self, i, s);
            // neighbouring carets must not delete the same text twice
            if r.start < done {
                r.start = done;
                r.end = r.end.max(done);
            }
            done = r.end;
            let at = (r.start as isize + delta) as usize;
            sels.push(Sel::new(at + caret.start, at + caret.end));
            delta += new.len() as isize - r.len() as isize;
            edits.push((r, new));
        }
        self.apply(edits, sels, self.primary, kind);
    }
    /// A typed character or text.
    pub fn insert(&mut self, typed: &str) {
        let mut chars = typed.chars();
        let one = chars.next().filter(|_| chars.next().is_none());
        if let (true, Some(c)) = (self.auto_pairs, one) {
            // wrap selections in the pair
            if let Some(close) = closer(c) {
                if self.sels.iter().all(|s| !s.is_empty()) {
                    return self.edit_each(Kind::Other, |e, _, s| {
                        let inner = &e.text[s.range()];
                        let n = inner.len();
                        (s.range(), format!("{c}{inner}{close}"), c.len_utf8()..c.len_utf8() + n)
                    });
                }
            }
            // typing the closer that is already there steps over it
            if matches!(c, ')' | ']' | '}' | '"' | '\'' | '`') && self.sels.iter().all(|s| s.is_empty() && self.after(s.head) == Some(c)) {
                return self.move_by(Motion::Right, false);
            }
            if let Some(close) = closer(c) {
                let quote = close == c;
                let fits = self.sels.iter().all(|s| {
                    s.is_empty()
                        && self.after(s.head).is_none_or(|n| n.is_whitespace() || ")]},.;:".contains(n))
                        && !(quote && self.before(s.head).is_some_and(|p| class(p) == Class::Word || p == c))
                });
                if fits {
                    return self.edit_each(Kind::Other, |_, _, s| (s.range(), format!("{c}{close}"), c.len_utf8()..c.len_utf8()));
                }
            }
            // a closing brace on a blank line moves back one level
            if c == '}' && self.sels.iter().all(|s| s.is_empty() && { let l = self.line_of(s.head); s.head > self.lines[l] && self.text[self.lines[l]..s.head].trim().is_empty() }) {
                return self.edit_each(Kind::Other, |e, _, s| {
                    let start = e.lines[e.line_of(s.head)];
                    let lead = &e.text[start..s.head];
                    let keep = lead.strip_suffix(&e.indent_unit()).unwrap_or(lead);
                    let new = format!("{keep}}}");
                    let n = new.len();
                    (start..s.head, new, n..n)
                });
            }
        }
        let kind = if one.is_some() { Kind::Typing } else { Kind::Other };
        // typing over a selection starts a new undo step, which the following characters then join
        if self.sels.iter().any(|s| !s.is_empty()) {
            self.sealed = true;
        }
        let typed = typed.replace("\r\n", "\n");
        self.edit_each(kind, |_, _, s| (s.range(), typed.clone(), typed.len()..typed.len()));
    }
    /// Enter: a new line with the same indent (deeper after an opening bracket).
    pub fn newline(&mut self) {
        if self.markdown && self.sels.len() == 1 && self.sels[0].is_empty() && self.continue_list() {
            return;
        }
        self.edit_each(Kind::Other, |e, _, s| {
            let line = e.line_of(s.start());
            let lead = e.indent_of(line);
            let lead = &lead[..lead.len().min(s.start() - e.lines[line])];
            let opened = e.before(s.start()).filter(|c| matches!(c, '{' | '(' | '['));
            let mut new = format!("\n{lead}");
            let block = e.colon_indent && e.text[e.lines[line]..s.start()].trim_end().ends_with(':');
            if opened.is_some() || block {
                new.push_str(&e.indent_unit());
            }
            let caret = new.len();
            if opened.and_then(closer).is_some_and(|c| e.after(s.end()) == Some(c)) {
                new.push('\n');
                new.push_str(lead);
            }
            (s.range(), new, caret..caret)
        });
    }
    /// Enter inside a Markdown list item or quote: the next line gets the same mark; on an empty item the mark goes.
    fn continue_list(&mut self) -> bool {
        let at = self.sels[0].head;
        let line = self.line_of(at);
        let start = self.lines[line];
        let lead = self.indent_of(line).to_string();
        let rest = &self.line(line)[lead.len()..];
        let numbered = rest.split_once(". ").and_then(|(n, _)| (n.len() <= 6).then(|| n.parse::<u32>().ok()).flatten().map(|v| (n.len() + 2, format!("{}. ", v + 1))));
        let found = ["- [ ] ", "- [x] ", "- [X] ", "- ", "* ", "+ ", "> "]
            .iter()
            .find(|m| rest.starts_with(**m))
            .map(|m| (m.len(), if m.starts_with("- [") { "- [ ] ".to_string() } else { m.to_string() }))
            .or(numbered);
        let Some((len, next)) = found else { return false };
        if at < start + lead.len() + len {
            return false;
        }
        if self.line(line).len() == lead.len() + len {
            // a blank line ends the list, so what is typed next does not become part of its last item
            let gap = if line > 0 && !self.line(line - 1).trim().is_empty() { "\n" } else { "" };
            let r = start..self.line_end(line);
            self.apply(vec![(r, gap.to_string())], vec![Sel::caret(start + gap.len())], 0, Kind::Other);
        } else {
            let new = format!("\n{lead}{next}");
            let caret = at + new.len();
            self.apply(vec![(at..at, new)], vec![Sel::caret(caret)], 0, Kind::Other);
        }
        true
    }
    /// Backspace (`word`: Ctrl+Backspace).
    pub fn backspace(&mut self, word: bool) {
        let kind = if word || self.sels.iter().any(|s| !s.is_empty()) { Kind::Other } else { Kind::Erasing };
        self.edit_each(kind, |e, _, s| {
            if !s.is_empty() {
                return (s.range(), String::new(), 0..0);
            }
            let at = s.head;
            if word {
                return (e.word_left(at)..at, String::new(), 0..0);
            }
            // between the two halves of an empty pair: remove both
            if e.auto_pairs && e.before(at).and_then(closer).is_some_and(|c| e.after(at) == Some(c)) {
                return (e.prev(at)..e.next(at), String::new(), 0..0);
            }
            let start = e.lines[e.line_of(at)];
            let lead = &e.text[start..at];
            if !e.hard_tabs && lead.len() > 1 && lead.bytes().all(|b| b == b' ') {
                let back = (lead.len() - 1) % e.tab_width + 1;
                return (at - back..at, String::new(), 0..0);
            }
            (e.prev(at)..at, String::new(), 0..0)
        });
    }
    /// Delete forwards (`word`: Ctrl+Delete).
    pub fn delete(&mut self, word: bool) {
        let kind = if word || self.sels.iter().any(|s| !s.is_empty()) { Kind::Other } else { Kind::Erasing };
        self.edit_each(kind, |e, _, s| {
            let r = if !s.is_empty() { s.range() } else { s.head..if word { e.word_right(s.head) } else { e.next(s.head) } };
            (r, String::new(), 0..0)
        });
    }

    /// The lines the selections touch, as sorted runs of neighbouring lines.
    fn line_blocks(&self) -> Vec<(usize, usize)> {
        let mut blocks: Vec<(usize, usize)> = vec![];
        for s in &self.sels {
            let a = self.line_of(s.start());
            let mut b = self.line_of(s.end());
            // a selection ending at the start of a line does not include that line
            if b > a && s.end() == self.lines[b] {
                b -= 1;
            }
            match blocks.last_mut() {
                Some(l) if a <= l.1 + 1 => l.1 = l.1.max(b),
                _ => blocks.push((a, b)),
            }
        }
        blocks
    }
    /// Apply small edits (sorted) and carry the selections along with the text.
    fn edit_keeping(&mut self, edits: Vec<(Range<usize>, String)>) {
        let map = |p: usize, right: bool| {
            let mut delta = 0isize;
            for (r, n) in &edits {
                if p < r.start || (p == r.start && !(right && r.is_empty())) {
                    break;
                }
                if p < r.end {
                    return (r.start as isize + delta) as usize + (p - r.start).min(n.len());
                }
                delta += n.len() as isize - r.len() as isize;
            }
            (p as isize + delta) as usize
        };
        let sels = self
            .sels
            .iter()
            .map(|s| {
                // a caret moves behind text inserted at it; the start of a selection stays in front of it
                let both = s.is_empty();
                let forward = s.head >= s.anchor;
                Sel::new(map(s.anchor, both || !forward), map(s.head, both || forward))
            })
            .collect();
        self.apply(edits, sels, self.primary, Kind::Other);
    }
    pub fn indent(&mut self) {
        let unit = self.indent_unit();
        let mut edits = vec![];
        for (a, b) in self.line_blocks() {
            for l in a..=b {
                if !self.line(l).is_empty() || self.sels.iter().all(Sel::is_empty) {
                    edits.push((self.lines[l]..self.lines[l], unit.clone()));
                }
            }
        }
        self.edit_keeping(edits);
    }
    pub fn outdent(&mut self) {
        let mut edits = vec![];
        for (a, b) in self.line_blocks() {
            for l in a..=b {
                let s = self.line(l);
                let n = if s.starts_with('\t') { 1 } else { s.bytes().take(self.tab_width).take_while(|&c| c == b' ').count() };
                if n > 0 {
                    edits.push((self.lines[l]..self.lines[l] + n, String::new()));
                }
            }
        }
        self.edit_keeping(edits);
    }
    /// The Tab key: indent selected lines, or insert up to the next stop.
    pub fn tab(&mut self) {
        if self.sels.iter().any(|s| self.line_of(s.start()) != self.line_of(s.end())) {
            return self.indent();
        }
        self.edit_each(Kind::Other, |e, _, s| {
            let new = if e.hard_tabs { "\t".to_string() } else { " ".repeat(e.tab_width - e.visual_column(s.start()) % e.tab_width) };
            let n = new.len();
            (s.range(), new, n..n)
        });
    }
    /// Ctrl+/.
    pub fn toggle_comment(&mut self) {
        let Some((open, close)) = self.comment.clone() else { return };
        let blocks = self.line_blocks();
        let lines: Vec<usize> = blocks.iter().flat_map(|&(a, b)| a..=b).filter(|&l| !self.line(l).trim().is_empty()).collect();
        if lines.is_empty() {
            return;
        }
        let commented = lines.iter().all(|&l| self.line(l).trim_start().starts_with(&open) && self.line(l).trim_end().ends_with(&close));
        let column = lines.iter().map(|&l| self.indent_of(l).len()).min().unwrap_or(0);
        let mut edits = vec![];
        for l in lines {
            let (start, line) = (self.lines[l], self.line(l));
            if commented {
                let at = start + self.indent_of(l).len();
                let spaced = self.text[at + open.len()..].starts_with(' ');
                edits.push((at..at + open.len() + spaced as usize, String::new()));
                if !close.is_empty() {
                    let end = start + line.trim_end().len();
                    let from = end - close.len();
                    let from = if self.text[..from].ends_with(' ') && from - 1 >= at + open.len() + spaced as usize { from - 1 } else { from };
                    edits.push((from..end, String::new()));
                }
            } else {
                edits.push((start + column..start + column, format!("{open} ")));
                if !close.is_empty() {
                    let end = self.line_end(l);
                    edits.push((end..end, format!(" {close}")));
                }
            }
        }
        self.edit_keeping(edits);
    }
    /// Alt+Up/Down.
    pub fn move_lines(&mut self, down: bool) {
        let blocks = self.line_blocks();
        if (down && blocks.last().is_some_and(|b| b.1 + 1 >= self.lines.len())) || (!down && blocks.first().is_some_and(|b| b.0 == 0)) {
            return;
        }
        let mut edits = vec![];
        let mut moves: Vec<(Range<usize>, isize)> = vec![];
        for (a, b) in blocks {
            let (first, last) = if down { (a, b + 1) } else { (a - 1, b) };
            let mut rows: Vec<&str> = (first..=last).map(|l| self.line(l)).collect();
            let neighbour = if down {
                rows.rotate_right(1);
                self.line(b + 1).len() as isize + 1
            } else {
                rows.rotate_left(1);
                -(self.line(a - 1).len() as isize + 1)
            };
            moves.push((self.lines[a]..self.line_end(b) + 1, neighbour));
            edits.push((self.lines[first]..self.line_end(last), rows.join("\n")));
        }
        let shift = |p: usize| moves.iter().find(|(r, _)| p >= r.start && p < r.end).map(|(_, d)| (p as isize + d) as usize).unwrap_or(p);
        let sels = self
            .sels
            .iter()
            .map(|s| {
                let a = shift(s.anchor);
                let h = shift(s.head);
                // the end of a selection that stops at the next line's start moves with the block
                let tail = |p: usize, other: usize, moved: usize| if p > other && moved == p { (p as isize + (shift(other) as isize - other as isize)) as usize } else { moved };
                Sel::new(tail(s.anchor, s.head, a), tail(s.head, s.anchor, h))
            })
            .collect();
        self.apply(edits, sels, self.primary, Kind::Other);
    }
    /// Shift+Alt+Up/Down: copy the lines; the selections end up on the lower or upper copy.
    pub fn duplicate_lines(&mut self, down: bool) {
        let blocks = self.line_blocks();
        let mut edits = vec![];
        for &(a, b) in &blocks {
            let block = self.text[self.lines[a]..self.line_end(b)].to_string();
            edits.push((self.lines[a]..self.lines[a], format!("{block}\n")));
        }
        let sels = self
            .sels
            .iter()
            .map(|s| {
                let mut added = 0;
                for (&(a, _), (_, text)) in blocks.iter().zip(&edits) {
                    let inside = self.line_of(s.start()) >= a;
                    // on the upper copy only earlier blocks push the selection down
                    let own = blocks.iter().rev().find(|x| x.0 <= self.line_of(s.start())).map(|x| x.0);
                    if inside && (down || own != Some(a)) {
                        added += text.len();
                    }
                }
                Sel::new(s.anchor + added, s.head + added)
            })
            .collect();
        self.apply(edits, sels, self.primary, Kind::Other);
    }
    /// Ctrl+Shift+K.
    pub fn delete_lines(&mut self) {
        let blocks = self.line_blocks();
        let column = self.visual_column(self.head());
        let mut edits = vec![];
        let mut starts = vec![];
        let mut removed = 0;
        for (a, b) in blocks {
            let r = if b + 1 < self.lines.len() {
                self.lines[a]..self.lines[b + 1]
            } else if a > 0 {
                self.lines[a] - 1..self.text.len()
            } else {
                0..self.text.len()
            };
            starts.push(r.start - removed.min(r.start));
            removed += r.len();
            edits.push((r, String::new()));
        }
        self.apply(edits, starts.iter().map(|&s| Sel::caret(s)).collect(), 0, Kind::Other);
        // keep the column
        let sels = self.sels.iter().map(|s| Sel::caret(self.offset_at_visual(self.line_of(s.head), column))).collect();
        self.sels = sels;
        self.normalize();
        let after = (self.sels.clone(), self.primary);
        if let Some(l) = self.undo.last_mut() {
            l.after = after;
        }
    }
    /// Ctrl+Enter / Ctrl+Shift+Enter: an empty line below or above, wherever the caret is in the line.
    pub fn insert_line(&mut self, below: bool) {
        let carets: Vec<Sel> = self
            .sels
            .iter()
            .map(|s| {
                let l = self.line_of(s.head);
                Sel::caret(if below { self.line_end(l) } else { self.lines[l] + self.indent_of(l).len() })
            })
            .collect();
        self.sels = carets;
        self.normalize();
        if below {
            self.newline();
        } else {
            self.edit_each(Kind::Other, |e, _, s| {
                let l = e.line_of(s.head);
                let lead = e.indent_of(l);
                (e.lines[l]..e.lines[l], format!("{lead}\n"), lead.len()..lead.len())
            });
        }
    }

    // ---- clipboard ----
    /// What copy puts on the clipboard, and whether it is whole lines (nothing was selected).
    pub fn copy(&self) -> (String, bool) {
        if self.sels.iter().all(Sel::is_empty) {
            let mut lines: Vec<usize> = self.sels.iter().map(|s| self.line_of(s.head)).collect();
            lines.dedup();
            (lines.iter().map(|&l| format!("{}\n", self.line(l))).collect(), true)
        } else {
            (self.sels.iter().filter(|s| !s.is_empty()).map(|s| &self.text[s.range()]).collect::<Vec<_>>().join("\n"), false)
        }
    }
    pub fn cut(&mut self) -> (String, bool) {
        let out = self.copy();
        if out.1 {
            self.delete_lines();
        } else {
            self.delete(false);
        }
        out
    }
    /// Paste; `linewise` is what `copy` returned for this text.
    pub fn paste(&mut self, text: &str, linewise: bool) {
        let text = text.replace("\r\n", "\n");
        if text.is_empty() {
            return;
        }
        if linewise && text.ends_with('\n') && self.sels.iter().all(Sel::is_empty) {
            return self.edit_each(Kind::Other, |e, _, s| {
                let start = e.lines[e.line_of(s.head)];
                let caret = text.len() + s.head - start;
                // replace nothing at the line start; the caret stays on its own line, below the pasted ones
                (start..start, text.clone(), caret..caret)
            });
        }
        // as many lines as carets: one each
        let parts: Vec<&str> = text.strip_suffix('\n').unwrap_or(&text).split('\n').collect();
        let spread = self.sels.len() > 1 && parts.len() == self.sels.len();
        self.edit_each(Kind::Other, |_, i, s| {
            let new = if spread { parts[i].to_string() } else { text.clone() };
            let n = new.len();
            (s.range(), new, n..n)
        });
    }

    // ---- formatting (Markdown) ----
    /// Put `open` and `close` around each selection, or take them away if they are already there. A caret gets an
    /// empty pair to type into.
    pub fn surround(&mut self, open: &str, close: &str) {
        let there = |e: &Editor, s: Sel| e.text[..s.start()].ends_with(open) && e.text[s.end()..].starts_with(close);
        let remove = self.sels.iter().all(|&s| there(self, s));
        self.edit_each(Kind::Other, |e, _, s| {
            let inner = e.text[s.range()].to_string();
            let n = inner.len();
            if remove {
                (s.start() - open.len()..s.end() + close.len(), inner, 0..n)
            } else {
                (s.range(), format!("{open}{inner}{close}"), open.len()..open.len() + n)
            }
        });
    }
    /// Make the selected lines headings, list items or check boxes (again: plain lines). Replaces another such mark.
    pub fn toggle_line_prefix(&mut self, prefix: &str) {
        const MARKS: [&str; 9] = ["- [ ] ", "- [x] ", "- ", "* ", "1. ", "> ", "### ", "## ", "# "];
        let lines: Vec<usize> = self.line_blocks().iter().flat_map(|&(a, b)| a..=b).collect();
        let only = lines.len() == 1;
        let lines: Vec<usize> = lines.into_iter().filter(|&l| only || !self.line(l).trim().is_empty()).collect();
        let mark_of = |s: &str| MARKS.iter().find(|m| s.starts_with(**m)).copied();
        let remove = lines.iter().all(|&l| mark_of(&self.line(l)[self.indent_of(l).len()..]) == Some(prefix));
        let edits = lines
            .into_iter()
            .map(|l| {
                let at = self.lines[l] + self.indent_of(l).len();
                let old = mark_of(&self.text[at..self.line_end(l)]).map_or(0, str::len);
                (at..at + old, if remove { String::new() } else { prefix.to_string() })
            })
            .collect();
        self.edit_keeping(edits);
    }

    // ---- find and replace ----
    /// Replace one match (the caller found it) and select what comes after.
    pub fn replace(&mut self, found: Range<usize>, with: &str) {
        let end = found.start + with.len();
        self.apply(vec![(found, with.to_string())], vec![Sel::caret(end)], 0, Kind::Other);
    }
    /// Replace every match as one undo step; returns how many.
    pub fn replace_all(&mut self, q: &Query, with: &str) -> Result<usize, String> {
        let found = q.find(&self.text, 100_000)?;
        let n = found.len();
        let edits = found.into_iter().map(|r| (r.clone(), q.replacement(&self.text, r, with))).collect();
        self.edit_keeping(edits);
        Ok(n)
    }
    /// Replace the whole text (reloading a file, ticking a check box) as an undoable step.
    pub fn set_text(&mut self, new: &str) {
        let new = new.replace("\r\n", "\n");
        let head = self.head();
        self.apply(vec![(0..self.text.len(), new)], vec![Sel::caret(head)], 0, Kind::Other);
    }

    // ---- undo ----
    fn restore(&mut self, sels: (Vec<Sel>, usize)) {
        self.lines = line_starts(&self.text);
        self.sels = sels.0;
        self.primary = sels.1;
        self.normalize();
        self.revision += 1;
        self.sealed = true;
    }
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else { return false };
        for c in step.changes.iter().rev() {
            self.text.replace_range(c.at..c.at + c.new.len(), &c.old);
            self.note_change(c.at);
        }
        self.restore(step.before.clone());
        self.redo.push(step);
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else { return false };
        for c in &step.changes {
            self.text.replace_range(c.at..c.at + c.old.len(), &c.new);
            self.note_change(c.at);
        }
        self.restore(step.after.clone());
        self.undo.push(step);
        true
    }
    fn state(&self) -> u64 {
        self.undo.last().map_or(0, |s| s.id)
    }
    /// Differs from what was last saved (undoing back to it counts as unchanged).
    pub fn is_dirty(&self) -> bool {
        self.state() != self.saved || self.crlf != self.saved_crlf
    }
    /// Switch between `\n` and `\r\n` line ends in the saved file.
    pub fn toggle_line_ends(&mut self) {
        self.crlf = !self.crlf;
        self.revision += 1;
    }
    pub fn mark_saved(&mut self) {
        self.saved = self.state();
        self.saved_crlf = self.crlf;
        self.sealed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "ab|cd" has a caret; "a[bc|]d" a selection with the caret at its end.
    fn ed(marked: &str) -> Editor {
        let mut text = String::new();
        let mut sels = vec![];
        let mut open = None;
        for c in marked.chars() {
            match c {
                '[' if marked.contains("|]") => open = Some(text.len()),
                '|' => sels.push(match open {
                    Some(a) => Sel::new(a, text.len()),
                    None => Sel::caret(text.len()),
                }),
                ']' if open.is_some() => open = None,
                c => text.push(c),
            }
        }
        let mut e = Editor::new(&text);
        e.tab_width = 4;
        if !sels.is_empty() {
            e.set_selections(sels, 0);
        }
        e
    }
    fn show(e: &Editor) -> String {
        let mut t = e.text().to_string();
        for s in e.selections().iter().rev() {
            if s.is_empty() {
                t.insert(s.head, '|');
            } else {
                t.insert_str(s.end(), "|]");
                t.insert(s.start(), '[');
            }
        }
        t
    }

    #[test]
    fn typing_pairs_and_undo_by_word() {
        let mut e = ed("|");
        for c in "let x".chars() {
            e.insert(&c.to_string());
        }
        assert_eq!(show(&e), "let x|");
        e.undo();
        assert_eq!(show(&e), "let|", "one word at a time");
        e.undo();
        assert_eq!(show(&e), "|");
        assert!(!e.undo());
        e.redo();
        e.redo();
        assert_eq!(show(&e), "let x|");
        e.insert("(");
        assert_eq!(show(&e), "let x(|)");
        e.insert(")");
        assert_eq!(show(&e), "let x()|", "steps over the closer");
        let mut e = ed("say |");
        e.insert("\"");
        assert_eq!(show(&e), "say \"|\"");
        e.backspace(false);
        assert_eq!(show(&e), "say |", "the empty pair goes together");
        let mut e = ed("don|");
        e.insert("'");
        assert_eq!(show(&e), "don'|", "no pair inside a word");
        let mut e = ed("a [word|] b");
        e.insert("(");
        assert_eq!(show(&e), "a ([word|]) b", "wraps the selection");
    }

    #[test]
    fn typing_over_a_selection_undoes_in_one_step() {
        let mut e = ed("a [word|] b");
        for c in ["n", "e", "w"] {
            e.insert(c);
        }
        assert_eq!(show(&e), "a new| b");
        e.undo();
        assert_eq!(show(&e), "a [word|] b");
        assert!(!e.is_dirty());
        e.redo();
        assert_eq!(show(&e), "a new| b");
    }

    #[test]
    fn enter_indents_and_braces_outdent() {
        let mut e = ed("fn f() {|}");
        e.newline();
        assert_eq!(show(&e), "fn f() {\n    |\n}");
        let mut e = ed("    one|");
        e.newline();
        assert_eq!(show(&e), "    one\n    |");
        e.insert("}");
        assert_eq!(show(&e), "    one\n}|");
        let mut e = ed("if x:|");
        e.colon_indent = true;
        e.newline();
        assert_eq!(show(&e), "if x:\n    |");
        let mut e = ed("        |x");
        e.backspace(false);
        assert_eq!(show(&e), "    |x", "back one indent level");
    }

    #[test]
    fn many_carets_edit_together() {
        let mut e = ed("a|1\nb|2\nc|3");
        e.insert("-");
        assert_eq!(show(&e), "a-|1\nb-|2\nc-|3");
        e.backspace(false);
        assert_eq!(show(&e), "a|1\nb|2\nc|3");
        e.paste("x\ny\nz", false);
        assert_eq!(show(&e), "ax|1\nby|2\ncz|3", "one line per caret");
        e.undo();
        assert_eq!(show(&e), "a|1\nb|2\nc|3");
        assert!(e.collapse() && e.selections().len() == 1);
        // carets that run into each other become one
        let mut e = ed("ab|c|d");
        e.backspace(true);
        assert_eq!(show(&e), "|d");
    }

    #[test]
    fn next_occurrence_and_all_occurrences() {
        let mut e = ed("fo|o bar foo baz foo");
        e.add_next_occurrence();
        assert_eq!(show(&e), "[foo|] bar foo baz foo");
        e.add_next_occurrence();
        e.add_next_occurrence();
        e.add_next_occurrence();
        assert_eq!(e.selections().len(), 3);
        e.insert("qux");
        assert_eq!(e.text(), "qux bar qux baz qux");
        let mut e = ed("a x a |a");
        e.select_all_occurrences();
        assert_eq!(e.selections().len(), 3);
    }

    #[test]
    fn movement_by_word_line_and_column() {
        let mut e = ed("|let alpha = beta;\n    x\nlonger line here");
        e.move_by(Motion::WordRight, false);
        assert_eq!(e.position(e.head()), (0, 3));
        e.move_by(Motion::WordRight, true);
        assert_eq!(&e.text()[e.primary().range()], " alpha");
        e.move_by(Motion::LineEnd, false);
        e.move_by(Motion::Down(1), false);
        assert_eq!(e.position(e.head()), (1, 5), "short line clamps");
        e.move_by(Motion::Down(1), false);
        assert_eq!(e.position(e.head()), (2, 16), "and the column comes back");
        e.move_by(Motion::Down(1), false);
        assert_eq!(e.head(), e.text().len());
        e.move_by(Motion::Up(1), false);
        e.move_by(Motion::LineStart, false);
        assert_eq!(e.position(e.head()), (1, 4));
        e.move_by(Motion::LineStart, false);
        assert_eq!(e.position(e.head()), (1, 0));
        let mut e = ed("héllo wörld|");
        e.move_by(Motion::WordLeft, false);
        assert_eq!(show(&e), "héllo |wörld");
        e.move_by(Motion::Left, false);
        e.move_by(Motion::Left, false);
        assert_eq!(show(&e), "héll|o wörld");
        e.select_word(2);
        assert_eq!(show(&e), "[héllo|] wörld");
    }

    #[test]
    fn line_commands() {
        let mut e = ed("one\ntw|o\nthree");
        e.move_lines(true);
        assert_eq!(show(&e), "one\nthree\ntw|o");
        e.move_lines(true);
        assert_eq!(show(&e), "one\nthree\ntw|o", "nowhere further to go");
        e.move_lines(false);
        e.move_lines(false);
        assert_eq!(show(&e), "tw|o\none\nthree");
        e.duplicate_lines(true);
        assert_eq!(show(&e), "two\ntw|o\none\nthree");
        e.duplicate_lines(false);
        assert_eq!(show(&e), "two\ntw|o\ntwo\none\nthree");
        e.delete_lines();
        assert_eq!(show(&e), "two\ntw|o\none\nthree");
        let mut e = ed("a\nb\nc|");
        e.delete_lines();
        assert_eq!(show(&e), "a\nb|", "the last line takes its line end with it");
        e.undo();
        assert_eq!(show(&e), "a\nb\nc|");
        // a block selection moves as one
        let mut e = ed("[1\n2\n|]3\n4");
        e.move_lines(true);
        assert_eq!(e.text(), "3\n1\n2\n4");
        assert_eq!(&e.text()[e.primary().range()], "1\n2\n");
        let mut e = ed("  ab|c");
        e.insert_line(true);
        assert_eq!(show(&e), "  abc\n  |");
        let mut e = ed("  ab|c");
        e.insert_line(false);
        assert_eq!(show(&e), "  |\n  abc");
        let mut e = ed("x\ny|\nz");
        e.select_line();
        assert_eq!(show(&e), "x\n[y\n|]z");
        e.select_line();
        assert_eq!(show(&e), "x\n[y\nz|]");
    }

    #[test]
    fn indent_and_comments() {
        let mut e = ed("[a\n\nb|]\nc");
        e.tab();
        assert_eq!(e.text(), "    a\n\n    b\nc");
        e.outdent();
        assert_eq!(e.text(), "a\n\nb\nc");
        let mut e = ed("ab|c");
        e.tab();
        assert_eq!(show(&e), "ab  |c", "to the next stop");
        let mut e = ed("  [one\n    two|]\n");
        e.comment = Some(("//".into(), String::new()));
        e.toggle_comment();
        assert_eq!(e.text(), "  // one\n  //   two\n");
        e.toggle_comment();
        assert_eq!(e.text(), "  one\n    two\n");
        let mut e = ed("<b>|</b>");
        e.comment = Some(("<!--".into(), "-->".into()));
        e.toggle_comment();
        assert_eq!(e.text(), "<!-- <b></b> -->");
        e.toggle_comment();
        assert_eq!(e.text(), "<b></b>");
    }

    #[test]
    fn clipboard_with_and_without_a_selection() {
        let mut e = ed("one\nt|wo\nthree");
        assert_eq!(e.copy(), ("two\n".into(), true));
        e.paste("two\n", true);
        assert_eq!(show(&e), "one\ntwo\nt|wo\nthree");
        let (text, linewise) = e.cut();
        assert!(linewise && text == "two\n");
        assert_eq!(e.text(), "one\ntwo\nthree");
        let mut e = ed("ab[cd|]ef");
        assert_eq!(e.cut(), ("cd".into(), false));
        assert_eq!(show(&e), "ab|ef");
    }

    #[test]
    fn find_and_replace() {
        let q = Query { text: "cat".into(), ..Default::default() };
        assert_eq!(q.find("Cat concat cat", 10).unwrap().len(), 3);
        let word = Query { whole_word: true, match_case: true, ..q.clone() };
        assert_eq!(word.find("Cat concat cat", 10).unwrap(), vec![11..14]);
        let mut e = ed("a1 b2| c3");
        let re = Query { text: r"([a-z])(\d)".into(), regex: true, ..Default::default() };
        assert_eq!(e.replace_all(&re, "$2$1").unwrap(), 3);
        assert_eq!(e.text(), "1a 2b 3c");
        e.undo();
        assert_eq!(e.text(), "a1 b2 c3", "one step");
        assert_eq!(e.replace_all(&Query { text: "(".into(), ..Default::default() }, "x").unwrap(), 0, "plain text is not a pattern");
        assert!(Query { text: "(".into(), regex: true, ..Default::default() }.find("(", 5).is_err());
    }

    #[test]
    fn saved_state_line_ends_and_indent_detection() {
        let mut e = Editor::new("a\r\n  b\r\n");
        assert!(e.crlf && e.tab_width == 2 && !e.is_dirty());
        e.insert("x");
        assert!(e.is_dirty());
        assert_eq!(e.file_text(), "xa\r\n  b\r\n");
        e.undo();
        assert!(!e.is_dirty(), "undone back to the saved text");
        e.redo();
        e.mark_saved();
        assert!(!e.is_dirty());
        e.insert("y");
        assert!(e.is_dirty(), "typing after saving must not join the saved step");
        e.undo();
        assert!(!e.is_dirty());
        assert!(Editor::new("a:\n\tb\n\tc\n").hard_tabs);
    }

    #[test]
    fn vs_code_keys() {
        let ctrl = Mods { ctrl: true, ..Default::default() };
        let alt = Mods { alt: true, ..Default::default() };
        let none = Mods::default();
        let mut e = ed("one|\ntwo");
        assert_eq!(apply_key(&mut e, Key::Char('c'), ctrl, 10), Outcome::Copy("one\n".into(), true));
        assert_eq!(apply_key(&mut e, Key::Char('v'), ctrl, 10), Outcome::Paste);
        apply_key(&mut e, Key::Down, alt, 10);
        assert_eq!(e.text(), "two\none");
        apply_key(&mut e, Key::Char('K'), Mods { ctrl: true, shift: true, alt: false }, 10);
        assert_eq!(e.text(), "two");
        apply_key(&mut e, Key::Char('z'), ctrl, 10);
        apply_key(&mut e, Key::Char('z'), ctrl, 10);
        assert_eq!(e.text(), "one\ntwo");
        apply_key(&mut e, Key::Char('!'), none, 10);
        assert!(e.text().contains('!'));
        assert_eq!(apply_key(&mut e, Key::Char('s'), ctrl, 10), Outcome::Ignored, "saving is the application's");
        assert_eq!(apply_key(&mut e, Key::Escape, none, 10), Outcome::Ignored);
    }

    #[test]
    fn markdown_formatting() {
        let mut e = ed("a [word|] b");
        e.surround("**", "**");
        assert_eq!(show(&e), "a **[word|]** b");
        e.surround("**", "**");
        assert_eq!(show(&e), "a [word|] b");
        e.surround("{red}", "{/}");
        assert_eq!(e.text(), "a {red}word{/} b");
        let mut e = ed("x |");
        e.surround("_", "_");
        assert_eq!(show(&e), "x _|_");
        let mut e = ed("[milk\n\neggs|]");
        e.toggle_line_prefix("- ");
        assert_eq!(e.text(), "- milk\n\n- eggs");
        e.toggle_line_prefix("- [ ] ");
        assert_eq!(e.text(), "- [ ] milk\n\n- [ ] eggs");
        e.toggle_line_prefix("- [ ] ");
        assert_eq!(e.text(), "milk\n\neggs");
        let mut e = ed("|");
        e.toggle_line_prefix("# ");
        assert_eq!(show(&e), "# |");
        let mut e = ed("- [x] milk|");
        e.markdown = true;
        e.newline();
        assert_eq!(show(&e), "- [x] milk\n- [ ] |");
        e.newline();
        assert_eq!(show(&e), "- [x] milk\n\n|", "an empty item ends the list, leaving a blank line");
        let mut e = ed("  9. nine|");
        e.markdown = true;
        e.newline();
        assert_eq!(show(&e), "  9. nine\n  10. |");
    }

    #[test]
    fn brackets_changes_and_trimming() {
        let mut e = ed("f(a[1], {|})  \nx\t");
        assert_eq!(e.matching_bracket(1), Some((1, 10)));
        assert_eq!(e.matching_bracket(11), Some((10, 1)), "from just after the closer");
        assert_eq!(e.matching_bracket(3), Some((3, 5)));
        assert_eq!(e.matching_bracket(0), None);
        assert_eq!(e.take_changed_from(), None);
        e.insert("1");
        assert_eq!(e.take_changed_from(), Some(9));
        e.undo();
        assert_eq!(e.take_changed_from(), Some(9));
        e.trim_line_ends();
        assert_eq!(e.text(), "f(a[1], {})\nx");
    }

    /// Random commands must never panic, leave a selection off a character boundary, or break undo.
    #[test]
    fn random_commands_stay_consistent() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..400 {
            let start = "fn é() {\n\tlet a = \"b\";\r\n}\n\n    // end 漢\n";
            let mut e = Editor::new(start);
            e.comment = Some(("//".into(), String::new()));
            let original = e.text().to_string();
            for _ in 0..60 {
                let n = e.text().len() + 1;
                match rnd(24) {
                    0 => e.insert(["a", " ", "(", ")", "\"", "{", "}", "é", "xy\nz"][rnd(9)]),
                    1 => e.newline(),
                    2 => e.backspace(rnd(2) == 0),
                    3 => e.delete(rnd(2) == 0),
                    4 => e.move_by([Motion::Left, Motion::Right, Motion::WordLeft, Motion::WordRight, Motion::Up(1), Motion::Down(2), Motion::LineStart, Motion::LineEnd, Motion::DocStart, Motion::DocEnd][rnd(10)], rnd(2) == 0),
                    5 => e.add_caret(rnd(n)),
                    6 => e.add_cursor_vertical(rnd(2) == 0),
                    7 => e.add_next_occurrence(),
                    8 => e.indent(),
                    9 => e.outdent(),
                    10 => e.tab(),
                    11 => e.toggle_comment(),
                    12 => e.move_lines(rnd(2) == 0),
                    13 => e.duplicate_lines(rnd(2) == 0),
                    14 => e.delete_lines(),
                    15 => e.insert_line(rnd(2) == 0),
                    16 => {
                        let (t, l) = e.copy();
                        e.paste(&t, l);
                    }
                    17 => {
                        e.cut();
                    }
                    18 => e.select_line(),
                    19 => e.click(rnd(n), rnd(2) == 0),
                    20 => {
                        e.undo();
                    }
                    21 => {
                        e.redo();
                    }
                    22 => e.select_all_occurrences(),
                    _ => e.select_word(rnd(n)),
                }
                for s in e.selections() {
                    assert!(e.text().is_char_boundary(s.anchor) && e.text().is_char_boundary(s.head));
                }
                for w in e.selections().windows(2) {
                    assert!(w[0].end() <= w[1].start(), "{:?}", e.selections());
                }
                assert_eq!(e.lines, line_starts(&e.text));
            }
            let end = e.text().to_string();
            let mut steps = 0;
            while e.undo() {
                steps += 1;
            }
            assert_eq!(e.text(), original, "undo returns to the start");
            for _ in 0..steps {
                assert!(e.redo());
            }
            assert_eq!(e.text(), end, "redo returns to where it was");
        }
    }
}
