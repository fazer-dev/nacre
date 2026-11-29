//! Desktop widgets: small glass cards on the desktop (clock, calendar, system, notifications), placed on a grid.
//!
//! **For app authors:** implement [`Widget`] and register a factory with [`Registry::register`]; the shell takes care of
//! the glass card, placement, dragging, sizes, the gallery and saving the layout. A widget draws only inside the
//! rectangle it is given and reports clicks by returning a [`WidgetAction`]. See docs/WIDGETS.md.
use super::*;
use crate::media;
use super::shortcuts;
use chrono::{DateTime, Datelike, Local, Timelike};

/// What a widget can ask the shell to do when it is clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetAction {
    OpenCalendar,
    OpenPage(usize),
    OpenApp(AppKind),
    Launch(Vec<String>),
    Media(media::Cmd),
}

/// Read-only view of the world handed to a widget each frame.
pub struct WidgetCtx<'a> {
    pub t: &'a Tokens,
    pub now: DateTime<Local>,
    pub h24: bool,
    pub sys: &'a SysState,
    pub history: &'a [HistItem],
    pub stats: &'a Stats,
    /// The music or video player, if one is open.
    pub player: Option<&'a media::Player>,
    /// How loud the computer's sound is right now.
    pub levels: &'a media::Levels,
    /// Pointer in layout units; far off-screen when the widget is not under the pointer.
    pub mouse: (f32, f32),
    pub clicked: bool,
}
impl WidgetCtx<'_> {
    pub fn hover(&self, r: Rect) -> bool {
        r.contains(self.mouse.0, self.mouse.1)
    }
    pub fn clicked_in(&self, r: Rect) -> bool {
        self.clicked && self.hover(r)
    }
}

/// CPU and memory load, sampled about once a second while a widget needs them.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub cpu: f32,
    pub mem: f32,
    last: Option<(u64, u64)>,
}
impl Stats {
    pub fn sample(&mut self) {
        if let Ok(s) = std::fs::read_to_string("/proc/stat") {
            if let Some(l) = s.lines().next() {
                let v: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
                if v.len() >= 5 {
                    let total: u64 = v.iter().sum();
                    let idle = v[3] + v[4];
                    if let Some((pt, pi)) = self.last {
                        let (dt, di) = (total.saturating_sub(pt), idle.saturating_sub(pi));
                        if dt > 0 {
                            self.cpu = (1.0 - di as f32 / dt as f32).clamp(0.0, 1.0);
                        }
                    }
                    self.last = Some((total, idle));
                }
            }
        }
        if let Ok(s) = std::fs::read_to_string("/proc/meminfo") {
            let get = |k: &str| s.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|x| x.parse::<f32>().ok());
            if let (Some(t), Some(a)) = (get("MemTotal:"), get("MemAvailable:")) {
                if t > 0.0 {
                    self.mem = (1.0 - a / t).clamp(0.0, 1.0);
                }
            }
        }
    }
}

pub trait Widget {
    /// Stable id used in the saved layout ("clock").
    fn kind(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn about(&self) -> &'static str;
    /// Allowed sizes in grid cells (w, h); the first is the default.
    fn sizes(&self) -> &'static [(u8, u8)];
    /// Draw into `r` (the card's content area, already padded) for size index `size`.
    fn draw(&mut self, c: &mut Canvas, r: Rect, size: usize, cx: &WidgetCtx) -> Option<WidgetAction>;
    /// The smallest it can be resized to, in layout units (by default its first size, a little smaller).
    fn min_size(&self) -> (f32, f32) {
        let (w, h) = preset(self.sizes()[0]);
        ((w * 0.75).max(CELL), (h * 0.75).max(CELL))
    }
    /// A sticky note's number (notes are widgets the desktop draws itself; see notes.rs).
    fn note(&self) -> Option<u64> {
        None
    }
    /// What was chosen for this particular widget, kept with the layout.
    fn config(&self) -> String {
        String::new()
    }
    fn set_config(&mut self, _config: &str) {}
    /// Drawn straight on the wallpaper, without a card.
    fn bare(&self) -> bool {
        false
    }
    /// Can be shown with or without a card.
    fn card_choice(&self) -> bool {
        false
    }
    /// Looks it can take on, and the one in use.
    fn styles(&self) -> &'static [&'static str] {
        &[]
    }
    fn style(&self) -> usize {
        0
    }
    /// Needs to know what is playing / how it sounds.
    fn wants_player(&self) -> bool {
        false
    }
    fn wants_sound(&self) -> bool {
        false
    }
    /// A shortcut (the desktop draws it, with the application's icon).
    fn shortcut(&self) -> Option<&shortcuts::Shortcut> {
        None
    }
    /// Needs CPU/memory statistics.
    fn wants_stats(&self) -> bool {
        false
    }
}

/// A widget's choices as one word (the layout file separates words by spaces).
fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"=;:/.,_-".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 2 < b.len()).then(|| std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// How much to enlarge text and shapes for a content area of this size, relative to one `base` units big.
fn scale_for(r: Rect, base: (f32, f32)) -> f32 {
    (r.w / base.0).min(r.h / base.1).clamp(0.8, 2.6)
}

/// The font family, text size and weight a widget is drawn with.
fn lettering<'a>(s: &'a glass_ui::Settings, own: &'a Letters) -> (&'a str, f32, bool) {
    let font = if own.font.is_empty() { &s.widget_font } else { &own.font };
    (font, own.size.unwrap_or(s.widget_text), own.bold.unwrap_or(s.widget_bold))
}

type Factory = fn() -> Box<dyn Widget>;
/// The widgets that can be added. Apps add theirs with `register`.
pub struct Registry(Vec<(&'static str, Factory)>);
impl Registry {
    pub fn builtin() -> Registry {
        let mut r = Registry(vec![]);
        r.register("clock", || Box::new(ClockWidget));
        r.register("calendar", || Box::new(CalendarWidget { offset: 0 }));
        r.register("system", || Box::new(SystemWidget));
        r.register("notifications", || Box::new(NotificationsWidget));
        r.register("note", || Box::new(NoteWidget { id: 0 }));
        r.register("dayclock", || Box::new(DayClockWidget { card: true }));
        r.register("media", || Box::new(MediaWidget));
        r.register("shortcut", || Box::new(shortcuts::ShortcutWidget { s: Default::default(), card: true }));
        r.register("visualizer", || Box::new(VisualizerWidget { style: 0, card: true }));
        r
    }
    pub fn register(&mut self, kind: &'static str, f: Factory) {
        self.0.retain(|(k, _)| *k != kind);
        self.0.push((kind, f));
    }
    pub fn create(&self, kind: &str) -> Option<Box<dyn Widget>> {
        self.0.iter().find(|(k, _)| *k == kind).map(|(_, f)| f())
    }
    pub fn kinds(&self) -> Vec<&'static str> {
        self.0.iter().map(|(k, _)| *k).collect()
    }
}

/// Grid geometry (layout units): cells measured from the top-right corner of the work area.
pub const CELL: f32 = 88.0;
pub const GAP: f32 = 12.0;
const STEP: f32 = CELL + GAP;
const MARGIN: f32 = 14.0;
/// While resizing, a width or height this close to a whole number of cells snaps to it.
const SNAP: f32 = 9.0;

/// The size in layout units of `(w, h)` grid cells.
pub fn preset((w, h): (u8, u8)) -> (f32, f32) {
    (w as f32 * STEP - GAP, h as f32 * STEP - GAP)
}
/// How many cells a length takes up.
fn span(len: f32) -> i32 {
    (((len + GAP) / STEP - 0.01).ceil() as i32).max(1)
}

/// One widget's own lettering; whatever is not set follows the setting for all widgets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letters {
    /// A font family ("" = follow).
    pub font: String,
    pub size: Option<f32>,
    pub bold: Option<bool>,
}
impl Letters {
    pub fn is_default(&self) -> bool {
        *self == Letters::default()
    }
    fn word(&self) -> String {
        let mut v = vec![];
        if !self.font.is_empty() {
            v.push(format!("font={}", self.font.replace(';', "")));
        }
        v.extend(self.size.map(|s| format!("size={s:.2}")));
        v.extend(self.bold.map(|b| format!("bold={}", u8::from(b))));
        v.join(";")
    }
    fn read(&mut self, word: &str) {
        for part in word.split(';') {
            match part.split_once('=') {
                Some(("font", v)) => self.font = v.chars().filter(|c| !c.is_control()).take(80).collect(),
                Some(("size", v)) => self.size = v.parse::<f32>().ok().filter(|s| s.is_finite()).map(|s| s.clamp(glass_ui::settings::WIDGET_TEXT.0, glass_ui::settings::WIDGET_TEXT.1)),
                Some(("bold", v)) => self.bold = Some(v == "1"),
                _ => {}
            }
        }
    }
}

pub struct Placed {
    pub kind: String,
    /// Cells from the right edge / top edge of the work area.
    pub col: i32,
    pub row: i32,
    /// Size in layout units; any size can be chosen by dragging.
    pub width: f32,
    pub height: f32,
    pub w: Box<dyn Widget>,
    pub letters: Letters,
}
impl Placed {
    /// The largest of the widget's own sizes that fits in this one.
    pub fn size_index(&self) -> usize {
        let sizes = self.w.sizes();
        (0..sizes.len())
            .filter(|&i| {
                let (w, h) = preset(sizes[i]);
                w <= self.width + 1.0 && h <= self.height + 1.0
            })
            .max_by_key(|&i| sizes[i].0 as u32 * sizes[i].1 as u32)
            .unwrap_or(0)
    }
}

/// What the pointer is doing to a widget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grab {
    /// Moving it; the pointer holds it at this offset from its top-left corner.
    Move { i: usize, ox: f32, oy: f32 },
    /// Resizing by its left edge, bottom edge or both (the right and top edges stay), keeping the pointer's offset.
    Resize { i: usize, left: bool, bottom: bool, ox: f32, oy: f32 },
}
pub struct WidgetLayer {
    pub items: Vec<Placed>,
    pub registry: Registry,
    pub edit: bool,
    /// Save changes to the config directory (real sessions); tests keep everything in memory.
    pub persist: bool,
    pub stats: Stats,
    stats_ms: f32,
    sampled: Option<std::time::Instant>,
    pub grab: Option<Grab>,
    /// How many widgets were drawn in the last frame (the rest were behind solid windows or did not fit).
    pub shown: usize,
}

impl WidgetLayer {
    pub fn path() -> std::path::PathBuf {
        glass_ui::settings::config_dir().join("widgets.txt")
    }
    pub fn new() -> WidgetLayer {
        WidgetLayer { items: vec![], registry: Registry::builtin(), edit: false, persist: false, stats: Stats::default(), stats_ms: 1000.0, sampled: None, grab: None, shown: 0 }
    }
    /// Saved layout, or the default (a clock) the first time.
    pub fn load() -> WidgetLayer {
        let mut l = WidgetLayer::new();
        match std::fs::read_to_string(Self::path()) {
            Ok(text) => l.parse(&text),
            Err(_) => {
                l.add("clock");
            }
        }
        l
    }
    pub(crate) fn parse(&mut self, text: &str) {
        for line in text.lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            // "kind col row width height [choices|-] [lettering]"; older layouts: "kind col row size-number"
            if !(4..=7).contains(&p.len()) {
                continue;
            }
            let choices = p.get(5).filter(|v| **v != "-").map(|v| decode(v));
            let mut letters = Letters::default();
            // the time-and-day widget kept its font among its own choices before every widget could have one
            if p[0] == "dayclock" {
                if let Some(old) = choices.as_ref().and_then(|c| c.split(';').find(|s| s.starts_with("font="))) {
                    letters.read(old);
                }
            }
            if let Some(word) = p.get(6) {
                letters.read(&decode(word));
            }
            // a sticky note without its number is nothing
            if p[0] == "note" && choices.as_ref().and_then(|c| c.parse::<u64>().ok()).is_none() {
                continue;
            }
            let (Ok(col), Ok(row)) = (p[1].parse::<i32>(), p[2].parse::<i32>()) else { continue };
            let Some(mut w) = self.registry.create(p[0]) else { continue };
            if let Some(c) = &choices {
                w.set_config(c);
            }
            // "kind col row width height"; older layouts: "kind col row size-number"
            let (width, height) = if p.len() == 4 {
                let Ok(size) = p[3].parse::<usize>() else { continue };
                preset(w.sizes()[size.min(w.sizes().len() - 1)])
            } else {
                let (Ok(a), Ok(b)) = (p[3].parse::<f32>(), p[4].parse::<f32>()) else { continue };
                if !(a.is_finite() && b.is_finite()) {
                    continue;
                }
                let min = w.min_size();
                (a.clamp(min.0, 4000.0), b.clamp(min.1, 4000.0))
            };
            self.items.push(Placed { kind: p[0].into(), col: col.clamp(0, 200), row: row.clamp(0, 200), width, height, w, letters });
        }
    }
    /// The layout as it is saved: a line per widget.
    pub fn text(&self) -> String {
        let choices = |i: &Placed| {
            let own = Some(i.w.config()).filter(|c| !c.is_empty()).map(|c| encode(&c));
            if i.letters.is_default() {
                own.map_or(String::new(), |c| format!(" {c}"))
            } else {
                format!(" {} {}", own.unwrap_or_else(|| "-".into()), encode(&i.letters.word()))
            }
        };
        self.items.iter().map(|i| format!("{} {} {} {:.0} {:.0}{}\n", i.kind, i.col, i.row, i.width, i.height, choices(i))).collect()
    }
    pub fn save(&self) {
        let p = Self::path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, self.text());
    }
    fn dims(p: &Placed) -> (i32, i32) {
        (span(p.width), span(p.height))
    }
    fn overlaps(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }
    fn cells(p: &Placed) -> (i32, i32, i32, i32) {
        let (w, h) = Self::dims(p);
        (p.col, p.row, w, h)
    }
    /// Is this cell box inside the grid (`cols` x `rows`) and free of every widget except `skip`?
    pub(crate) fn free(&self, b: (i32, i32, i32, i32), skip: Option<usize>, cols: i32, rows: i32) -> bool {
        b.0 >= 0 && b.1 >= 0 && b.0 + b.2 <= cols && b.1 + b.3 <= rows && !self.items.iter().enumerate().any(|(i, p)| Some(i) != skip && Self::overlaps(b, Self::cells(p)))
    }
    /// First free spot for a box of `w` x `h` cells (top-right first, going down, then left).
    pub fn find_spot(&self, w: i32, h: i32, cols: i32, rows: i32) -> Option<(i32, i32)> {
        for col in 0..cols {
            for row in 0..rows {
                if self.free((col, row, w, h), None, cols, rows) {
                    return Some((col, row));
                }
            }
        }
        None
    }
    pub fn add(&mut self, kind: &str) -> bool {
        let Some(w) = self.registry.create(kind) else { return false };
        let (sw, sh) = w.sizes()[0];
        let Some((col, row)) = self.find_spot(sw as i32, sh as i32, 12, 8) else { return false };
        let (width, height) = preset(w.sizes()[0]);
        self.items.push(Placed { kind: kind.into(), col, row, width, height, w, letters: Letters::default() });
        true
    }
}

impl Desktop {
    /// Grid size (cells across, down) available in the work area.
    pub(crate) fn widget_grid(&self) -> (i32, i32) {
        let wb = self.work_bounds();
        ((((wb.w - 2.0 * MARGIN + GAP) / STEP).floor() as i32).max(1), (((wb.h - 2.0 * MARGIN + GAP) / STEP).floor() as i32).max(1))
    }
    fn widget_rect_cells(&self, b: (i32, i32, i32, i32)) -> Rect {
        let wb = self.work_bounds();
        Rect::new(wb.right() - MARGIN - (b.0 + b.2) as f32 * STEP + GAP, wb.y + MARGIN + b.1 as f32 * STEP, b.2 as f32 * STEP - GAP, b.3 as f32 * STEP - GAP)
    }
    pub fn widget_rect(&self, i: usize) -> Rect {
        let p = &self.widgets.items[i];
        let wb = self.work_bounds();
        // anchored by the top-right corner of its cell
        let right = wb.right() - MARGIN - p.col as f32 * STEP;
        Rect::new(right - p.width, wb.y + MARGIN + p.row as f32 * STEP, p.width, p.height)
    }
    /// The rectangle a widget is drawn in (following the pointer while it is moved); `None` if it does not fit.
    pub(super) fn widget_shown_rect(&self, i: usize) -> Option<Rect> {
        if i >= self.widgets.items.len() || !self.widget_fits(i) {
            return None;
        }
        let r = self.widget_rect(i);
        Some(match self.widgets.grab {
            Some(Grab::Move { i: moving, ox, oy }) if moving == i => Rect::new(self.ui.mx - ox, self.ui.my - oy, r.w, r.h),
            _ => r,
        })
    }
    /// The grid cell for a widget of this size whose top-left corner should be near (x, y): the nearest free one.
    pub(super) fn widget_cell_near(&self, x: f32, y: f32, width: f32, height: f32) -> (i32, i32) {
        let (cols, rows) = self.widget_grid();
        let wb = self.work_bounds();
        let (w, h) = (span(width), span(height));
        let col = (((wb.right() - MARGIN - (x + width)) / STEP).round() as i32).clamp(0, (cols - w).max(0));
        let row = (((y - wb.y - MARGIN) / STEP).round() as i32).clamp(0, (rows - h).max(0));
        let mut free: Vec<(i32, i32)> = (0..=(cols - w).max(0)).flat_map(|c| (0..=(rows - h).max(0)).map(move |r| (c, r))).filter(|&(c, r)| self.widgets.free((c, r, w, h), None, cols, rows)).collect();
        free.sort_by_key(|&(c, r)| (c - col).pow(2) + (r - row).pow(2));
        // a full screen: overlap rather than hide it
        free.first().copied().unwrap_or((col, row))
    }
    /// Is (x, y) on an edge that resizes widget `i`?
    pub(super) fn widget_resize_edge(&self, i: usize, x: f32, y: f32) -> bool {
        self.resize_grab_at(i, x, y).is_some()
    }
    /// Does it fit on this screen (those that do not are hidden, not lost)?
    fn widget_fits(&self, i: usize) -> bool {
        let (cols, rows) = self.widget_grid();
        let b = WidgetLayer::cells(&self.widgets.items[i]);
        b.0 + b.2 <= cols && b.1 + b.3 <= rows
    }
    /// Index of the widget under a point (only visible, fitting widgets count).
    pub fn widget_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.settings.widgets_show && !self.widgets.edit {
            return None;
        }
        (0..self.widgets.items.len()).find(|&i| self.widget_fits(i) && self.widget_rect(i).contains(x, y))
    }
    /// Use the saved layout (a clock the first time) and keep saving changes. Called by real sessions.
    pub fn load_widgets(&mut self) {
        self.widgets = WidgetLayer::load();
        self.widgets.persist = true;
    }
    pub fn widgets_save(&self) {
        if self.widgets.persist {
            self.widgets.save();
        }
    }
    pub fn add_widget(&mut self, kind: &str) -> bool {
        // a note is a widget with its own contents: make both
        if kind == "note" {
            return self.add_note_widget();
        }
        let (cols, rows) = self.widget_grid();
        let Some(w) = self.widgets.registry.create(kind) else { return false };
        let (sw, sh) = w.sizes()[0];
        let Some((col, row)) = self.widgets.find_spot(sw as i32, sh as i32, cols, rows) else {
            self.notify("No room for another widget", "Remove one or make another smaller.");
            return false;
        };
        let (width, height) = preset(w.sizes()[0]);
        self.widgets.items.push(Placed { kind: kind.into(), col, row, width, height, w, letters: Letters::default() });
        self.widgets_save();
        // a new shortcut points nowhere yet: ask where to
        if kind == "shortcut" {
            self.edit_shortcut(self.widgets.items.len() - 1, true);
        }
        true
    }
    pub fn remove_widget(&mut self, i: usize) {
        // removing a note deletes its text, so one with text asks first
        if let Some(id) = self.widgets.items.get(i).and_then(|p| p.w.note()) {
            if self.note_text(id).is_some() {
                return self.ask_delete_note(id);
            }
        }
        if i < self.widgets.items.len() {
            self.widgets.items.remove(i);
            self.widgets.grab = None;
            self.widgets_save();
        }
    }
    /// Show a widget with or without its card.
    pub fn toggle_widget_card(&mut self, i: usize) {
        let Some(p) = self.widgets.items.get_mut(i).filter(|p| p.w.card_choice()) else { return };
        let to = if p.w.bare() { "card=1" } else { "card=0" };
        p.w.set_config(to);
        self.widgets_save();
    }
    pub fn set_widget_style(&mut self, i: usize, style: usize) {
        if let Some(p) = self.widgets.items.get_mut(i) {
            p.w.set_config(&format!("style={style}"));
            self.widgets_save();
        }
    }
    pub fn set_widget_size(&mut self, i: usize, size: usize) {
        let (cols, rows) = self.widget_grid();
        let Some(p) = self.widgets.items.get(i) else { return };
        let (width, height) = preset(p.w.sizes()[size.min(p.w.sizes().len() - 1)]);
        let row = p.row;
        // a bigger widget grows leftwards from its right edge; if that is taken, try further left
        let col = (p.col..cols).find(|&col| self.widgets.free((col, row, span(width), span(height)), Some(i), cols, rows));
        match col {
            Some(col) => {
                let p = &mut self.widgets.items[i];
                (p.width, p.height, p.col) = (width, height, col);
                self.widgets_save();
            }
            None => {
                self.notify("No room", "That size does not fit here.");
            }
        }
    }
    /// Give a widget any size (its right and top edges stay). Sizes are kept within what the widget allows and the
    /// screen; if the new size would cover another widget, only the side that still fits changes.
    pub fn resize_widget(&mut self, i: usize, width: f32, height: f32) {
        if i >= self.widgets.items.len() {
            return;
        }
        let (cols, rows) = self.widget_grid();
        let wb = self.work_bounds();
        let r = self.widget_rect(i);
        let p = &self.widgets.items[i];
        let (min_w, min_h) = p.w.min_size();
        let max_w = (r.right() - wb.x - MARGIN).max(min_w);
        let max_h = (wb.bottom() - MARGIN - r.y).max(min_h);
        let snap = |v: f32| {
            let cells = ((v + GAP) / STEP).round();
            let whole = cells * STEP - GAP;
            if cells >= 1.0 && (v - whole).abs() < SNAP { whole } else { v }
        };
        let (w, h) = (snap(width).clamp(min_w, max_w), snap(height).clamp(min_h, max_h));
        let (col, row, old_w, old_h) = (p.col, p.row, p.width, p.height);
        for (w, h) in [(w, h), (w, old_h), (old_w, h)] {
            if self.widgets.free((col, row, span(w), span(h)), Some(i), cols, rows) {
                let p = &mut self.widgets.items[i];
                (p.width, p.height) = (w, h);
                return;
            }
        }
    }
    pub fn toggle_widget_edit(&mut self) {
        self.widgets.edit = !self.widgets.edit;
        self.widgets.grab = None;
        self.ctx = None;
        if self.widgets.edit {
            self.launcher_open = false;
            self.qs_open = false;
            self.calendar_open = false;
            self.power_open = false;
        } else {
            self.widgets_save();
        }
    }

    /// The normal pass: widgets sit on the wallpaper, under every window.
    pub(super) fn draw_widgets(&mut self, c: &mut Canvas, dt_ms: f32) -> bool {
        if !self.settings.widgets_show || self.widgets.edit || self.widgets.items.is_empty() {
            return false;
        }
        let blocked = self.launcher_open || self.qs_open || self.power_open || self.calendar_open || self.ctx.is_some() || self.tray_popup_open() || self.bt_ui.popup || self.drag.is_some() || self.bar_contains(self.ui.mx, self.ui.my) || self.topmost_at(self.ui.mx, self.ui.my).is_some();
        let (mx, my) = (self.ui.mx, self.ui.my);
        // the widget under the pointer shows its resize corner; dragging it (or the edges) resizes
        let hovered = if blocked { None } else { (0..self.widgets.items.len()).find(|&i| self.widget_fits(i) && self.widget_rect(i).inset(-6.0).contains(mx, my)) };
        if let Some(i) = hovered {
            if self.ui.clicked && self.widgets.grab.is_none() {
                if let Some(g) = self.resize_grab_at(i, mx, my) {
                    self.widgets.grab = Some(g);
                    self.ui.clicked = false;
                }
            }
        }
        self.update_widget_grab();
        let live = !blocked && self.widgets.grab.is_none();
        self.widgets_draw_all(c, dt_ms, live, false);
        let shown = match self.widgets.grab {
            Some(Grab::Resize { i, .. }) => Some(i),
            _ => hovered,
        };
        if let Some(i) = shown.filter(|&i| i < self.widgets.items.len()) {
            let r = self.widget_rect(i);
            c.begin_layer(r.inset(-12.0), 1.0);
            self.draw_resize_grip(c, r, self.resize_grab_at(i, mx, my).is_some() || matches!(self.widgets.grab, Some(Grab::Resize { .. })));
            c.end_layer();
        }
        self.widgets.grab.is_some()
    }
    /// The resize handle under the pointer: the bottom-left corner, the left edge or the bottom edge.
    fn resize_grab_at(&self, i: usize, x: f32, y: f32) -> Option<Grab> {
        let r = self.widget_rect(i);
        let corner = Rect::new(r.x - 6.0, r.bottom() - 20.0, 26.0, 26.0).contains(x, y);
        let left = corner || Rect::new(r.x - 5.0, r.y + 6.0, 10.0, r.h - 6.0).contains(x, y);
        let bottom = corner || Rect::new(r.x, r.bottom() - 5.0, r.w - 6.0, 10.0).contains(x, y);
        (left || bottom).then_some(Grab::Resize { i, left, bottom, ox: x - r.x, oy: y - r.bottom() })
    }
    /// The corner mark that shows a widget can be resized.
    fn draw_resize_grip(&self, c: &mut Canvas, r: Rect, hot: bool) {
        let t = &self.tokens;
        let col = if hot { t.accent } else { t.wash(190) };
        let (x, y) = (r.x + 6.0, r.bottom() - 6.0);
        for k in [6.0, 11.0] {
            c.line(x, y - k, x + k, y, 2.0, col);
        }
    }
    /// Follow a move or resize; releasing the button ends it.
    fn update_widget_grab(&mut self) {
        let Some(g) = self.widgets.grab else { return };
        let (mx, my) = (self.ui.mx, self.ui.my);
        let (cols, rows) = self.widget_grid();
        let wb = self.work_bounds();
        match g {
            Grab::Resize { i, left, bottom, ox, oy } if i < self.widgets.items.len() => {
                let r = self.widget_rect(i);
                let w = if left { r.right() - (mx - ox) } else { r.w };
                let h = if bottom { (my - oy) - r.y } else { r.h };
                self.resize_widget(i, w, h);
            }
            Grab::Move { i, ox, oy } if i < self.widgets.items.len() && !self.ui.down => {
                let p = &self.widgets.items[i];
                let (w, h) = WidgetLayer::dims(p);
                let col = ((wb.right() - MARGIN - (mx - ox + p.width)) / STEP).round() as i32;
                let row = (((my - oy) - wb.y - MARGIN) / STEP).round() as i32;
                if self.widgets.free((col, row, w, h), Some(i), cols, rows) {
                    let p = &mut self.widgets.items[i];
                    (p.col, p.row) = (col, row);
                }
            }
            _ => {}
        }
        if !self.ui.down {
            self.widgets.grab = None;
            self.widgets_save();
        }
    }
    fn widgets_draw_all(&mut self, c: &mut Canvas, dt_ms: f32, live: bool, editing: bool) {
        // widgets wholly behind solid windows are neither drawn nor updated (not while editing: all are shown then)
        let solid = if editing { vec![] } else { self.opaque_rects() };
        let seen: Vec<bool> = (0..self.widgets.items.len()).map(|i| self.widget_fits(i) && !occlusion::covered(self.widget_rect(i), &solid)).collect();
        self.widgets.shown = seen.iter().filter(|s| **s).count();
        // statistics once a second, only when a visible widget wants them
        self.widgets.stats_ms += dt_ms;
        let wants = self.widgets.items.iter().zip(&seen).any(|(p, seen)| *seen && p.w.wants_stats());
        // the player and the sound are only followed while something visible shows them
        self.media_wanted = (self.widgets.items.iter().zip(&seen).any(|(p, seen)| *seen && p.w.wants_player()), self.widgets.items.iter().zip(&seen).any(|(p, seen)| *seen && p.w.wants_sound()));
        if wants && (self.widgets.stats_ms >= 1000.0 || self.widgets.sampled.is_none_or(|t| t.elapsed().as_millis() >= 1000)) {
            self.widgets.stats_ms = 0.0;
            self.widgets.sampled = Some(std::time::Instant::now());
            self.widgets.stats.sample();
        }
        let t = self.tokens.clone();
        let mut action = None;
        let rects: Vec<(bool, Rect)> = (0..self.widgets.items.len()).map(|i| (seen[i], self.widget_rect(i))).collect();
        let grab = self.widgets.grab;
        let mut items = std::mem::take(&mut self.widgets.items);
        let mut notes = vec![];
        let mut shortcuts_at = vec![];
        for (i, p) in items.iter_mut().enumerate() {
            let (fits, mut r) = rects[i];
            if !fits {
                continue;
            }
            if let Some(id) = p.w.note() {
                notes.push(id);
                continue;
            }
            if let Some(Grab::Move { i: di, ox, oy }) = grab {
                if di == i {
                    r = Rect::new(self.ui.mx - ox, self.ui.my - oy, r.w, r.h);
                }
            }
            // its own layer: the GPU renderer shows only what is drawn into layers
            c.begin_layer(r.inset(-34.0), 1.0);
            if !p.w.bare() {
                c.soft_shadow(r, 18.0, 18.0, 0.5);
                c.glass(r, t.rad(18.0), &t);
            }
            let content = r.inset(14.0);
            let cx = WidgetCtx {
                t: &self.tokens,
                now: Local::now(),
                h24: self.settings.clock_24h,
                sys: &self.sys,
                history: &self.history,
                stats: &self.widgets.stats,
                player: self.player.as_ref(),
                levels: &self.levels,
                mouse: if live && !editing { (self.ui.mx, self.ui.my) } else { (-1000.0, -1000.0) },
                clicked: live && !editing && self.ui.clicked,
            };
            let size = p.size_index();
            c.push_clip(r.inset(1.0));
            let (font, scale, bold) = lettering(&self.settings, &p.letters);
            c.begin_lettering(font, scale, bold);
            if let Some(a) = p.w.draw(c, content, size, &cx) {
                action = Some(a);
            }
            c.end_lettering();
            c.pop_clip();
            if editing {
                c.stroke_rrect(r.inset(0.5), t.rad(18.0), 2.0, t.accent);
            }
            c.end_layer();
            if p.w.shortcut().is_some() {
                shortcuts_at.push((i, r));
            }
        }
        self.widgets.items = items;
        for id in notes {
            let letters = self.widgets.items.iter().find(|p| p.w.note() == Some(id)).map(|p| p.letters.clone()).unwrap_or_default();
            let (font, scale, bold) = lettering(&self.settings, &letters);
            c.begin_lettering(font, scale, bold);
            self.draw_note(c, id);
            c.end_lettering();
        }
        for (i, r) in shortcuts_at {
            c.begin_layer(r.inset(-8.0), 1.0);
            self.draw_shortcut(c, i, r, live && !editing);
            c.end_layer();
        }
        if let Some(a) = action {
            self.widget_action(a);
        }
    }
    fn widget_action(&mut self, a: WidgetAction) {
        match a {
            WidgetAction::OpenCalendar => self.toggle_calendar(),
            WidgetAction::OpenPage(p) => self.open_settings_page(p),
            WidgetAction::OpenApp(k) => self.open_app(k),
            WidgetAction::Launch(argv) => self.events.push(ShellEvent::Launch { argv }),
            WidgetAction::Media(cmd) => self.media_command(cmd),
        }
    }

    /// Edit mode: widgets over a dimmed desktop with remove / size handles, drag to move or resize, and the gallery.
    pub(super) fn draw_widget_editor(&mut self, c: &mut Canvas, dt_ms: f32) -> bool {
        if !self.widgets.edit {
            return false;
        }
        let t = self.tokens.clone();
        let wb = self.work_bounds();
        let screen = Rect::new(0.0, 0.0, self.w, self.h);
        c.begin_layer(screen, 1.0);
        c.fill_rrect(wb, 0.0, [0, 0, 0, 90]);
        let (cols, rows) = self.widget_grid();
        // grid guides
        for col in 0..cols {
            for row in 0..rows {
                let r = self.widget_rect_cells((col, row, 1, 1));
                c.stroke_rrect(r.inset(0.5), 10.0, 1.0, [255, 255, 255, 22]);
            }
        }
        // snap target while moving
        if let Some(Grab::Move { i, ox, oy }) = self.widgets.grab {
            if let Some(p) = self.widgets.items.get(i) {
                let (w, h) = WidgetLayer::dims(p);
                let col = ((wb.right() - MARGIN - (self.ui.mx - ox + p.width)) / STEP).round() as i32;
                let row = (((self.ui.my - oy) - wb.y - MARGIN) / STEP).round() as i32;
                let ok = self.widgets.free((col, row, w, h), Some(i), cols, rows);
                let right = wb.right() - MARGIN - col as f32 * STEP;
                let r = Rect::new(right - p.width, wb.y + MARGIN + row as f32 * STEP, p.width, p.height);
                c.fill_rrect(r, 18.0, if ok { [255, 255, 255, 40] } else { [255, 80, 80, 50] });
            }
        }
        c.end_layer();
        // presses on the handles and widgets (an open menu has the pointer to itself)
        let (mx, my) = (self.ui.mx, self.ui.my);
        let menu = self.ctx.is_some();
        let gallery = self.widget_gallery_rect();
        let mut remove = None;
        let mut next_size = None;
        if self.ui.clicked && !menu && self.note_confirm_click(mx, my) {
            self.ui.clicked = false;
        }
        if self.ui.clicked && !menu && self.widgets.grab.is_none() && !gallery.contains(mx, my) {
            for i in 0..self.widgets.items.len() {
                if !self.widget_fits(i) {
                    continue;
                }
                let r = self.widget_rect(i);
                let (x_btn, s_btn) = Self::widget_buttons(r);
                if x_btn.contains(mx, my) {
                    remove = Some(i);
                } else if s_btn.contains(mx, my) && self.widgets.items[i].w.sizes().len() > 1 {
                    let k = self.widgets.items[i].w.sizes().len();
                    next_size = Some((i, (self.widgets.items[i].size_index() + 1) % k));
                } else if let Some(g) = self.resize_grab_at(i, mx, my) {
                    self.widgets.grab = Some(g);
                } else if r.contains(mx, my) {
                    self.widgets.grab = Some(Grab::Move { i, ox: mx - r.x, oy: my - r.y });
                } else {
                    continue;
                }
                self.ui.clicked = false;
                break;
            }
        }
        if let Some((i, s)) = next_size {
            self.set_widget_size(i, s);
        }
        if let Some(i) = remove {
            self.remove_widget(i);
        }
        self.update_widget_grab();
        self.widgets_draw_all(c, dt_ms, false, true);
        c.begin_layer(screen, 1.0);
        for i in 0..self.widgets.items.len() {
            if !self.widget_fits(i) {
                continue;
            }
            let mut r = self.widget_rect(i);
            if let Some(Grab::Move { i: di, ox, oy }) = self.widgets.grab {
                if di == i {
                    r = Rect::new(mx - ox, my - oy, r.w, r.h);
                }
            }
            let (x_btn, s_btn) = Self::widget_buttons(r);
            let multi = self.widgets.items[i].w.sizes().len() > 1;
            for (b, glyph) in [(x_btn, 'x'), (s_btn, 's')] {
                if glyph == 's' && !multi {
                    continue;
                }
                let hov = b.contains(mx, my) && !menu;
                c.fill_circle(b.x + 12.0, b.y + 12.0, 12.0, if hov { t.accent } else { [20, 22, 30, 200] });
                let col = [255, 255, 255, 255];
                if glyph == 'x' {
                    c.line(b.x + 8.0, b.y + 8.0, b.x + 16.0, b.y + 16.0, 1.8, col);
                    c.line(b.x + 16.0, b.y + 8.0, b.x + 8.0, b.y + 16.0, 1.8, col);
                } else {
                    c.line(b.x + 8.0, b.y + 16.0, b.x + 16.0, b.y + 8.0, 1.8, col);
                    c.polyline(&[(b.x + 11.0, b.y + 8.0), (b.x + 16.0, b.y + 8.0), (b.x + 16.0, b.y + 13.0)], 1.8, col);
                }
            }
            let hot = self.resize_grab_at(i, mx, my).is_some() && !menu;
            self.draw_resize_grip(c, r, hot);
            if matches!(self.widgets.grab, Some(Grab::Resize { i: gi, .. }) if gi == i) {
                let text = format!("{:.0} × {:.0}", r.w, r.h);
                let tw = c.text_width(&text, 12.0, true);
                let tag = Rect::new(r.x + (r.w - tw) / 2.0 - 10.0, r.y + r.h / 2.0 - 13.0, tw + 20.0, 26.0);
                c.fill_rrect(tag, 13.0, [20, 22, 30, 225]);
                c.text(tag.x + 10.0, tag.y + 17.5, &text, 12.0, true, [255, 255, 255, 255]);
            }
        }
        self.draw_widget_gallery(c);
        c.end_layer();
        true
    }
    /// The remove and next-size buttons at a widget's top-right corner.
    fn widget_buttons(r: Rect) -> (Rect, Rect) {
        (Rect::new(r.right() - 30.0, r.y + 6.0, 24.0, 24.0), Rect::new(r.right() - 58.0, r.y + 6.0, 24.0, 24.0))
    }
    pub fn widget_gallery_rect(&self) -> Rect {
        let wb = self.work_bounds();
        let h = (56.0 + self.widgets.registry.kinds().len() as f32 * 64.0 + 82.0).min(wb.h - 20.0);
        Rect::new(wb.x + 14.0, wb.y + (wb.h - h) / 2.0, 320.0, h)
    }

    fn draw_widget_gallery(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let kinds = self.widgets.registry.kinds();
        let r = self.widget_gallery_rect();
        // short screens get shorter rows rather than ones outside the card
        let row_h = ((r.h - 138.0) / kinds.len().max(1) as f32).clamp(36.0, 64.0);
        c.soft_shadow(r, 22.0, 22.0, 0.7);
        c.glass(r, t.rad(22.0), &t);
        c.text(r.x + 20.0, r.y + 36.0, "Widgets", 18.0, true, t.text);
        let mut y = r.y + 52.0;
        for (k, kind) in kinds.iter().enumerate() {
            let Some(w) = self.widgets.registry.create(kind) else { continue };
            let row = Rect::new(r.x + 12.0, y, r.w - 24.0, row_h - 6.0);
            c.fill_rrect(row, 12.0, t.wash(14));
            let tall = row_h >= 54.0;
            c.text(row.x + 14.0, if tall { row.y + 24.0 } else { row.y + row.h / 2.0 + 5.0 }, w.title(), 14.0, true, t.text);
            let about = c.ellipsize(w.about(), 12.0, false, row.w - if w.card_choice() { 184.0 } else { 100.0 });
            if tall {
                c.text(row.x + 14.0, row.y + 43.0, &about, 12.0, false, t.text_dim);
            }
            let bh = (row.h - 6.0).min(30.0);
            let add = Rect::new(row.right() - 70.0, row.y + (row.h - bh) / 2.0, 58.0, bh);
            self.reg_crop(&format!("gallery add:{kind}"), add);
            if self.ui.button(c, &t, 9500 + k as u32, add, "Add", false) {
                self.add_widget(kind);
            }
            if w.card_choice() {
                let bare = Rect::new(add.x - 84.0, add.y, 78.0, bh);
                self.reg_crop(&format!("gallery bare:{kind}"), bare);
                if self.ui.button(c, &t, 9550 + k as u32, bare, "No card", false) && self.add_widget(kind) {
                    self.toggle_widget_card(self.widgets.items.len() - 1);
                }
            }
            y += row_h;
        }
        c.text(r.x + 20.0, r.bottom() - 66.0, "Drag to move; drag a left or bottom edge to resize", 11.5, false, t.text_dim);
        let done = Rect::new(r.x + 20.0, r.bottom() - 52.0, r.w - 40.0, 36.0);
        if self.ui.button(c, &t, 9599, done, "Done", true) {
            self.toggle_widget_edit();
        }
    }
}

// ---------------------------------------------------------------------- built-in widgets
fn pad2(n: u32) -> String {
    format!("{n:02}")
}
pub(super) fn time_text(now: DateTime<Local>, h24: bool) -> String {
    if h24 {
        format!("{}:{}", pad2(now.hour()), pad2(now.minute()))
    } else {
        let h = now.hour() % 12;
        format!("{}:{}", if h == 0 { 12 } else { h }, pad2(now.minute()))
    }
}
fn date_text(now: DateTime<Local>) -> String {
    let wd = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][now.weekday().num_days_from_monday() as usize];
    let mo = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][now.month0() as usize];
    format!("{wd}, {mo} {}", now.day())
}

/// A sticky note's place on the desktop. The desktop draws its contents (notes.rs).
pub struct NoteWidget {
    pub id: u64,
}
impl Widget for NoteWidget {
    fn kind(&self) -> &'static str {
        "note"
    }
    fn title(&self) -> &'static str {
        "Sticky note"
    }
    fn about(&self) -> &'static str {
        "Markdown, check boxes and colours"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(3, 3), (2, 2), (4, 3), (4, 4)]
    }
    fn min_size(&self) -> (f32, f32) {
        (188.0, 138.0)
    }
    fn note(&self) -> Option<u64> {
        Some(self.id)
    }
    fn config(&self) -> String {
        self.id.to_string()
    }
    fn set_config(&mut self, c: &str) {
        self.id = c.parse().unwrap_or(0);
    }
    fn draw(&mut self, _c: &mut Canvas, _r: Rect, _size: usize, _cx: &WidgetCtx) -> Option<WidgetAction> {
        None
    }
}

/// A large time with the day under it, in a font of your choice, with or without a card.
pub struct DayClockWidget {
    pub card: bool,
}
impl Widget for DayClockWidget {
    fn kind(&self) -> &'static str {
        "dayclock"
    }
    fn title(&self) -> &'static str {
        "Time and day"
    }
    fn about(&self) -> &'static str {
        "Large digits and the date, in any font"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(4, 2), (3, 2), (6, 3), (8, 3)]
    }
    fn min_size(&self) -> (f32, f32) {
        (188.0, 100.0)
    }
    fn config(&self) -> String {
        format!("card={}", u8::from(self.card))
    }
    fn set_config(&mut self, c: &str) {
        for part in c.split(';') {
            if let Some(("card", v)) = part.split_once('=') {
                self.card = v != "0";
            }
        }
    }
    fn bare(&self) -> bool {
        !self.card
    }
    fn card_choice(&self) -> bool {
        true
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, _size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let face = glass_ui::canvas::Face::Medium;
        let k = c.lettering_scale();
        let time = time_text(cx.now, cx.h24);
        let day = date_text(cx.now);
        // the time takes most of the height, and never more than the width allows (a larger text size cannot make it
        // taller than its box; a smaller one shrinks it)
        let mut size = r.h * 0.66 * k.min(1.0) / k;
        let wide = c.text_width_face(&time, size, face);
        if wide > r.w {
            size *= r.w / wide;
        }
        let mut small = (size * 0.24).clamp(13.0, 40.0);
        let day_wide = c.text_width_face(&day, small, face);
        if day_wide > r.w {
            small *= r.w / day_wide;
        }
        // `k` times these is what is seen
        let block = (size * 0.78 + small * 1.5) * k;
        let top = r.y + (r.h - block) / 2.0;
        let (ink, dim) = if self.card { (cx.t.text, cx.t.text_dim) } else { ([255, 255, 255, 250], [255, 255, 255, 225]) };
        for (text, s, base, col) in [(&time, size, top + size * k * 0.76, ink), (&day, small, top + block - small * k * 0.22, dim)] {
            let x = r.x + (r.w - c.text_width_face(text, s, face)) / 2.0;
            if !self.card {
                // a soft dark edge keeps it readable on any picture
                for (dx, dy, a) in [(0.0, 1.5, 120u8), (1.5, 2.5, 60), (-1.5, 2.5, 60), (0.0, 4.0, 35)] {
                    c.text_face(x + dx, base + dy, text, s, face, [0, 0, 0, a]);
                }
            }
            c.text_face(x, base, text, s, face, col);
        }
        cx.clicked_in(r).then_some(WidgetAction::OpenCalendar)
    }
}

/// What is playing, with play/pause and skip.
pub struct MediaWidget;
impl Widget for MediaWidget {
    fn kind(&self) -> &'static str {
        "media"
    }
    fn title(&self) -> &'static str {
        "Now playing"
    }
    fn about(&self) -> &'static str {
        "Controls for your music and videos"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(4, 2), (3, 2), (6, 2)]
    }
    fn min_size(&self) -> (f32, f32) {
        (210.0, 130.0)
    }
    fn wants_player(&self) -> bool {
        true
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, _size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let t = cx.t;
        let Some(p) = cx.player else {
            let a = "Nothing is playing";
            let w = c.text_width(a, 14.0, true);
            c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 - 4.0, a, 14.0, true, t.text);
            let b = c.ellipsize("Start a music or video app", 12.0, false, r.w);
            let w = c.text_width(&b, 12.0, false);
            c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 16.0, &b, 12.0, false, t.text_dim);
            return None;
        };
        // the cover beside the words, when there is room
        let side = (r.h).min(r.w * 0.4);
        let art = Rect::new(r.x, r.y + (r.h - side) / 2.0, side, side);
        let with_art = r.w >= 250.0;
        if with_art {
            c.fill_rrect(art, 10.0, t.wash(24));
            match &p.art {
                Some(pm) => {
                    let k = (art.w / pm.width() as f32).max(art.h / pm.height() as f32);
                    c.push_clip_rounded(art, 10.0);
                    c.draw_image_k(art.x + (art.w - pm.width() as f32 * k) / 2.0, art.y + (art.h - pm.height() as f32 * k) / 2.0, pm, k * c.scale(), 0.0);
                    c.pop_clip();
                }
                None => {
                    // a note
                    let (x, y, u) = (art.x + art.w / 2.0, art.y + art.h / 2.0, art.w * 0.18);
                    c.line(x + u * 0.7, y - u * 1.3, x + u * 0.7, y + u * 0.8, u * 0.22, t.text_dim);
                    c.line(x + u * 0.7, y - u * 1.3, x + u * 1.4, y - u * 0.8, u * 0.22, t.text_dim);
                    c.fill_circle(x + u * 0.15, y + u * 0.85, u * 0.6, t.text_dim);
                }
            }
        }
        let x = if with_art { art.right() + 14.0 } else { r.x };
        let w = r.right() - x;
        let title = if p.title.is_empty() { p.name.clone() } else { p.title.clone() };
        let title = c.ellipsize(&title, 15.0, true, w);
        c.text(x, r.y + 16.0, &title, 15.0, true, t.text);
        let under = if p.artist.is_empty() { p.name.clone() } else { p.artist.clone() };
        let under = c.ellipsize(&under, 12.5, false, w);
        c.text(x, r.y + 35.0, &under, 12.5, false, t.text_dim);
        if let Some(k) = p.progress() {
            let bar = Rect::new(x, r.y + 46.0, w, 4.0);
            c.fill_rrect(bar, 2.0, t.wash(40));
            c.fill_rrect(Rect::new(bar.x, bar.y, (bar.w * k).max(2.0), bar.h), 2.0, t.accent);
        }
        let mut action = None;
        let cy = r.bottom() - 20.0;
        let mid = x + w / 2.0;
        for (cmd, dx, rad, on) in [(media::Cmd::Previous, -52.0, 15.0, p.can_previous), (media::Cmd::PlayPause, 0.0, 19.0, true), (media::Cmd::Next, 52.0, 15.0, p.can_next)] {
            let b = Rect::new(mid + dx - rad, cy - rad, 2.0 * rad, 2.0 * rad);
            let hover = on && cx.hover(b);
            c.fill_circle(mid + dx, cy, rad, if cmd == media::Cmd::PlayPause { t.accent } else { t.wash(if hover { 50 } else { 22 }) });
            if hover && cmd == media::Cmd::PlayPause {
                c.stroke_rrect(b, rad, 2.0, t.text);
            }
            let ink = if cmd == media::Cmd::PlayPause { t.accent_text } else if on { t.text } else { t.wash(80) };
            let (bx, u) = (mid + dx, rad * 0.4);
            match cmd {
                media::Cmd::PlayPause if p.playing => {
                    c.fill_rrect(Rect::new(bx - u * 0.9, cy - u, u * 0.6, 2.0 * u), 1.5, ink);
                    c.fill_rrect(Rect::new(bx + u * 0.3, cy - u, u * 0.6, 2.0 * u), 1.5, ink);
                }
                media::Cmd::PlayPause => c.fill_poly(&[(bx - u * 0.7, cy - u), (bx + u, cy), (bx - u * 0.7, cy + u)], ink),
                _ => {
                    let d = if cmd == media::Cmd::Next { 1.0 } else { -1.0 };
                    c.fill_poly(&[(bx - d * u, cy - u), (bx + d * u * 0.55, cy), (bx - d * u, cy + u)], ink);
                    c.line(bx + d * u * 0.85, cy - u, bx + d * u * 0.85, cy + u, 2.2, ink);
                }
            }
            if on && cx.clicked_in(b) {
                action = Some(WidgetAction::Media(cmd));
            }
        }
        action
    }
}

/// The computer's sound, drawn.
pub struct VisualizerWidget {
    pub style: u8,
    pub card: bool,
}
const VISUALS: [&str; 4] = ["Bars", "Mirrored bars", "Wave", "Ring"];
impl Widget for VisualizerWidget {
    fn kind(&self) -> &'static str {
        "visualizer"
    }
    fn title(&self) -> &'static str {
        "Visualizer"
    }
    fn about(&self) -> &'static str {
        "Moves with the music, in four styles"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(4, 2), (3, 3), (6, 2), (8, 3)]
    }
    fn min_size(&self) -> (f32, f32) {
        (160.0, 90.0)
    }
    fn styles(&self) -> &'static [&'static str] {
        &VISUALS
    }
    fn style(&self) -> usize {
        self.style as usize
    }
    fn config(&self) -> String {
        format!("style={};card={}", self.style, u8::from(self.card))
    }
    fn set_config(&mut self, c: &str) {
        for part in c.split(';') {
            match part.split_once('=') {
                Some(("card", v)) => self.card = v != "0",
                Some(("style", v)) => self.style = v.parse::<u8>().ok().filter(|s| (*s as usize) < VISUALS.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    fn bare(&self) -> bool {
        !self.card
    }
    fn card_choice(&self) -> bool {
        true
    }
    fn wants_sound(&self) -> bool {
        true
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, _size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let l = cx.levels;
        let a = cx.t.accent;
        let hi = if self.card { cx.t.text } else { [255, 255, 255, 235] };
        // from the accent colour (low) towards white (high)
        let tone = |k: f32| -> [u8; 4] { [0, 1, 2, 3].map(|i| (a[i] as f32 + (hi[i] as f32 - a[i] as f32) * k) as u8) };
        let n = media::BANDS;
        match self.style {
            0 | 1 => {
                let step = r.w / n as f32;
                let w = (step * 0.68).max(1.5);
                for (i, v) in l.bands.iter().enumerate() {
                    let h = (v * r.h).max(2.5);
                    let x = r.x + i as f32 * step + (step - w) / 2.0;
                    let y = if self.style == 0 { r.bottom() - h } else { r.y + (r.h - h) / 2.0 };
                    c.fill_rrect(Rect::new(x, y, w, h), w / 2.0, tone(i as f32 / n as f32 * 0.7));
                }
            }
            2 => {
                let mid = r.y + r.h / 2.0;
                // quiet music still shows
                let gain = (r.h / 2.0) * (0.8 / l.wave.iter().fold(0.25f32, |m, v| m.max(v.abs())));
                let points: Vec<(f32, f32)> = l.wave.iter().enumerate().map(|(i, v)| (r.x + r.w * i as f32 / (media::WAVE - 1) as f32, mid - v * gain)).collect();
                c.polyline(&points, 6.0, [a[0], a[1], a[2], 70]);
                c.polyline(&points, 2.2, tone(0.35));
            }
            _ => {
                let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                let outer = r.w.min(r.h) / 2.0;
                let inner = outer * (0.46 + 0.08 * (l.loud * 3.0).min(1.0));
                let spokes = n * 2;
                for i in 0..spokes {
                    // mirrored so the ring closes without a seam
                    let band = if i < n { i } else { spokes - 1 - i };
                    let angle = i as f32 / spokes as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                    let (s, co) = angle.sin_cos();
                    let to = inner + 2.0 + l.bands[band] * (outer - inner - 3.0).max(0.0);
                    c.line(x + co * inner, y + s * inner, x + co * to, y + s * to, (outer * 0.045).max(1.5), tone(band as f32 / n as f32 * 0.7));
                }
            }
        }
        None
    }
}

pub struct ClockWidget;
impl Widget for ClockWidget {
    fn kind(&self) -> &'static str {
        "clock"
    }
    fn title(&self) -> &'static str {
        "Clock"
    }
    fn about(&self) -> &'static str {
        "Time and date, with an analog face"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(2, 2), (3, 2)]
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let t = cx.t;
        let mut text_x = r.x;
        let k = scale_for(r, if size == 1 { (260.0, 160.0) } else { (160.0, 160.0) });
        if size == 1 {
            // analog face on the left
            let d = r.h.min(r.w * 0.45);
            let (fx, fy) = (r.x + d / 2.0, r.y + r.h / 2.0);
            c.fill_circle(fx, fy, d / 2.0, t.wash(14));
            for k in 0..12 {
                let a = k as f32 * std::f32::consts::TAU / 12.0;
                let (s, co) = a.sin_cos();
                let (r0, r1) = (d / 2.0 - if k % 3 == 0 { 9.0 } else { 5.0 }, d / 2.0 - 2.0);
                c.line(fx + s * r0, fy - co * r0, fx + s * r1, fy - co * r1, if k % 3 == 0 { 2.0 } else { 1.0 }, t.text_dim);
            }
            let (h, m, s) = (cx.now.hour() % 12, cx.now.minute(), cx.now.second());
            let am = (m as f32 + s as f32 / 60.0) / 60.0 * std::f32::consts::TAU;
            let ah = (h as f32 + m as f32 / 60.0) / 12.0 * std::f32::consts::TAU;
            c.line(fx, fy, fx + ah.sin() * d * 0.26, fy - ah.cos() * d * 0.26, 3.5, t.text);
            c.line(fx, fy, fx + am.sin() * d * 0.38, fy - am.cos() * d * 0.38, 2.5, t.text);
            c.fill_circle(fx, fy, 3.5, t.accent);
            text_x = r.x + d + 16.0;
        }
        let time = time_text(cx.now, cx.h24);
        let (ty, avail) = (r.y + r.h / 2.0, r.right() - text_x);
        let mut fs = if size == 1 { 34.0 } else { 38.0 } * k;
        // a narrow widget gets smaller digits rather than cut ones
        let wide = c.text_width(&time, fs, true);
        if wide > avail {
            fs *= avail / wide;
        }
        let small = 13.0 * k.min(1.6);
        c.text(text_x, ty + 4.0 * k, &time, fs, true, t.text);
        let full = date_text(cx.now);
        let date = if c.text_width(&full, small, false) <= avail { full } else { cx.now.format("%a, %b %-d").to_string() };
        let date = c.ellipsize(&date, small, false, avail);
        c.text(text_x, ty + 4.0 * k + small + 9.0 * k, &date, small, false, t.text_dim);
        if !cx.h24 {
            let tw = c.text_width(&time, fs, true);
            if tw + small * 2.4 < avail {
                c.text(text_x + tw + 6.0, ty + 4.0 * k, if cx.now.hour() < 12 { "AM" } else { "PM" }, small, true, t.text_dim);
            }
        }
        cx.clicked_in(r).then_some(WidgetAction::OpenCalendar)
    }
}

pub struct CalendarWidget {
    offset: i32,
}
impl Widget for CalendarWidget {
    fn kind(&self) -> &'static str {
        "calendar"
    }
    fn title(&self) -> &'static str {
        "Calendar"
    }
    fn about(&self) -> &'static str {
        "A month at a glance"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(3, 3), (4, 3)]
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, _size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let t = cx.t;
        let today = cx.now.date_naive();
        let (y, m) = extras::month_at(today, self.offset);
        let names = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        let k = scale_for(r, (260.0, 250.0)).max(1.0);
        c.text(r.x, r.y + 14.0 * k, &format!("{} {}", names[m as usize - 1], y), 15.0 * k, true, t.text);
        let (prev, next) = (Rect::new(r.right() - 52.0, r.y - 4.0, 26.0, 26.0), Rect::new(r.right() - 26.0, r.y - 4.0, 26.0, 26.0));
        for (b, dir) in [(prev, -1), (next, 1)] {
            if cx.hover(b) {
                c.fill_rrect(b, 8.0, t.wash(28));
            }
            let (px, py) = (b.x + 13.0, b.y + 13.0);
            if dir < 0 {
                c.polyline(&[(px + 2.5, py - 5.0), (px - 2.5, py), (px + 2.5, py + 5.0)], 1.8, t.text);
            } else {
                c.polyline(&[(px - 2.5, py - 5.0), (px + 2.5, py), (px - 2.5, py + 5.0)], 1.8, t.text);
            }
            if cx.clicked_in(b) {
                self.offset += dir;
            }
        }
        let cw = r.w / 7.0;
        let top = r.y + 32.0 * k;
        for (col, d) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
            let w = c.text_width(d, 11.0 * k, true);
            c.text(r.x + col as f32 * cw + (cw - w) / 2.0, top + 8.0 * k, d, 11.0 * k, true, t.text_dim);
        }
        let grid = extras::month_grid(y, m);
        let rows = grid.len().div_ceil(7) as f32;
        let rh = (r.bottom() - top - 14.0 * k) / rows;
        let fs = 12.0 * k;
        for (cell, day) in grid.iter().enumerate() {
            let Some(day) = day else { continue };
            let (col, row) = (cell % 7, cell / 7);
            let (px, py) = (r.x + col as f32 * cw + cw / 2.0, top + 14.0 * k + row as f32 * rh + rh / 2.0);
            let is_today = (y, m, *day) == (today.year(), today.month(), today.day());
            if is_today {
                c.fill_circle(px, py, (rh / 2.0).min(cw / 2.0).min(13.0 * k), t.accent);
            }
            let s = day.to_string();
            let w = c.text_width(&s, fs, is_today);
            c.text(px - w / 2.0, py + fs / 3.0, &s, fs, is_today, if is_today { [255, 255, 255, 255] } else if col == 0 || col == 6 { t.text_dim } else { t.text });
        }
        None
    }
}

pub struct SystemWidget;
impl Widget for SystemWidget {
    fn kind(&self) -> &'static str {
        "system"
    }
    fn title(&self) -> &'static str {
        "System"
    }
    fn about(&self) -> &'static str {
        "Processor, memory, battery and sound"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(2, 2), (3, 2)]
    }
    fn wants_stats(&self) -> bool {
        true
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, _size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let t = cx.t;
        let mut act = None;
        let mut rows: Vec<(&str, f32, String, usize)> = vec![("CPU", cx.stats.cpu, format!("{:.0}%", cx.stats.cpu * 100.0), P_GENERAL), ("Memory", cx.stats.mem, format!("{:.0}%", cx.stats.mem * 100.0), P_GENERAL)];
        if let Some((p, ch)) = cx.sys.battery {
            rows.push(("Battery", p as f32 / 100.0, format!("{p}%{}", if ch { " ⚡" } else { "" }), P_POWER));
        }
        if let Some((v, muted)) = cx.sys.volume {
            rows.push(("Volume", if muted { 0.0 } else { v as f32 / 100.0 }, if muted { "Muted".into() } else { format!("{v}%") }, P_SOUND));
        }
        let rh = (r.h / rows.len() as f32).min(34.0 * 2.0);
        let k = scale_for(r, (160.0, rows.len() as f32 * 34.0)).clamp(1.0, 1.8);
        for (n, (name, frac, val, page)) in rows.iter().enumerate() {
            let y = r.y + n as f32 * rh;
            let row = Rect::new(r.x, y, r.w, rh);
            if cx.hover(row) {
                c.fill_rrect(row.inset(-4.0), 8.0, t.wash(14));
            }
            c.text(r.x, y + 13.0 * k, name, 12.0 * k, false, t.text);
            let vw = c.text_width(val, 12.0 * k, true);
            c.text(r.right() - vw, y + 13.0 * k, val, 12.0 * k, true, t.text);
            let bar = Rect::new(r.x, y + 19.0 * k, r.w, 5.0 * k);
            c.fill_rrect(bar, bar.h / 2.0, t.wash(24));
            if *frac > 0.01 {
                let col = if *name == "Battery" && *frac < 0.2 { t.danger } else { t.accent };
                c.fill_rrect(Rect::new(bar.x, bar.y, (bar.w * frac).max(bar.h), bar.h), bar.h / 2.0, col);
            }
            if cx.clicked_in(row) && *name != "CPU" && *name != "Memory" {
                act = Some(WidgetAction::OpenPage(*page));
            }
        }
        act
    }
}

pub struct NotificationsWidget;
impl Widget for NotificationsWidget {
    fn kind(&self) -> &'static str {
        "notifications"
    }
    fn title(&self) -> &'static str {
        "Notifications"
    }
    fn about(&self) -> &'static str {
        "The latest notifications"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(3, 2), (3, 3)]
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, _size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let t = cx.t;
        c.text(r.x, r.y + 12.0, "Notifications", 13.0, true, t.text);
        if cx.history.is_empty() {
            c.text(r.x, r.y + 40.0, "Nothing new", 13.0, false, t.text_dim);
            return None;
        }
        let rows = (((r.h - 24.0) / 38.0).floor() as usize).max(1);
        for (k, h) in cx.history.iter().rev().take(rows).enumerate() {
            let y = r.y + 24.0 + k as f32 * 38.0;
            c.fill_rrect(Rect::new(r.x, y + 4.0, 3.0, 26.0), 1.5, t.accent);
            let when = extras::ago(h.at);
            let ww = c.text_width(&when, 11.0, false);
            c.text(r.right() - ww, y + 14.0, &when, 11.0, false, t.text_dim);
            let title = c.ellipsize(&h.title, 13.0, true, r.w - 18.0 - ww);
            c.text(r.x + 12.0, y + 14.0, &title, 13.0, true, t.text);
            let body = c.ellipsize(&h.body, 12.0, false, r.w - 12.0);
            c.text(r.x + 12.0, y + 30.0, &body, 12.0, false, t.text_dim);
        }
        cx.clicked_in(r).then_some(WidgetAction::OpenCalendar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn layout_round_trips_and_ignores_unknown_widgets() {
        let mut l = WidgetLayer::new();
        l.parse("clock 0 0 1\ncalendar 0 2 0\nbogus 1 1 0\nclock x y z\nsystem 3 0 9\n");
        assert_eq!(l.items.len(), 3, "unknown and malformed lines are skipped");
        assert_eq!(l.items[0].size_index(), 1);
        assert_eq!(l.items[2].size_index(), 1, "old size numbers are clamped to what the widget offers");
        // free sizes are kept; absurd ones are bounded
        let mut l = WidgetLayer::new();
        l.parse("clock 0 0 251 197\ncalendar 3 0 1 NaN\nsystem 0 3 5 5\n");
        assert_eq!(l.items.len(), 2);
        assert_eq!((l.items[0].width, l.items[0].height), (251.0, 197.0));
        assert_eq!((l.items[1].width, l.items[1].height), l.items[1].w.min_size());
    }

    #[test]
    fn placement_never_overlaps_and_prefers_the_top_right() {
        let mut l = WidgetLayer::new();
        assert!(l.add("clock"));
        assert!(l.add("calendar"));
        assert!(l.add("system"));
        assert_eq!((l.items[0].col, l.items[0].row), (0, 0));
        assert_eq!((l.items[1].col, l.items[1].row), (0, 2), "the second goes below the first");
        for i in 0..l.items.len() {
            for j in i + 1..l.items.len() {
                assert!(!WidgetLayer::overlaps(WidgetLayer::cells(&l.items[i]), WidgetLayer::cells(&l.items[j])), "{i} overlaps {j}");
            }
        }
        // a full grid refuses more
        let tiny = WidgetLayer::new();
        assert!(tiny.find_spot(3, 3, 2, 2).is_none());
    }

    #[test]
    fn apps_can_register_their_own_widgets() {
        struct Mine;
        impl Widget for Mine {
            fn kind(&self) -> &'static str {
                "mine"
            }
            fn title(&self) -> &'static str {
                "Mine"
            }
            fn about(&self) -> &'static str {
                "x"
            }
            fn sizes(&self) -> &'static [(u8, u8)] {
                &[(1, 1)]
            }
            fn draw(&mut self, _: &mut Canvas, _: Rect, _: usize, _: &WidgetCtx) -> Option<WidgetAction> {
                None
            }
        }
        let mut r = Registry::builtin();
        assert!(r.create("mine").is_none());
        r.register("mine", || Box::new(Mine));
        assert!(r.create("mine").is_some() && r.kinds().contains(&"mine") && r.kinds().contains(&"clock"));
    }

    #[test]
    fn time_and_date_text() {
        let now = Local.with_ymd_and_hms(2026, 11, 24, 15, 5, 0).unwrap();
        assert_eq!(time_text(now, true), "15:05");
        assert_eq!(time_text(now, false), "3:05");
        assert_eq!(date_text(now), "Tuesday, November 24");
        let mid = Local.with_ymd_and_hms(2026, 11, 24, 0, 7, 0).unwrap();
        assert_eq!(time_text(mid, false), "12:07");
    }
}
