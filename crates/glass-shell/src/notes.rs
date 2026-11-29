//! Sticky notes: a kind of desktop widget. The widget system places, moves, resizes, removes and remembers them; this
//! file holds their text (saved to `notes.json` in the Nacre configuration folder), shows its Markdown (headings, lists,
//! check boxes, code, text colours...) and edits it with the same keys as the editor (double-click a note).
use super::*;
use glass_ui::edit::{self, Editor, Key, Mods, Outcome, Sel};
use glass_ui::markdown::{self, Doc, Style};
use glass_ui::Face;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sticky {
    pub id: u64,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u8,
    pub text: String,
}

/// (name, paper, ink). The last one is the desktop's glass.
pub const NOTE_COLORS: [(&str, [u8; 3], [u8; 3]); 7] = [
    ("Yellow", [255, 232, 130], [46, 38, 6]),
    ("Pink", [255, 192, 214], [56, 14, 32]),
    ("Green", [192, 236, 182], [14, 44, 16]),
    ("Blue", [186, 218, 255], [10, 32, 60]),
    ("Purple", [217, 202, 255], [34, 18, 62]),
    ("White", [246, 245, 240], [28, 30, 36]),
    ("Glass", [0, 0, 0], [0, 0, 0]),
];
const GLASS: u8 = 6;
const HEAD: f32 = 30.0;
const TOOL: f32 = 28.0;
const TEXT: f32 = 14.0;
const ROW: f32 = 21.0;
const PAD: f32 = 14.0;
const MIN: (f32, f32) = (188.0, 130.0);
const MAX: (f32, f32) = (1000.0, 900.0);
const MAX_NOTES: usize = 100;
const MAX_TEXT: usize = 100_000;
const SAVE_AFTER: Duration = Duration::from_millis(900);

/// Toolbar buttons while editing: label, what it does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Bold,
    Italic,
    Strike,
    Heading,
    Bullet,
    Check,
    Code,
    /// A text colour (index into `TEXT_COLORS`).
    Color(usize),
}
pub const TOOLS: [Tool; 13] = [Tool::Bold, Tool::Italic, Tool::Strike, Tool::Heading, Tool::Bullet, Tool::Check, Tool::Code, Tool::Color(0), Tool::Color(1), Tool::Color(3), Tool::Color(5), Tool::Color(6), Tool::Color(7)];

struct Editing {
    id: u64,
    ed: Editor,
    /// Visual rows as byte ranges, for the text revision and width they were wrapped at.
    rows: Vec<(usize, usize)>,
    wrapped: (u64, u32),
    widths: HashMap<char, f32>,
    scroll: f32,
    /// Keep the caret in sight at the next draw.
    follow: bool,
    /// Dragging a selection with the pointer.
    selecting: bool,
    /// The x the caret returns to when moving up and down.
    goal: Option<f32>,
}

#[derive(Default)]
pub struct NotesLayer {
    /// Back to front.
    pub items: Vec<Sticky>,
    /// Where the notes are saved; none until `load_stickies`, so nothing can overwrite a file that was never read.
    file: Option<PathBuf>,
    editing: Option<Editing>,
    /// Note whose colour choices are showing.
    palette: Option<u64>,
    /// Note asking to be deleted.
    confirm: Option<u64>,
    scroll: HashMap<u64, f32>,
    docs: HashMap<u64, (u64, Arc<Doc>)>,
    images: HashMap<String, Option<Arc<Pixmap>>>,
    dirty: Option<Instant>,
    /// What was last copied from a note, and whether it was whole lines.
    clip: Option<(String, bool)>,
    held: Option<(Key, Mods, Instant)>,
    was_down: bool,
    /// The window on top when editing began; another coming forward ends the edit.
    top_at_edit: Option<u32>,
    /// Editing began in this frame (from a menu): that click must not end it.
    fresh: bool,
    /// The last click on a note: which, when and where (for double clicks).
    last_click: Option<(u64, Instant, f32, f32)>,
}

impl NotesLayer {
    fn index(&self, id: u64) -> Option<usize> {
        self.items.iter().position(|n| n.id == id)
    }
    fn next_id(&self) -> u64 {
        self.items.iter().map(|n| n.id).max().unwrap_or(0) + 1
    }
    fn changed(&mut self) {
        self.dirty.get_or_insert_with(Instant::now);
    }
    /// Write the notes now (atomically, keeping the previous file as `.bak`).
    pub fn save(&mut self) -> std::io::Result<()> {
        self.dirty = None;
        let Some(path) = self.file.clone() else { return Ok(()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(&self.items)?;
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&body)?;
            f.sync_all()?;
        }
        if path.exists() {
            let _ = std::fs::copy(&path, path.with_extension("json.bak"));
        }
        std::fs::rename(tmp, path)
    }
    /// Read `path`. A file that cannot be understood is set aside, never overwritten; returns what went wrong.
    pub fn load(&mut self, path: PathBuf) -> Option<String> {
        let mut problem = None;
        self.items = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Vec<Sticky>>(&bytes) {
                Ok(v) => v,
                Err(e) => {
                    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    let aside = path.with_extension(format!("json.broken-{stamp}"));
                    if std::fs::rename(&path, &aside).is_err() {
                        return Some(format!("{} is damaged and could not be set aside; notes will not be saved", path.display()));
                    }
                    problem = Some(format!("The notes file was damaged ({e}). It was kept as {}", aside.display()));
                    vec![]
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Some(format!("Notes could not be read ({e}); they will not be saved")),
        };
        self.items.truncate(MAX_NOTES);
        let mut seen = std::collections::HashSet::new();
        let mut next = self.next_id();
        for n in &mut self.items {
            if !seen.insert(n.id) {
                n.id = next;
                next += 1;
            }
            let fix = |v: f32, or: f32| if v.is_finite() { v } else { or };
            n.x = fix(n.x, 80.0).clamp(-20000.0, 20000.0);
            n.y = fix(n.y, 80.0).clamp(-20000.0, 20000.0);
            n.w = fix(n.w, 260.0).clamp(MIN.0, MAX.0);
            n.h = fix(n.h, 220.0).clamp(MIN.1, MAX.1);
            n.color = n.color.min(GLASS);
        }
        self.file = Some(path);
        problem
    }
}
impl Drop for NotesLayer {
    fn drop(&mut self) {
        if self.dirty.is_some() {
            let _ = self.save();
        }
    }
}

/// Break text into rows no wider than `width`, at spaces where possible.
fn wrap(text: &str, width: f32, mut advance: impl FnMut(char) -> f32) -> Vec<(usize, usize)> {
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
impl Editing {
    fn advance(&self, c: char) -> f32 {
        self.widths.get(&c).copied().unwrap_or(if c == '\t' { 28.0 } else { TEXT * 0.55 })
    }
    fn x_of(&self, row: (usize, usize), at: usize) -> f32 {
        self.ed.text()[row.0..at.clamp(row.0, row.1)].chars().map(|c| self.advance(c)).sum()
    }
    /// The row a position is shown on (at a wrap point: the later row).
    fn row_of(&self, at: usize) -> usize {
        self.rows.iter().rposition(|r| r.0 <= at).unwrap_or(0)
    }
    /// The position nearest to x on a row.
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
        // the end of a wrapped row is the start of the next one: stay on this row
        let wrapped = self.rows.get(row + 1).is_some_and(|n| n.0 == r.1);
        if wrapped && r.1 > r.0 { r.1 - self.ed.text()[r.0..r.1].chars().next_back().map_or(0, char::len_utf8) } else { r.1 }
    }
    /// Re-wrap if the text or width changed (with the widths measured so far).
    fn rewrap(&mut self, width: f32) {
        let key = (self.ed.revision, width.to_bits());
        if self.wrapped != key || self.rows.is_empty() {
            let rows = wrap(self.ed.text(), width, |c| self.advance(c));
            self.rows = rows;
            self.wrapped = key;
        }
    }
    /// Up, down, Home and End follow the rows on screen.
    fn visual_key(&mut self, key: Key, m: Mods) -> bool {
        if m.ctrl || m.alt || !matches!(key, Key::Up | Key::Down | Key::Home | Key::End) {
            return false;
        }
        self.rewrap(f32::from_bits(self.wrapped.1));
        let primary = self.ed.primary();
        let goal = self.goal.unwrap_or_else(|| self.x_of(self.rows[self.row_of(primary.head)], primary.head));
        let sels: Vec<Sel> = self
            .ed
            .selections()
            .iter()
            .map(|s| {
                let row = self.row_of(s.head);
                let to = match key {
                    Key::Home => self.rows[row].0,
                    Key::End => self.at_x(row, f32::MAX),
                    Key::Up if row == 0 => 0,
                    Key::Down if row + 1 >= self.rows.len() => self.ed.text().len(),
                    _ => {
                        let x = if self.ed.selections().len() == 1 { goal } else { self.x_of(self.rows[row], s.head) };
                        self.at_x(if key == Key::Up { row - 1 } else { row + 1 }, x)
                    }
                };
                Sel::new(if m.shift { s.anchor } else { to }, to)
            })
            .collect();
        self.ed.set_selections(sels, 0);
        self.goal = matches!(key, Key::Up | Key::Down).then_some(goal);
        true
    }
}

/// Where the parts of a note are.
pub struct NoteLayout {
    pub rect: Rect,
    pub head: Rect,
    pub colour: Rect,
    pub edit: Rect,
    pub close: Rect,
    pub body: Rect,
    pub tools: Vec<(Tool, Rect)>,
}

impl Desktop {
    /// Read the saved notes (real sessions; tests point the configuration folder elsewhere first).
    pub fn load_stickies(&mut self) {
        if let Some(p) = self.notes.load(glass_ui::settings::config_dir().join("notes.json")) {
            self.notify("Sticky notes", &p);
        }
        self.sync_note_widgets();
    }
    /// A new note at (x, y), ready for typing.
    pub fn new_note(&mut self, x: f32, y: f32) -> Option<u64> {
        if self.notes.items.len() >= MAX_NOTES {
            self.notify("Sticky notes", "That is a hundred notes. Delete one first.");
            return None;
        }
        self.finish_note();
        let id = self.notes.next_id();
        let color = self.notes.items.last().map_or(0, |n| (n.color + 1) % 5);
        let wb = self.work_bounds_in(self.screen_at(x, y));
        let (w, h) = widgets::preset((3, 3));
        let x = x.clamp(wb.x + 8.0, (wb.right() - w - 8.0).max(wb.x + 8.0));
        let y = y.clamp(wb.y + 8.0, (wb.bottom() - h - 8.0).max(wb.y + 8.0));
        self.notes.items.push(Sticky { id, x, y, w, h, color, text: String::new() });
        self.notes.changed();
        self.place_note(id, x, y, (w, h));
        // a note that cannot be seen would be lost: show the widgets
        if !self.settings.widgets_show {
            self.settings.widgets_show = true;
            self.settings_dirty = true;
        }
        self.edit_note(id);
        Some(id)
    }
    /// Give a note its widget, in the free cells nearest to where it was asked for.
    fn place_note(&mut self, id: u64, x: f32, y: f32, size: (f32, f32)) {
        let (width, height) = (size.0.clamp(MIN.0, MAX.0), size.1.clamp(MIN.1, MAX.1));
        let (col, row) = self.widget_cell_near(x, y, width, height);
        self.widgets.items.push(widgets::Placed { kind: "note".into(), col, row, width, height, w: Box::new(widgets::NoteWidget { id }), letters: Default::default() });
        self.widgets_save();
    }
    /// "Add" in the widget gallery or the editor's menu.
    pub(super) fn add_note_widget(&mut self) -> bool {
        let editing = self.widgets.edit;
        let s = self.primary();
        let made = self.new_note(s.x + s.w * 0.45, s.y + s.h * 0.2).is_some();
        if editing {
            // typing starts once the widget editor is left (double-click the note)
            self.finish_note();
        }
        made
    }
    /// Every note has one widget and every note widget a note (after loading).
    fn sync_note_widgets(&mut self) {
        if self.notes.file.is_none() {
            return;
        }
        let notes = &self.notes;
        let mut seen = std::collections::HashSet::new();
        self.widgets.items.retain(|p| p.w.note().is_none_or(|id| notes.index(id).is_some() && seen.insert(id)));
        let missing: Vec<Sticky> = self.notes.items.iter().filter(|n| !seen.contains(&n.id)).cloned().collect();
        for n in missing {
            self.place_note(n.id, n.x, n.y, (n.w, n.h));
        }
    }
    fn note_widget(&self, id: u64) -> Option<usize> {
        self.widgets.items.iter().position(|p| p.w.note() == Some(id))
    }
    /// A new note where it does not hide an earlier new one (keyboard shortcut).
    pub fn new_note_somewhere(&mut self) {
        let s = self.primary();
        let k = (self.notes.items.len() % 8) as f32 * 34.0;
        self.new_note(s.x + s.w * 0.36 + k, s.y + s.h * 0.2 + k);
    }
    pub fn edit_note(&mut self, id: u64) {
        let Some(i) = self.notes.index(id) else { return };
        if self.notes.editing.as_ref().is_some_and(|e| e.id == id) {
            return;
        }
        self.finish_note();
        let n = &self.notes.items[i];
        let mut ed = Editor::new(&n.text);
        ed.markdown = true;
        ed.auto_pairs = false;
        ed.tab_width = 2;
        let end = ed.text().len();
        ed.select(end, end);
        self.notes.editing = Some(Editing { id, ed, rows: vec![], wrapped: (u64::MAX, 0), widths: HashMap::new(), scroll: 0.0, follow: true, selecting: false, goal: None });
        self.notes.confirm = None;
        self.notes.palette = None;
        self.notes.top_at_edit = self.windows.iter().rev().find(|w| !w.closing && !w.minimized).map(|w| w.id);
        self.notes.fresh = true;
        self.ui.focus = None;
    }
    /// Leave editing and save.
    pub fn finish_note(&mut self) {
        let Some(e) = self.notes.editing.take() else { return };
        self.notes.held = None;
        if let Some(i) = self.notes.index(e.id) {
            let text = e.ed.text().to_string();
            if self.notes.items[i].text != text {
                self.notes.items[i].text = text;
                self.notes.changed();
            }
        }
        if self.notes.dirty.is_some() {
            self.save_stickies();
        }
    }
    fn save_stickies(&mut self) {
        if let Err(e) = self.notes.save() {
            self.notify("Sticky notes could not be saved", &e.to_string());
        }
    }
    pub fn delete_note(&mut self, id: u64) {
        if self.notes.editing.as_ref().is_some_and(|e| e.id == id) {
            self.notes.editing = None;
        }
        if let Some(i) = self.notes.index(id) {
            if let Some(k) = self.note_widget(id) {
                self.widgets.items.remove(k);
                self.widgets.grab = None;
                self.widgets_save();
            }
            self.notes.items.remove(i);
            self.notes.confirm = None;
            self.notes.docs.remove(&id);
            self.notes.scroll.remove(&id);
            self.notes.changed();
            self.save_stickies();
        }
    }
    /// Delete, asking first when there is something to lose.
    pub fn ask_delete_note(&mut self, id: u64) {
        let empty = self.note_text(id).is_some_and(|t| t.trim().is_empty());
        if empty {
            self.delete_note(id);
        } else {
            self.notes.confirm = Some(id);
        }
    }
    pub fn duplicate_note(&mut self, id: u64) {
        self.finish_note();
        let Some(i) = self.notes.index(id) else { return };
        if self.notes.items.len() >= MAX_NOTES {
            return;
        }
        let mut n = self.notes.items[i].clone();
        n.id = self.notes.next_id();
        n.x += 28.0;
        n.y += 28.0;
        let at = self.note_rect(id).map_or((n.x, n.y), |r| (r.x, r.y + r.h + widgets::GAP));
        let size = self.note_rect(id).map_or((n.w, n.h), |r| (r.w, r.h));
        let new = n.id;
        self.notes.items.push(n);
        self.place_note(new, at.0, at.1, size);
        self.notes.changed();
        self.save_stickies();
    }
    pub fn copy_note(&mut self, id: u64) {
        if let Some(t) = self.note_text(id) {
            self.notes.clip = Some((t.clone(), false));
            self.events.push(ShellEvent::SetClipboard(t));
        }
    }
    pub fn show_note_colours(&mut self, id: u64) {
        self.notes.palette = Some(id);
    }
    pub fn set_note_colour(&mut self, id: u64, color: u8) {
        if let Some(i) = self.notes.index(id) {
            self.notes.items[i].color = color.min(GLASS);
            self.notes.palette = None;
            self.notes.changed();
            self.save_stickies();
        }
    }
    /// The note's current text (including unsaved typing).
    pub fn note_text(&self, id: u64) -> Option<String> {
        match &self.notes.editing {
            Some(e) if e.id == id => Some(e.ed.text().to_string()),
            _ => self.notes.index(id).map(|i| self.notes.items[i].text.clone()),
        }
    }
    pub fn editing_note(&self) -> Option<u64> {
        self.notes.editing.as_ref().map(|e| e.id)
    }
    /// A note is being typed in: the keyboard belongs to it.
    pub fn note_wants_keys(&self) -> bool {
        self.notes.editing.is_some() && !self.input_captured() && !self.kiosk && self.emoji.is_none() && self.spotlight.open.is_none() && !self.launcher_open && !self.qs_open && !self.power_open && !self.tray_popup_open() && !self.modal_overlay() && self.dock_focus.is_none() && self.switcher.is_none()
    }
    /// A key for the note being edited.
    pub fn note_key(&mut self, key: Key, m: Mods) {
        let Some(e) = self.notes.editing.as_mut() else { return };
        let id = e.id;
        e.follow = true;
        if !matches!(key, Key::Up | Key::Down) {
            e.goal = None;
        }
        match key {
            Key::Char('b') if m.ctrl && !m.alt => e.ed.surround("**", "**"),
            Key::Char('i') if m.ctrl && !m.alt => e.ed.surround("*", "*"),
            Key::Char('s') if m.ctrl && !m.alt => {
                self.sync_note_text();
                return self.save_stickies();
            }
            _ if e.visual_key(key, m) => {}
            _ => match edit::apply_key(&mut e.ed, key, m, 8) {
                Outcome::Copy(text, linewise) => {
                    self.notes.clip = Some((text.clone(), linewise));
                    self.events.push(ShellEvent::SetClipboard(text));
                }
                Outcome::Paste => self.events.push(ShellEvent::Paste),
                Outcome::Ignored if key == Key::Escape => return self.finish_note(),
                _ => {}
            },
        }
        if self.notes.editing.as_ref().is_some_and(|e| e.id == id) {
            self.sync_note_text();
        }
    }
    /// Keep the saved copy current, so nothing typed is lost if the session ends.
    fn sync_note_text(&mut self) {
        let Some(e) = &self.notes.editing else { return };
        let Some(i) = self.notes.index(e.id) else { return };
        if self.notes.items[i].text != e.ed.text() {
            if e.ed.text().len() > MAX_TEXT {
                if let Some(e) = self.notes.editing.as_mut() {
                    e.ed.undo();
                }
                return;
            }
            self.notes.items[i].text = e.ed.text().to_string();
            self.notes.changed();
        }
    }
    /// Start repeating a held key (frontends whose key events do not repeat by themselves).
    pub fn note_key_hold(&mut self, key: Key, m: Mods) {
        let repeats = !matches!(key, Key::Escape) && !(m.ctrl && matches!(key, Key::Char('v' | 'c' | 'x' | 's')));
        self.notes.held = (repeats && self.notes.editing.is_some()).then(|| (key, m, Instant::now() + Duration::from_millis(self.settings.kb_repeat_delay.into())));
    }
    pub fn note_key_release(&mut self) {
        self.notes.held = None;
    }
    /// The clipboard's text arrived (`None`: use what was copied from a note).
    pub fn paste_text(&mut self, text: Option<String>) {
        if self.notes.editing.is_none() {
            if let Some(text) = text {
                self.paste_into_box(&text);
            }
            return;
        }
        let own = self.notes.clip.clone();
        let Some(text) = text.or_else(|| own.as_ref().map(|c| c.0.clone())) else { return };
        let linewise = own.is_some_and(|c| c.1 && c.0 == text);
        if let Some(e) = self.notes.editing.as_mut() {
            e.ed.paste(&text, linewise);
            e.follow = true;
            self.sync_note_text();
        }
    }
    pub fn note_tool(&mut self, tool: Tool) {
        let Some(e) = self.notes.editing.as_mut() else { return };
        match tool {
            Tool::Bold => e.ed.surround("**", "**"),
            Tool::Italic => e.ed.surround("*", "*"),
            Tool::Strike => e.ed.surround("~~", "~~"),
            Tool::Code => e.ed.surround("`", "`"),
            Tool::Heading => e.ed.toggle_line_prefix("## "),
            Tool::Bullet => e.ed.toggle_line_prefix("- "),
            Tool::Check => e.ed.toggle_line_prefix("- [ ] "),
            Tool::Color(k) => e.ed.surround(&format!("{{{}}}", markdown::COLORS[k].0), "{/}"),
        }
        e.follow = true;
        self.sync_note_text();
    }

    // ------------------------------------------------------------------ layout and pointer
    /// Where a note is: its widget's rectangle (following the pointer while it is moved). `None` while it is not shown
    /// (widgets switched off, or no room on this screen).
    fn note_rect(&self, id: u64) -> Option<Rect> {
        if !self.settings.widgets_show && !self.widgets.edit {
            return None;
        }
        let i = self.note_widget(id)?;
        self.widget_shown_rect(i)
    }
    /// A note's rectangle, also while the widget editor is open (tests).
    #[cfg(test)]
    pub fn note_layout_in_editor(&self, id: u64) -> Option<Rect> {
        self.note_rect(id)
    }
    pub fn note_layout(&self, id: u64) -> Option<NoteLayout> {
        self.notes.index(id)?;
        let r = self.note_rect(id)?;
        let editing = self.editing_note() == Some(id);
        let button = |k: f32| Rect::new(r.right() - 8.0 - 24.0 * (k + 1.0), r.y + 4.0, 22.0, 22.0);
        let mut tools = vec![];
        if editing {
            let (mut x, mut y) = (r.x + 8.0, r.y + HEAD);
            let colours = TOOLS.iter().filter(|t| matches!(t, Tool::Color(_))).count() as f32;
            for t in TOOLS {
                let w = if matches!(t, Tool::Color(_)) { 20.0 } else { 24.0 };
                // the colours stay together: if they do not all fit after the buttons, they start the next row
                let group = t == Tool::Color(0) && x + colours * 22.0 - 2.0 > r.right() - 8.0;
                if group || x + w > r.right() - 8.0 {
                    x = r.x + 8.0;
                    y += TOOL;
                }
                tools.push((t, Rect::new(x, y + 2.0, w, TOOL - 4.0)));
                x += w + 2.0;
            }
        }
        let top = tools.last().map_or(r.y + HEAD, |t| t.1.bottom() + 4.0);
        Some(NoteLayout { rect: r, head: Rect::new(r.x, r.y, r.w, HEAD), close: button(0.0), edit: button(1.0), colour: button(2.0), body: Rect::new(r.x + PAD, top + 2.0, r.w - 2.0 * PAD, (r.bottom() - top - 12.0).max(10.0)), tools })
    }
    fn colour_swatches(r: Rect) -> [Rect; 7] {
        std::array::from_fn(|k| Rect::new(r.x + 10.0 + k as f32 * ((r.w - 20.0) / 7.0), r.y + HEAD + 2.0, ((r.w - 20.0) / 7.0).min(26.0), 24.0))
    }
    fn confirm_buttons(r: Rect) -> (Rect, Rect) {
        let y = r.bottom() - 44.0;
        (Rect::new(r.x + r.w / 2.0 - 92.0, y, 88.0, 30.0), Rect::new(r.x + r.w / 2.0 + 4.0, y, 88.0, 30.0))
    }
    /// Something above the desktop is in the way of the notes.
    fn notes_covered(&self) -> bool {
        let (mx, my) = (self.ui.mx, self.ui.my);
        self.input_captured() || self.kiosk || self.modal_overlay() || self.launcher_open || self.qs_open || self.power_open || self.calendar_open || self.ctx.is_some() || self.tray_popup_open() || self.bt_ui.popup || self.drag.is_some() || self.widgets.grab.is_some() || self.widgets.edit || self.bar_contains(mx, my) || self.topmost_at(mx, my).is_some() || self.toast_under(mx, my)
    }
    /// Where the k-th check box of a note's formatted view is on screen.
    pub fn note_task_rect(&self, id: u64, k: usize) -> Option<Rect> {
        let l = self.note_layout(id)?;
        let r = self.notes.docs.get(&id)?.1.tasks.get(k)?.0;
        let scroll = self.notes.scroll.get(&id).copied().unwrap_or(0.0);
        Some(Rect::new(l.body.x + r.x, l.body.y + r.y - scroll, r.w, r.h))
    }
    /// A click on the "Delete this note?" question. True when it answered it.
    pub(super) fn note_confirm_click(&mut self, x: f32, y: f32) -> bool {
        let Some(id) = self.notes.confirm else { return false };
        let Some(r) = self.note_rect(id) else { return false };
        let (yes, no) = Self::confirm_buttons(r);
        if yes.contains(x, y) {
            self.delete_note(id);
        } else if no.contains(x, y) {
            self.notes.confirm = None;
        } else {
            return false;
        }
        true
    }
    /// The note under a point (nothing else in the way).
    pub fn note_at(&self, x: f32, y: f32) -> Option<u64> {
        if self.windows.iter().any(|w| !w.closing && !w.minimized && w.rect.contains(x, y)) || self.bar_contains(x, y) {
            return None;
        }
        self.notes.items.iter().find(|n| self.note_rect(n.id).is_some_and(|r| r.contains(x, y))).map(|n| n.id)
    }
    /// Pointer input for the notes; runs before the widgets so a note on top of one gets the click.
    pub(super) fn notes_pointer(&mut self) {
        let down = self.ui.down;
        let pressed = (down && !self.notes.was_down) || self.ui.clicked;
        self.notes.was_down = down;
        let (mx, my) = (self.ui.mx, self.ui.my);
        let fresh = std::mem::take(&mut self.notes.fresh);
        // the emoji picker types into the note: its clicks do not end the edit
        if self.emoji.is_some() || self.spotlight.open.is_some() {
            return;
        }
        // while widgets are edited, the editor handles every click (including a note's delete question)
        if self.widgets.edit {
            self.finish_note();
            return;
        }
        if self.notes.editing.is_some() {
            let top = self.windows.iter().rev().find(|w| !w.closing && !w.minimized).map(|w| w.id);
            if top != self.notes.top_at_edit || self.input_captured() {
                self.finish_note();
            }
        }
        if let Some(e) = self.notes.editing.as_mut() {
            if e.selecting {
                if down {
                    let id = e.id;
                    if let Some(l) = self.note_layout(id) {
                        let e = self.notes.editing.as_mut().expect("editing");
                        let row = ((my - l.body.y + e.scroll) / ROW).floor().max(0.0) as usize;
                        let at = e.at_x(row, mx - l.body.x);
                        let anchor = e.ed.primary().anchor;
                        e.ed.select(anchor, at);
                        e.follow = true;
                    }
                } else {
                    e.selecting = false;
                }
                return;
            }
        }
        let hit = if self.notes_covered() { None } else { self.note_at(mx, my) };
        if !pressed {
            return;
        }
        let Some(id) = hit else {
            // a click anywhere else ends editing and closes the little pop-ups
            if !fresh {
                self.finish_note();
                self.notes.confirm = None;
                self.notes.palette = None;
            }
            return;
        };
        if !self.ui.clicked {
            return;
        }
        self.ui.clicked = false;
        self.ui.focus = None;
        if self.editing_note().is_some_and(|e| e != id) {
            self.finish_note();
        }
        let Some(l) = self.note_layout(id) else { return };
        // the left and bottom edges resize, as on every widget
        if let Some(i) = self.note_widget(id) {
            if self.widget_resize_edge(i, mx, my) && !l.tools.iter().any(|(_, r)| r.contains(mx, my)) {
                self.ui.clicked = true;
                return;
            }
        }
        let now = Instant::now();
        let double = self.notes.last_click.is_some_and(|(last, t, x, y)| last == id && now - t < Duration::from_millis(400) && (x - mx).hypot(y - my) < 6.0);
        // a third click starts over rather than counting as another double
        self.notes.last_click = (!double).then_some((id, now, mx, my));
        if self.notes.confirm == Some(id) {
            self.note_confirm_click(mx, my);
            return;
        }
        if self.notes.palette == Some(id) {
            self.notes.palette = None;
            if let Some(k) = Self::colour_swatches(l.rect).iter().position(|s| s.contains(mx, my)) {
                return self.set_note_colour(id, k as u8);
            }
            if l.colour.contains(mx, my) {
                return;
            }
        }
        if l.close.contains(mx, my) {
            self.ask_delete_note(id);
        } else if l.edit.contains(mx, my) {
            if self.editing_note() == Some(id) {
                self.finish_note();
            } else {
                self.edit_note(id);
                self.notes.fresh = false;
            }
        } else if l.colour.contains(mx, my) {
            self.notes.palette = Some(id);
        } else if let Some(&(t, _)) = l.tools.iter().find(|(_, r)| r.contains(mx, my)) {
            self.note_tool(t);
        } else if l.head.contains(mx, my) {
            if double {
                self.edit_note(id);
                self.notes.fresh = false;
            } else {
                // the widget system moves it (and snaps it to the grid when released)
                if let Some(i) = self.note_widget(id) {
                    self.widgets.grab = Some(widgets::Grab::Move { i, ox: mx - l.rect.x, oy: my - l.rect.y });
                }
            }
        } else if self.editing_note() == Some(id) {
            let e = self.notes.editing.as_mut().expect("editing");
            let row = ((my - l.body.y + e.scroll) / ROW).floor().max(0.0) as usize;
            let at = e.at_x(row, mx - l.body.x);
            if double {
                e.ed.select_word(at);
            } else {
                e.ed.click(at, false);
                e.selecting = true;
            }
            e.goal = None;
            e.follow = true;
        } else {
            // the formatted view: check boxes and links work; a double click edits
            let scroll = self.notes.scroll.get(&id).copied().unwrap_or(0.0);
            let (dx, dy) = (mx - l.body.x, my - l.body.y + scroll);
            let doc = self.notes.docs.get(&id).map(|d| d.1.clone());
            let task = doc.as_ref().and_then(|d| d.task_at(dx, dy));
            let link = doc.as_ref().and_then(|d| d.link_at(dx, dy).map(str::to_string));
            if let Some((at, _)) = task {
                if let Some(i) = self.notes.index(id) {
                    if let Some(new) = markdown::toggle_task(&self.notes.items[i].text, at) {
                        self.notes.items[i].text = new;
                        self.notes.changed();
                        self.save_stickies();
                    }
                }
            } else if let Some(link) = link {
                if !self.open_url(&link) {
                    let path = glass_ui::mime::path_of(&link);
                    if path.is_absolute() && path.exists() {
                        self.events.push(ShellEvent::Launch { argv: vec!["xdg-open".into(), path.display().to_string()] });
                    }
                }
            } else if double {
                self.edit_note(id);
                self.notes.fresh = false;
            }
        }
    }
    /// Scroll the note under the pointer.
    pub(super) fn notes_wheel(&mut self, lines: f32) -> bool {
        if self.notes_covered() {
            return false;
        }
        let Some(id) = self.note_at(self.ui.mx, self.ui.my) else { return false };
        match self.notes.editing.as_mut() {
            Some(e) if e.id == id => e.scroll = (e.scroll + lines * ROW).max(0.0),
            _ => {
                let s = self.notes.scroll.entry(id).or_insert(0.0);
                *s = (*s + lines * 36.0).max(0.0);
            }
        }
        true
    }

    // ------------------------------------------------------------------ drawing
    /// Key repeat and the delayed save (the widgets draw the notes); true while further frames are needed.
    pub(super) fn tick_stickies(&mut self) -> bool {
        // key repeat and the delayed save
        if let Some((key, m, when)) = self.notes.held {
            if !self.note_wants_keys() {
                self.notes.held = None;
            } else if Instant::now() >= when {
                self.note_key(key, m);
                let every = Duration::from_millis(1000 / u64::from(self.settings.kb_repeat_rate.max(1)));
                if let Some(h) = self.notes.held.as_mut() {
                    h.2 = when.max(Instant::now() - every) + every;
                }
            }
        }
        if self.notes.dirty.is_some_and(|t| t.elapsed() >= SAVE_AFTER) {
            self.save_stickies();
        }
        self.notes.held.is_some() || self.notes.dirty.is_some()
    }
    pub(super) fn draw_note(&mut self, c: &mut Canvas, id: u64) {
        let (Some(l), Some(i)) = (self.note_layout(id), self.notes.index(id)) else { return };
        let t = self.tokens.clone();
        let n = self.notes.items[i].clone();
        let r = l.rect;
        let glass = n.color == GLASS;
        let (_, paper, ink) = NOTE_COLORS[n.color as usize];
        let ink: [u8; 4] = if glass { t.text } else { [ink[0], ink[1], ink[2], 255] };
        let a = |k: u8| [ink[0], ink[1], ink[2], k];
        let light = !glass || !t.dark;
        let link = if light { [20, 78, 180, 255] } else { t.accent };
        let editing = self.editing_note() == Some(id);
        let covered = self.notes_covered();
        let (mx, my) = if covered || self.note_at(self.ui.mx, self.ui.my) != Some(id) { (-1000.0, -1000.0) } else { (self.ui.mx, self.ui.my) };
        let hover = r.contains(mx, my);
        let rad = t.rad(14.0);
        c.begin_layer(r.inset(-30.0), 1.0);
        c.soft_shadow(r, rad, 16.0, 0.45);
        if glass {
            c.glass(r, rad, &t);
        } else {
            c.fill_rrect(r, rad, [paper[0], paper[1], paper[2], 255]);
        }
        c.fill_rrect(Rect::new(r.x + 10.0, r.y + HEAD - 1.0, r.w - 20.0, 1.0), 0.0, a(30));
        if editing {
            c.stroke_rrect(r.inset(0.5), rad, 2.0, t.accent);
        }
        // header: grip dots, then the buttons (shown while the note is in use)
        for k in 0..3 {
            c.fill_circle(r.x + 16.0 + k as f32 * 7.0, r.y + HEAD / 2.0, 1.8, a(110));
        }
        if hover || editing || self.notes.palette == Some(id) {
            for b in [l.close, l.edit, l.colour] {
                if b.contains(mx, my) {
                    c.fill_rrect(b, 7.0, a(34));
                }
            }
            let (x, y) = (l.close.x + 11.0, l.close.y + 11.0);
            c.line(x - 4.5, y - 4.5, x + 4.5, y + 4.5, 1.8, a(220));
            c.line(x + 4.5, y - 4.5, x - 4.5, y + 4.5, 1.8, a(220));
            let (x, y) = (l.edit.x + 11.0, l.edit.y + 11.0);
            if editing {
                c.line(x - 5.0, y, x - 1.0, y + 4.0, 2.0, a(230));
                c.line(x - 1.0, y + 4.0, x + 5.5, y - 4.0, 2.0, a(230));
            } else {
                c.line(x - 4.0, y + 4.0, x + 4.0, y - 4.0, 3.2, a(220));
                c.line(x - 6.0, y + 6.0, x - 4.0, y + 4.0, 1.4, a(220));
            }
            let (x, y) = (l.colour.x + 11.0, l.colour.y + 11.0);
            c.fill_circle(x, y, 6.5, a(200));
            c.fill_circle(x, y, 4.8, if glass { t.accent } else { [paper[0], paper[1], paper[2], 255] });
        }
        // formatting buttons
        for &(tool, b) in &l.tools {
            if b.contains(mx, my) {
                c.fill_rrect(b, 6.0, a(34));
            }
            if let Tool::Color(k) = tool {
                let col = markdown::color(markdown::COLORS[k].0, light).unwrap_or(ink);
                c.fill_circle(b.x + b.w / 2.0, b.y + b.h / 2.0, 7.0, col);
                continue;
            }
            let (label, face) = match tool {
                Tool::Bold => ("B", Face::Bold),
                Tool::Italic => ("I", Face::Italic),
                Tool::Strike => ("S", Face::Regular),
                Tool::Heading => ("H", Face::Bold),
                Tool::Bullet => ("•", Face::Bold),
                Tool::Check => ("☑", Face::Regular),
                _ => ("<>", Face::Mono),
            };
            let w = c.text_width_face(label, 13.0, face);
            c.text_face(b.x + (b.w - w) / 2.0, b.y + b.h / 2.0 + 4.5, label, 13.0, face, a(235));
            if tool == Tool::Strike {
                c.line(b.x + (b.w - w) / 2.0 - 1.0, b.y + b.h / 2.0, b.x + (b.w + w) / 2.0 + 1.0, b.y + b.h / 2.0, 1.4, a(235));
            }
        }
        let body = l.body;
        c.push_clip(Rect::new(body.x - 3.0, body.y, body.w + 6.0, body.h));
        if editing {
            self.draw_note_editor(c, body, ink, t.accent);
        } else if n.text.trim().is_empty() {
            c.text_face(body.x, body.y + 20.0, "Double-click to write…", TEXT, Face::Italic, a(150));
        } else {
            // lay the document out once per text, width, colour and text size
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (&n.text, body.w.to_bits(), ink, c.scale().to_bits(), c.text_scale.to_bits(), light).hash(&mut h);
            let key = h.finish();
            let doc = match self.notes.docs.get(&id) {
                Some((k, d)) if *k == key => d.clone(),
                _ => {
                    let style = Style { size: TEXT, text: ink, dim: a(175), accent: link, panel: a(20), rule: a(55), breaks: true };
                    let images = &mut self.notes.images;
                    if images.len() > 32 {
                        images.clear();
                    }
                    let d = Arc::new(markdown::layout(c, &n.text, body.w, &style, &mut |url| {
                        images
                            .entry(url.to_string())
                            .or_insert_with(|| {
                                let p = glass_ui::mime::path_of(url);
                                (p.is_absolute() && p.is_file()).then(|| glass_ui::library::load(&p, 1200)).flatten().map(Arc::new)
                            })
                            .clone()
                    }));
                    self.notes.docs.insert(id, (key, d.clone()));
                    d
                }
            };
            let max = (doc.height - body.h).max(0.0);
            let scroll = self.notes.scroll.get(&id).copied().unwrap_or(0.0).min(max);
            self.notes.scroll.insert(id, scroll);
            doc.draw(c, body.x, body.y - scroll, body);
            if max > 0.0 {
                let h = (body.h * body.h / doc.height).max(18.0);
                c.fill_rrect(Rect::new(body.right() - 1.0, body.y + (body.h - h) * scroll / max, 4.0, h), 2.0, a(70));
            }
        }
        c.pop_clip();
        if self.notes.palette == Some(id) {
            let sw = Self::colour_swatches(r);
            c.fill_rrect(Rect::new(r.x + 6.0, sw[0].y - 2.0, r.w - 12.0, 28.0), 9.0, [28, 30, 40, 240]);
            for (k, s) in sw.iter().enumerate() {
                let col = if k as u8 == GLASS { [120, 132, 160, 255] } else { [NOTE_COLORS[k].1[0], NOTE_COLORS[k].1[1], NOTE_COLORS[k].1[2], 255] };
                c.fill_circle(s.x + s.w / 2.0, s.y + 12.0, 9.0, col);
                if k as u8 == n.color || s.contains(mx, my) {
                    c.stroke_rrect(Rect::new(s.x + s.w / 2.0 - 11.0, s.y + 1.0, 22.0, 22.0), 11.0, 1.8, [255, 255, 255, 255]);
                }
            }
        }
        if self.notes.confirm == Some(id) {
            let (yes, no) = Self::confirm_buttons(r);
            c.fill_rrect(Rect::new(r.x + 8.0, yes.y - 34.0, r.w - 16.0, 70.0), 10.0, [28, 30, 40, 244]);
            let q = "Delete this note?";
            let w = c.text_width(q, 14.0, true);
            c.text(r.x + (r.w - w) / 2.0, yes.y - 12.0, q, 14.0, true, [255, 255, 255, 255]);
            for (b, label, fill, tc) in [(yes, "Delete", t.danger, [30, 6, 6, 255]), (no, "Keep", [255, 255, 255, 40], [255, 255, 255, 255])] {
                c.fill_rrect(b, 8.0, fill);
                let w = c.text_width(label, 13.0, true);
                c.text(b.x + (b.w - w) / 2.0, b.y + 20.0, label, 13.0, true, tc);
            }
        }
        c.end_layer();
    }
    fn draw_note_editor(&mut self, c: &mut Canvas, body: Rect, ink: [u8; 4], accent: [u8; 4]) {
        let Some(e) = self.notes.editing.as_mut() else { return };
        // measure the characters in use, then wrap with those widths
        let mut learned = false;
        for ch in e.ed.text().chars() {
            if !e.widths.contains_key(&ch) {
                let w = if ch == '\t' { c.text_width_face("    ", TEXT, Face::Regular) } else { c.text_width_face(ch.encode_utf8(&mut [0; 4]), TEXT, Face::Regular) };
                e.widths.insert(ch, w);
                learned = true;
            }
        }
        if learned {
            e.rows.clear();
        }
        e.rewrap(body.w - 4.0);
        let total = e.rows.len() as f32 * ROW;
        let head = e.row_of(e.ed.head()) as f32 * ROW;
        if std::mem::take(&mut e.follow) {
            e.scroll = e.scroll.clamp((head + ROW - body.h).max(0.0), head);
        }
        e.scroll = e.scroll.min((total - body.h).max(0.0));
        let sels = e.ed.selections().to_vec();
        let first = (e.scroll / ROW) as usize;
        let last = (((e.scroll + body.h) / ROW) as usize + 1).min(e.rows.len());
        for k in first..last {
            let row = e.rows[k];
            let y = body.y + k as f32 * ROW - e.scroll;
            for s in sels.iter().filter(|s| !s.is_empty() && s.start() <= row.1 && s.end() > row.0) {
                let x0 = e.x_of(row, s.start());
                // a selected line end shows as a little extra
                let x1 = e.x_of(row, s.end()) + if s.end() > row.1 { 5.0 } else { 0.0 };
                c.fill_rrect(Rect::new(body.x + x0, y + 1.0, (x1 - x0).max(2.0), ROW - 2.0), 3.0, [accent[0], accent[1], accent[2], 110]);
            }
            let line = e.ed.text()[row.0..row.1].replace('\t', "    ");
            c.text_face(body.x, y + 15.0, &line, TEXT, Face::Regular, ink);
        }
        for s in &sels {
            let k = e.row_of(s.head);
            let x = e.x_of(e.rows[k], s.head);
            c.fill_rrect(Rect::new(body.x + x - 0.5, body.y + k as f32 * ROW - e.scroll + 2.0, 1.8, ROW - 4.0), 0.9, ink);
        }
        if e.ed.text().is_empty() {
            c.text_face(body.x + 5.0, body.y + 15.0, "Write in Markdown…  Esc when done", 12.5, Face::Italic, [ink[0], ink[1], ink[2], 140]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_breaks_at_spaces_and_long_words() {
        let rows = |t: &str, w: f32| wrap(t, w, |_| 1.0).into_iter().map(|(a, b)| t[a..b].to_string()).collect::<Vec<_>>();
        assert_eq!(rows("one two three", 8.0), ["one two ", "three"]);
        assert_eq!(rows("abcdefghij", 4.0), ["abcd", "efgh", "ij"]);
        assert_eq!(rows("a\n\nbb", 9.0), ["a", "", "bb"]);
        assert_eq!(rows("hi supercalifragilistic", 8.0), ["hi ", "supercal", "ifragili", "stic"]);
        // every character is on exactly one row
        let t = "word  word éé漢 word\nlast ";
        assert_eq!(rows(t, 3.0).concat(), t.replace('\n', ""));
    }

    #[test]
    fn a_damaged_file_is_kept_and_nothing_unread_is_overwritten() {
        let dir = std::env::temp_dir().join(format!("glass-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notes.json");
        // never loaded: saving does nothing
        let mut unread = NotesLayer::default();
        unread.items.push(Sticky { id: 1, ..Default::default() });
        unread.save().unwrap();
        assert!(!path.exists());
        std::fs::write(&path, "{ not json").unwrap();
        let mut l = NotesLayer::default();
        let said = l.load(path.clone()).expect("reports the damage");
        assert!(said.contains("broken-"), "{said}");
        assert!(std::fs::read_dir(&dir).unwrap().any(|f| std::fs::read_to_string(f.unwrap().path()).unwrap() == "{ not json"));
        l.items.push(Sticky { id: 1, w: 1e30, h: 5.0, color: 99, text: "hi".into(), ..Default::default() });
        l.save().unwrap();
        let mut again = NotesLayer::default();
        assert_eq!(again.load(path.clone()), None);
        let n = &again.items[0];
        assert_eq!((n.w, n.h, n.color, n.text.as_str()), (MAX.0, MIN.1, GLASS, "hi"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
