//! Reader: a Markdown document formatted, with contents, links, find and live reload. It never changes the file.
use glass_ui::caret::{self, Caret};
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::markdown::{self, Doc, Style};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tiny_skia::Pixmap;

pub const TOOLBAR_H: f32 = 50.0;
pub const SIDEBAR_W: f32 = 232.0;
/// Narrower windows hide the contents list.
const SIDEBAR_FROM: f32 = 640.0;
const COLUMN: f32 = 860.0;
const MARGIN: f32 = 30.0;
const MAX_FILE: u64 = 8 << 20;
const BODY: f32 = 15.0;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Prefs {
    zoom: f32,
    contents: bool,
    recent: Vec<PathBuf>,
}
impl Default for Prefs {
    fn default() -> Self {
        Prefs { zoom: 1.0, contents: true, recent: vec![] }
    }
}

struct Find {
    query: String,
    caret: Caret,
    /// Matches in the laid-out document.
    hits: Vec<Vec<Rect>>,
    current: usize,
    /// Search again and show the current match at the next draw.
    stale: bool,
}

/// Is this a file to show formatted (rather than as plain text)?
pub fn is_markdown(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "md" | "markdown" | "mdown" | "mkd" | "mkdn" | "mdwn")
        || (ext.is_empty() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().starts_with("readme")))
}

/// Where a link in the document at `base` leads.
#[derive(Debug, PartialEq)]
pub enum Target {
    /// A heading of this document.
    Anchor(String),
    /// Another Markdown document (and heading).
    Document(PathBuf, Option<String>),
    /// A web or mail address, or a file for its own application.
    Open(String),
    /// Not followed, and why.
    Refused(&'static str),
}
fn unescape(s: &str) -> String {
    glass_ui::mime::path_of(&format!("file://{s}")).to_string_lossy().into_owned()
}
pub fn resolve(base: &Path, link: &str) -> Target {
    if let Some(a) = link.strip_prefix('#') {
        return Target::Anchor(a.to_ascii_lowercase());
    }
    let lower = link.to_ascii_lowercase();
    if ["http://", "https://", "mailto:"].iter().any(|s| lower.starts_with(s)) {
        return Target::Open(link.to_string());
    }
    let local = if lower.starts_with("file://") { &link[7..] } else if link.split(['/', '#', '?']).next().is_some_and(|s| s.contains(':')) { return Target::Refused("this kind of link is not opened") } else { link };
    let (path, anchor) = match local.split_once('#') {
        Some((p, a)) => (p, Some(a.to_ascii_lowercase())),
        None => (local, None),
    };
    let path = path.split('?').next().unwrap_or(path);
    if path.is_empty() {
        return anchor.map_or(Target::Refused("empty link"), Target::Anchor);
    }
    let dir = base.parent().unwrap_or(Path::new("/"));
    let raw = PathBuf::from(unescape(path));
    // "/docs/x.md" in a README means the project's folder as often as the computer's
    let mut full = if raw.is_absolute() && !raw.exists() {
        dir.ancestors().map(|a| a.join(raw.strip_prefix("/").unwrap_or(&raw))).find(|p| p.exists()).unwrap_or(raw)
    } else {
        dir.join(raw)
    };
    if full.is_dir() {
        if let Some(readme) = std::fs::read_dir(&full).ok().and_then(|d| d.filter_map(Result::ok).map(|e| e.path()).find(|p| is_markdown(p) && p.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("readme")))) {
            full = readme;
        }
    }
    let Ok(meta) = std::fs::metadata(&full) else { return Target::Refused("the file it points to does not exist") };
    if is_markdown(&full) && meta.is_file() {
        return Target::Document(full, anchor);
    }
    // a document must not be able to start programs
    use std::os::unix::fs::PermissionsExt;
    let program = meta.is_file() && (meta.permissions().mode() & 0o111 != 0 || full.extension().is_some_and(|e| e.eq_ignore_ascii_case("desktop") || e.eq_ignore_ascii_case("appimage")));
    if program {
        return Target::Refused("it is a program; open it from Files if you trust it");
    }
    Target::Open(full.display().to_string())
}

pub struct Reader {
    pub path: Option<PathBuf>,
    source: String,
    pub error: Option<String>,
    back: Vec<(PathBuf, f32)>,
    ahead: Vec<(PathBuf, f32)>,
    doc: Option<(u64, Doc)>,
    revision: u64,
    pub scroll: f32,
    pending_anchor: Option<String>,
    find: Option<Find>,
    prefs: Prefs,
    prefs_file: Option<PathBuf>,
    tokens: Tokens,
    w: f32,
    h: f32,
    mx: f32,
    my: f32,
    /// Clickable parts as drawn.
    hits: Vec<(String, Rect)>,
    images: HashMap<PathBuf, Option<Arc<Pixmap>>>,
    stamp: Option<(SystemTime, u64)>,
    checked: Instant,
    /// Dragging the scroll bar: where it was grabbed.
    bar_grab: Option<f32>,
    pub status: Option<(String, Instant)>,
    copied: Option<(usize, Instant)>,
    side_scroll: f32,
    requests: Vec<Request>,
    page: Rect,
}

impl Reader {
    /// `prefs_file`: where text size and recent documents are kept (none: not kept).
    pub fn new(prefs_file: Option<PathBuf>) -> Reader {
        let prefs = prefs_file.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<Prefs>(&b).ok()).unwrap_or_default();
        Reader { path: None, source: String::new(), error: None, back: vec![], ahead: vec![], doc: None, revision: 0, scroll: 0.0, pending_anchor: None, find: None, prefs, prefs_file, tokens: Tokens::from_settings(&Settings::default()), w: 1000.0, h: 680.0, mx: -1.0, my: -1.0, hits: vec![], images: HashMap::new(), stamp: None, checked: Instant::now(), bar_grab: None, status: None, copied: None, side_scroll: 0.0, requests: vec![], page: Rect::default() }
    }
    fn save_prefs(&self) {
        let Some(p) = &self.prefs_file else { return };
        if let (Some(dir), Ok(bytes)) = (p.parent(), serde_json::to_vec_pretty(&self.prefs)) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }
    fn stamp_of(p: &Path) -> Option<(SystemTime, u64)> {
        std::fs::metadata(p).ok().and_then(|m| Some((m.modified().ok()?, m.len())))
    }
    fn read(p: &Path) -> Result<String, String> {
        let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("This is not a file.".into());
        }
        if meta.len() > MAX_FILE {
            return Err("This file is too large to show as a document.".into());
        }
        let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
        if bytes.contains(&0) {
            return Err("This is not a text file.".into());
        }
        let text = String::from_utf8_lossy(&bytes);
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        if is_markdown(p) {
            return Ok(text.to_string());
        }
        // other text is shown as it is: a code block fenced by more backticks than it contains
        let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(longest.max(2) + 1);
        Ok(format!("{fence}\n{text}\n{fence}\n"))
    }
    fn load(&mut self, p: &Path) {
        self.stamp = Self::stamp_of(p);
        match Self::read(p) {
            Ok(s) => {
                self.source = s;
                self.error = None;
            }
            Err(e) => {
                self.source.clear();
                self.error = Some(e);
            }
        }
        self.path = Some(p.to_path_buf());
        self.revision += 1;
        self.images.clear();
    }
    /// Show a document (forgetting the way forward).
    pub fn open(&mut self, p: &Path) {
        if let Some(old) = self.path.clone() {
            self.back.push((old, self.scroll));
        }
        self.ahead.clear();
        self.load(p);
        self.scroll = 0.0;
        self.side_scroll = 0.0;
        self.find = None;
        if self.error.is_none() {
            self.prefs.recent.retain(|r| r != p);
            self.prefs.recent.insert(0, p.to_path_buf());
            self.prefs.recent.truncate(12);
            self.save_prefs();
        }
    }
    pub fn go_back(&mut self) {
        let Some((p, s)) = self.back.pop() else { return };
        if let Some(old) = self.path.clone() {
            self.ahead.push((old, self.scroll));
        }
        self.load(&p);
        self.scroll = s;
        self.find = None;
    }
    pub fn go_forward(&mut self) {
        let Some((p, s)) = self.ahead.pop() else { return };
        if let Some(old) = self.path.clone() {
            self.back.push((old, self.scroll));
        }
        self.load(&p);
        self.scroll = s;
        self.find = None;
    }
    pub fn follow(&mut self, link: &str) {
        let base = self.path.clone().unwrap_or_default();
        match resolve(&base, link) {
            Target::Anchor(a) => self.pending_anchor = Some(a),
            Target::Document(p, a) => {
                self.open(&p);
                self.pending_anchor = a;
            }
            Target::Open(what) => self.requests.push(Request::Spawn(vec!["xdg-open".into(), what])),
            Target::Refused(why) => self.say(&format!("Not opened: {why}")),
        }
    }
    fn say(&mut self, s: &str) {
        self.status = Some((s.to_string(), Instant::now()));
    }
    /// The laid-out document (after a draw).
    pub fn document(&self) -> Option<&Doc> {
        self.doc.as_ref().map(|d| &d.1)
    }
    pub fn found(&self) -> (usize, usize) {
        self.find.as_ref().map_or((0, 0), |f| (if f.hits.is_empty() { 0 } else { f.current + 1 }, f.hits.len()))
    }
    /// Where a control was drawn: "back", "forward", "contents", "find", "smaller", "larger", "edit", "heading:N",
    /// "recent:N", "copy:N", "find-next", "find-prev", "find-close".
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().find(|h| h.0 == name).map(|h| h.1)
    }
    /// Where the page's (x, y) is on screen.
    pub fn on_screen(&self, r: Rect) -> Rect {
        let (ox, oy) = self.origin();
        Rect::new(ox + r.x, oy + r.y, r.w, r.h)
    }
    fn has_sidebar(&self) -> bool {
        self.prefs.contents && self.w >= SIDEBAR_FROM && self.doc.as_ref().is_some_and(|d| d.1.headings.len() > 1)
    }
    /// The area the document scrolls in.
    fn view(&self) -> Rect {
        let side = if self.has_sidebar() { SIDEBAR_W } else { 0.0 };
        Rect::new(side, TOOLBAR_H, self.w - side, self.h - TOOLBAR_H)
    }
    fn column(&self) -> f32 {
        (self.view().w - 2.0 * MARGIN).clamp(120.0, COLUMN * self.prefs.zoom.max(1.0))
    }
    /// Screen position of the document's top-left corner.
    fn origin(&self) -> (f32, f32) {
        let v = self.view();
        ((v.x + (v.w - self.column()) / 2.0).round(), v.y + MARGIN - self.scroll)
    }
    fn max_scroll(&self) -> f32 {
        (self.document().map_or(0.0, |d| d.height) + 2.0 * MARGIN - self.view().h).max(0.0)
    }
    fn scroll_by(&mut self, d: f32) {
        self.scroll = (self.scroll + d).clamp(0.0, self.max_scroll());
    }
    fn scrollbar(&self) -> Option<Rect> {
        let (v, max) = (self.view(), self.max_scroll());
        (max > 0.0).then(|| {
            let h = (v.h * v.h / (v.h + max)).max(30.0);
            Rect::new(v.right() - 10.0, v.y + 2.0 + (v.h - 4.0 - h) * (self.scroll / max).min(1.0), 6.0, h)
        })
    }
    fn zoom(&mut self, z: f32) {
        let at = self.scroll / self.prefs.zoom;
        self.prefs.zoom = (z * 10.0).round().clamp(7.0, 22.0) / 10.0;
        self.scroll = at * self.prefs.zoom;
        self.save_prefs();
    }
    fn open_find(&mut self) {
        let f = self.find.get_or_insert(Find { query: String::new(), caret: Caret::default(), hits: vec![], current: 0, stale: true });
        f.stale = true;
    }
    fn step_find(&mut self, back: bool) {
        let view = self.view();
        if let Some(f) = self.find.as_mut().filter(|f| !f.hits.is_empty()) {
            let n = f.hits.len();
            f.current = (f.current + if back { n - 1 } else { 1 }) % n;
            let r = f.hits[f.current][0];
            let top = r.y + MARGIN;
            if top < self.scroll + 10.0 || top + r.h > self.scroll + view.h - 10.0 {
                self.scroll = (top - view.h / 3.0).max(0.0);
            }
        }
        self.scroll_by(0.0);
    }
    fn editor(&mut self) {
        let Some(p) = self.path.clone() else { return };
        let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("glass-editor"))).filter(|e| e.exists());
        let prog = beside.map_or_else(|| "glass-editor".to_string(), |e| e.display().to_string());
        self.requests.push(Request::Spawn(vec![prog, p.display().to_string()]));
    }
    fn act(&mut self, name: &str) {
        match name {
            "back" => self.go_back(),
            "forward" => self.go_forward(),
            "contents" => {
                self.prefs.contents = !self.prefs.contents;
                self.save_prefs();
            }
            "find" => {
                if self.find.take().is_none() {
                    self.open_find();
                }
            }
            "smaller" => self.zoom(self.prefs.zoom - 0.1),
            "larger" => self.zoom(self.prefs.zoom + 0.1),
            "edit" => self.editor(),
            "find-next" => self.step_find(false),
            "find-prev" => self.step_find(true),
            "find-close" => self.find = None,
            _ => {
                if let Some(k) = name.strip_prefix("heading:").and_then(|k| k.parse::<usize>().ok()) {
                    if let Some(y) = self.document().and_then(|d| d.headings.get(k)).map(|h| h.2) {
                        self.scroll = y + MARGIN - 12.0;
                        self.scroll_by(0.0);
                    }
                } else if let Some(k) = name.strip_prefix("recent:").and_then(|k| k.parse::<usize>().ok()) {
                    if let Some(p) = self.prefs.recent.get(k).cloned() {
                        self.open(&p);
                    }
                } else if let Some(k) = name.strip_prefix("copy:").and_then(|k| k.parse::<usize>().ok()) {
                    if let Some(code) = self.document().and_then(|d| d.code.get(k)).map(|c| c.1.clone()) {
                        self.requests.push(Request::Copy(code));
                        self.copied = Some((k, Instant::now()));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ drawing
    fn layout(&mut self, c: &mut Canvas) {
        use std::hash::{Hash, Hasher};
        let t = &self.tokens;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let size = BODY * self.prefs.zoom;
        (self.revision, self.column().to_bits(), size.to_bits(), c.scale().to_bits(), c.text_scale.to_bits(), t.text, t.accent, t.dark).hash(&mut h);
        let key = h.finish();
        if self.doc.as_ref().is_some_and(|d| d.0 == key) {
            return;
        }
        let ink = if t.dark { [255, 255, 255] } else { [0, 0, 0] };
        let style = Style {
            size,
            text: t.text,
            dim: t.text_dim,
            accent: if t.dark { t.accent } else { [(t.accent[0] as u32 * 2 / 3) as u8, (t.accent[1] as u32 * 2 / 3) as u8, (t.accent[2] as u32 * 2 / 3) as u8, 255] },
            panel: [ink[0], ink[1], ink[2], 20],
            rule: [ink[0], ink[1], ink[2], 46],
            breaks: false,
        };
        let base = self.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf).unwrap_or_default();
        let (column, images) = (self.column(), &mut self.images);
        let doc = markdown::layout(c, &self.source, column, &style, &mut |url| {
            // only pictures on this computer are shown: opening a document must not contact anyone
            if url.contains("://") && !url.starts_with("file://") || url.starts_with("data:") {
                return None;
            }
            let raw = glass_ui::mime::path_of(&if url.starts_with("file://") { url.to_string() } else { format!("file://{}", url.split(['?', '#']).next().unwrap_or(url)) });
            let p = if url.starts_with("file://") || (raw.is_absolute() && raw.exists()) { raw } else { base.join(raw.strip_prefix("/").unwrap_or(&raw)) };
            if images.len() >= 200 && !images.contains_key(&p) {
                return None;
            }
            images.entry(p.clone()).or_insert_with(|| p.is_file().then(|| glass_ui::library::load(&p, 1600)).flatten().map(Arc::new)).clone()
        });
        let had_side = self.has_sidebar();
        self.doc = Some((key, doc));
        if let Some(f) = self.find.as_mut() {
            f.stale = true;
        }
        // the contents list appeared or went: the column may have a new width
        if had_side != self.has_sidebar() {
            self.layout(c);
        }
    }
    fn button(&mut self, c: &mut Canvas, name: &str, r: Rect, enabled: bool, on: bool) -> [u8; 4] {
        c.cursor_area(r, "pointer");
        let t = &self.tokens;
        let hover = enabled && r.contains(self.mx, self.my);
        if hover || on {
            c.fill_rrect(r, 9.0, t.wash(if on { 46 } else { 30 }));
        }
        if enabled {
            self.hits.push((name.to_string(), r));
        }
        if enabled { t.text } else { t.wash(80) }
    }
    fn draw_toolbar(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let y = 9.0;
        let b = |x: f32| Rect::new(x, y, 32.0, 32.0);
        for (name, x, enabled, dir) in [("back", 10.0, !self.back.is_empty(), -1.0f32), ("forward", 46.0, !self.ahead.is_empty(), 1.0)] {
            let col = self.button(c, name, b(x), enabled, false);
            let (cx, cy) = (x + 16.0, y + 16.0);
            c.line(cx - 3.0 * dir, cy - 6.0, cx + 3.0 * dir, cy, 2.0, col);
            c.line(cx + 3.0 * dir, cy, cx - 3.0 * dir, cy + 6.0, 2.0, col);
        }
        let col = self.button(c, "contents", b(88.0), true, self.has_sidebar());
        for k in 0..3 {
            let ly = y + 10.0 + k as f32 * 6.0;
            c.fill_circle(97.0, ly, 1.4, col);
            c.line(102.0, ly, 112.0, ly, 1.8, col);
        }
        // right side, from the edge inwards
        let mut x = self.w - 42.0;
        let col = self.button(c, "edit", b(x), self.path.is_some(), false);
        c.line(x + 11.0, y + 21.0, x + 21.0, y + 11.0, 3.4, col);
        c.line(x + 8.5, y + 23.5, x + 11.0, y + 21.0, 1.5, col);
        x -= 36.0;
        let col = self.button(c, "find", b(x), self.path.is_some(), self.find.is_some());
        c.stroke_rrect(Rect::new(x + 9.0, y + 9.0, 11.0, 11.0), 5.5, 1.8, col);
        c.line(x + 18.5, y + 18.5, x + 23.0, y + 23.0, 2.2, col);
        x -= 42.0;
        let col = self.button(c, "larger", b(x), true, false);
        c.text(x + 9.0, y + 22.0, "A+", 13.0, true, col);
        x -= 34.0;
        let col = self.button(c, "smaller", b(x), true, false);
        c.text(x + 9.0, y + 21.0, "A−", 11.5, true, col);
        let name = self.path.as_ref().and_then(|p| p.file_name()).map_or("Reader".to_string(), |n| n.to_string_lossy().into_owned());
        let folder = self.path.as_ref().and_then(|p| p.parent()).map(|p| p.display().to_string()).unwrap_or_default();
        let room = (x - 140.0).max(0.0);
        if room > 40.0 {
            let n = c.ellipsize(&name, 14.0, true, room);
            c.text(132.0, if folder.is_empty() { 31.0 } else { 23.0 }, &n, 14.0, true, t.text);
            let f = c.ellipsize(&folder, 11.0, false, room);
            c.text(132.0, 39.0, &f, 11.0, false, t.text_dim);
        }
        c.fill_rrect(Rect::new(0.0, TOOLBAR_H - 1.0, self.w, 1.0), 0.0, t.wash(30));
    }
    fn draw_sidebar(&mut self, c: &mut Canvas) {
        if !self.has_sidebar() {
            return;
        }
        let t = self.tokens.clone();
        let area = Rect::new(0.0, TOOLBAR_H, SIDEBAR_W, self.h - TOOLBAR_H);
        let headings: Vec<(u8, String, f32)> = self.document().map(|d| d.headings.clone()).unwrap_or_default();
        // the section being read
        let current = headings.iter().rposition(|h| h.2 + MARGIN <= self.scroll + 40.0).unwrap_or(0);
        let row = 28.0;
        self.side_scroll = self.side_scroll.clamp(0.0, (headings.len() as f32 * row + 44.0 - area.h).max(0.0));
        c.push_clip(area);
        c.text(18.0, area.y + 26.0 - self.side_scroll, "Contents", 12.0, true, t.text_dim);
        let top_level = headings.iter().map(|h| h.0).min().unwrap_or(1);
        for (k, (level, text, _)) in headings.iter().enumerate() {
            let r = Rect::new(8.0, area.y + 38.0 + k as f32 * row - self.side_scroll, SIDEBAR_W - 16.0, row - 2.0);
            if r.bottom() < area.y || r.y > area.bottom() {
                continue;
            }
            if k == current || r.contains(self.mx, self.my) {
                c.fill_rrect(r, 7.0, t.wash(if k == current { 34 } else { 22 }));
            }
            let indent = 10.0 + 12.0 * (level - top_level).min(4) as f32;
            let label = c.ellipsize(text, 13.0, k == current, r.w - indent - 6.0);
            c.text(r.x + indent, r.y + 18.0, &label, 13.0, k == current, if k == current || *level == top_level { t.text } else { t.text_dim });
            let hit = Rect::new(r.x, r.y.max(area.y), r.w, r.h.min(area.bottom() - r.y));
            self.hits.push((format!("heading:{k}"), hit));
        }
        c.pop_clip();
        c.fill_rrect(Rect::new(SIDEBAR_W - 1.0, area.y, 1.0, area.h), 0.0, t.wash(30));
    }
    fn draw_welcome(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let x = ((self.w - 520.0) / 2.0).max(24.0);
        let w = (self.w - 2.0 * x).max(100.0);
        c.text(x, TOOLBAR_H + 60.0, "Reader", 26.0, true, t.text);
        c.text(x, TOOLBAR_H + 90.0, "Open a Markdown or README file from Files to read it here.", 14.0, false, t.text_dim);
        let recent: Vec<PathBuf> = self.prefs.recent.clone();
        if !recent.is_empty() {
            c.text(x, TOOLBAR_H + 132.0, "Recently read", 12.0, true, t.text_dim);
        }
        for (k, p) in recent.iter().enumerate() {
            let r = Rect::new(x - 8.0, TOOLBAR_H + 144.0 + k as f32 * 40.0, w + 16.0, 38.0);
            if r.bottom() > self.h {
                break;
            }
            self.button(c, &format!("recent:{k}"), r, true, false);
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let n = c.ellipsize(&name, 14.0, true, w);
            c.text(x, r.y + 17.0, &n, 14.0, true, t.text);
            let d = c.ellipsize(&p.parent().map(|d| d.display().to_string()).unwrap_or_default(), 11.0, false, w);
            c.text(x, r.y + 32.0, &d, 11.0, false, t.text_dim);
        }
    }
    fn draw_find(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let Some(f) = &self.find else { return };
        let (query, n, k) = (f.query.clone(), f.hits.len(), f.current);
        let w = 340.0f32.min(self.w - 20.0);
        let r = Rect::new(self.w - w - 18.0, TOOLBAR_H + 8.0, w, 40.0);
        c.soft_shadow(r, 12.0, 14.0, 0.5);
        c.fill_rrect(r, 12.0, [t.opaque_surface[0], t.opaque_surface[1], t.opaque_surface[2], 255]);
        c.stroke_rrect(r.inset(0.5), 12.0, 1.0, t.wash(60));
        let words = Rect::new(r.x + 14.0, r.y + 5.0, (r.w - 186.0).max(20.0), 30.0);
        self.hits.push(("find-box".into(), words));
        if let Some(f) = self.find.as_mut() {
            f.caret.draw(c, words, &query, &caret::Style::new(&t, 13.5, "Find in document"), true);
        }
        let count = if query.is_empty() { String::new() } else if n == 0 { "none".into() } else { format!("{} of {n}", k + 1) };
        let cw = c.text_width(&count, 12.0, false);
        c.text(r.right() - 112.0 - cw, r.y + 25.0, &count, 12.0, false, t.text_dim);
        for (name, x) in [("find-prev", r.right() - 102.0), ("find-next", r.right() - 70.0), ("find-close", r.right() - 36.0)] {
            let b = Rect::new(x, r.y + 5.0, 30.0, 30.0);
            let col = self.button(c, name, b, true, false);
            let (cx, cy) = (b.x + 15.0, b.y + 15.0);
            match name {
                "find-close" => {
                    c.line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, 1.7, col);
                    c.line(cx + 4.5, cy - 4.5, cx - 4.5, cy + 4.5, 1.7, col);
                }
                _ => {
                    let d = if name == "find-prev" { -1.0 } else { 1.0 };
                    c.line(cx - 5.0, cy - 2.5 * d, cx, cy + 2.5 * d, 1.8, col);
                    c.line(cx, cy + 2.5 * d, cx + 5.0, cy - 2.5 * d, 1.8, col);
                }
            }
        }
    }
    fn draw_page(&mut self, c: &mut Canvas) {
        self.layout(c);
        let view = self.view();
        let anchor = self.pending_anchor.take();
        if let Some(a) = anchor {
            let want = markdown::anchor(&a);
            match self.document().and_then(|d| d.anchors.iter().find(|h| h.0 == a || h.0 == want).map(|h| h.1)) {
                Some(y) => self.scroll = y + MARGIN - 12.0,
                None => self.say("That heading is not in this document"),
            }
        }
        // search again after a new layout or query, and show the match
        if self.find.as_ref().is_some_and(|f| f.stale) {
            let query = self.find.as_ref().map(|f| f.query.clone()).unwrap_or_default();
            let hits = self.document().map(|d| d.find(c, &query)).unwrap_or_default();
            let scroll = self.scroll;
            if let Some(f) = self.find.as_mut() {
                f.stale = false;
                // the first match at or below what is on screen
                f.current = hits.iter().position(|h| h[0].y + MARGIN >= scroll).unwrap_or(0);
                f.hits = hits;
                if let Some(r) = f.hits.get(f.current).map(|h| h[0]) {
                    if r.y + MARGIN < scroll || r.y + MARGIN + r.h > scroll + view.h {
                        self.scroll = (r.y + MARGIN - view.h / 3.0).max(0.0);
                    }
                }
            }
        }
        self.scroll_by(0.0);
        let (ox, oy) = self.origin();
        self.page = view;
        c.push_clip(view);
        if let Some(f) = &self.find {
            for (k, hit) in f.hits.iter().enumerate() {
                for r in hit {
                    if oy + r.bottom() < view.y || oy + r.y > view.bottom() {
                        continue;
                    }
                    let a = self.tokens.accent;
                    c.fill_rrect(Rect::new(ox + r.x - 1.0, oy + r.y, r.w + 2.0, r.h), 3.0, if k == f.current { [255, 170, 30, 190] } else { [a[0], a[1], a[2], 80] });
                }
            }
        }
        let t = self.tokens.clone();
        let mut copy = vec![];
        if let Some((_, doc)) = &self.doc {
            doc.draw(c, ox, oy, view);
            for (k, (r, _)) in doc.code.iter().enumerate() {
                let r = Rect::new(ox + r.x, oy + r.y, r.w, r.h);
                if view.contains(self.mx, self.my) && r.contains(self.mx, self.my) {
                    // stays at the top of a long block while it is scrolled
                    let y = r.y.max(view.y) + 6.0;
                    if y + 24.0 <= r.bottom() {
                        copy.push((k, Rect::new(r.right() - 66.0, y, 60.0, 24.0)));
                    }
                }
            }
        }
        for (k, b) in copy {
            let done = self.copied.is_some_and(|(i, at)| i == k && at.elapsed() < Duration::from_millis(1500));
            c.fill_rrect(b, 7.0, [t.opaque_surface[0], t.opaque_surface[1], t.opaque_surface[2], 240]);
            self.button(c, &format!("copy:{k}"), b, true, false);
            let label = if done { "Copied" } else { "Copy" };
            let w = c.text_width(label, 12.0, true);
            c.text(b.x + (b.w - w) / 2.0, b.y + 16.5, label, 12.0, true, t.text);
        }
        c.pop_clip();
        if let Some(b) = self.scrollbar() {
            let hot = self.bar_grab.is_some() || Rect::new(b.x - 6.0, view.y, 18.0, view.h).contains(self.mx, self.my);
            c.fill_rrect(b, 3.0, t.wash(if hot { 130 } else { 70 }));
        }
    }
    fn link_under_pointer(&self) -> Option<String> {
        if !self.page.contains(self.mx, self.my) {
            return None;
        }
        let (ox, oy) = self.origin();
        self.document()?.link_at(self.mx - ox, self.my - oy).map(str::to_string)
    }
}

impl Program for Reader {
    /// A document dropped on the reader is shown.
    fn dropped(&mut self, paths: Vec<std::path::PathBuf>) {
        if let Some(p) = paths.iter().find(|p| p.is_file()) {
            self.open(p);
        }
    }
    fn app_id(&self) -> &'static str {
        "glass-reader"
    }
    fn title(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name()).map_or("Reader".into(), |n| format!("{} — Reader", n.to_string_lossy()))
    }
    fn initial_size(&self) -> (f32, f32) {
        (1060.0, 720.0)
    }
    fn theme(&mut self, s: &Settings) {
        self.tokens = Tokens::from_settings(s);
    }
    fn render(&mut self, c: &mut Canvas) {
        let (w, h) = c.logical_size();
        (self.w, self.h) = (w, h);
        let t = self.tokens.clone();
        c.clear();
        let s = t.opaque_surface;
        // reading wants a calm background: nearly solid, with a hint of the glass behind
        let paper = if t.high_contrast { if t.dark { [0, 0, 0, 255] } else { [255, 255, 255, 255] } } else if t.opaque { s } else { [s[0], s[1], s[2], 205] };
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, paper);
        self.hits.clear();
        self.page = Rect::default();
        if self.path.is_none() {
            self.draw_welcome(c);
        } else if let Some(e) = self.error.clone() {
            let msg = c.ellipsize(&e, 15.0, false, w - 48.0);
            let mw = c.text_width(&msg, 15.0, false);
            c.text((w - mw) / 2.0, h / 2.0, &msg, 15.0, false, t.text_dim);
        } else {
            self.draw_page(c);
            self.draw_sidebar(c);
        }
        self.draw_toolbar(c);
        self.draw_find(c);
        // a note about the last action, else where a link goes
        let status = self.status.as_ref().filter(|s| s.1.elapsed() < Duration::from_secs(4)).map(|s| s.0.clone()).or_else(|| self.link_under_pointer());
        if let Some(s) = status {
            let s = c.ellipsize(&s, 12.0, false, w - 60.0);
            let sw = c.text_width(&s, 12.0, false);
            let r = Rect::new(self.view().x + 10.0, h - 34.0, sw + 20.0, 24.0);
            c.fill_rrect(r, 8.0, [t.opaque_surface[0], t.opaque_surface[1], t.opaque_surface[2], 244]);
            c.stroke_rrect(r.inset(0.5), 8.0, 1.0, t.wash(50));
            c.text(r.x + 10.0, r.y + 16.5, &s, 12.0, false, t.text);
        }
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        (self.mx, self.my) = (x, y);
        if let Some(f) = self.find.as_mut() {
            f.caret.drag(&f.query, x);
        }
        if let Some(grab) = self.bar_grab {
            if let (Some(b), v) = (self.scrollbar(), self.view()) {
                let travel = (v.h - 4.0 - b.h).max(1.0);
                self.scroll = ((y - grab - v.y - 2.0) / travel * self.max_scroll()).clamp(0.0, self.max_scroll());
            }
        }
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        (self.mx, self.my) = (x, y);
        match button {
            Button::Back => return self.go_back(),
            Button::Forward => return self.go_forward(),
            Button::Left => {}
            _ => return,
        }
        // the find box lies over the page: its controls come first
        if let Some(name) = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone()) {
            if name == "find-box" {
                if let Some(f) = self.find.as_mut() {
                    f.caret.press(&f.query, x, mods.shift);
                }
                return;
            }
            return self.act(&name);
        }
        if let Some(b) = self.scrollbar() {
            let v = self.view();
            if Rect::new(b.x - 6.0, v.y, 18.0, v.h).contains(x, y) {
                if y < b.y {
                    self.scroll_by(-v.h * 0.9);
                } else if y > b.bottom() {
                    self.scroll_by(v.h * 0.9);
                } else {
                    self.bar_grab = Some(y - b.y);
                }
                return;
            }
        }
        if let Some(link) = self.link_under_pointer() {
            self.follow(&link);
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {
        if let Some(f) = self.find.as_mut() {
            f.caret.release();
        }
        self.bar_grab = None;
    }
    fn wheel(&mut self, lines: f32, _sideways: f32, mods: Mods) {
        if mods.ctrl {
            return self.zoom(self.prefs.zoom - lines.signum() * 0.1);
        }
        if self.has_sidebar() && self.mx < SIDEBAR_W {
            self.side_scroll = (self.side_scroll + lines * 40.0).max(0.0);
        } else {
            self.scroll_by(lines * 48.0);
        }
    }
    fn key(&mut self, key: Key, m: Mods) {
        let page = (self.view().h - 50.0).max(60.0);
        // the keys of the find box while it is open
        let editing = match key {
            Key::Left | Key::Right => !m.alt,
            Key::Home | Key::End | Key::Delete => !m.ctrl && !m.alt,
            Key::Backspace => !m.alt,
            Key::Char(c) => !m.alt && (!m.ctrl && !c.is_control() || m.ctrl && matches!(c.to_ascii_lowercase(), 'a' | 'c' | 'x' | 'v') ),
            _ => false,
        };
        if let Some(f) = self.find.as_mut().filter(|_| editing) {
            // with nothing selected Ctrl+C still copies the document
            if !(m.ctrl && matches!(key, Key::Char('c')) && f.caret.selection(&f.query).is_empty()) {
                let before = f.query.clone();
                match f.caret.key(&mut f.query, key, m, 200, false) {
                    Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                    Outcome::Paste => self.requests.push(Request::Paste),
                    _ => {}
                }
                if let Some(f) = self.find.as_mut() {
                    f.stale |= f.query != before;
                }
                return;
            }
        }
        if m.ctrl {
            match key {
                Key::Char('f') => self.open_find(),
                Key::Char('+' | '=') => self.zoom(self.prefs.zoom + 0.1),
                Key::Char('-' | '_') => self.zoom(self.prefs.zoom - 0.1),
                Key::Char('0') => self.zoom(1.0),
                Key::Char('b') => self.act("contents"),
                Key::Char('e') => self.editor(),
                Key::Char('p') => {
                    if let Some(p) = &self.path {
                        self.requests.push(Request::Spawn(vec![glass_ui::beside_program("glass-print"), p.display().to_string()]));
                    }
                }
                Key::Char('w' | 'q') => self.requests.push(Request::Quit),
                Key::Char('c') if self.find.is_none() => {
                    if let Some(p) = &self.path {
                        if let Ok(text) = std::fs::read_to_string(p) {
                            self.requests.push(Request::Copy(text));
                            self.say("Document copied");
                        }
                    }
                }
                Key::Char('v') if self.find.is_some() => self.requests.push(Request::Paste),
                Key::Home => self.scroll = 0.0,
                Key::End => self.scroll = self.max_scroll(),
                _ => {}
            }
            return;
        }
        if m.alt {
            match key {
                Key::Left => self.go_back(),
                Key::Right => self.go_forward(),
                _ => {}
            }
            return;
        }
        if self.find.is_some() {
            match key {
                Key::Escape => return self.find = None,
                Key::Enter => return self.step_find(m.shift),
                Key::F(3) => return self.step_find(m.shift),
                _ => {}
            }
        }
        match key {
            Key::Up => self.scroll_by(-44.0),
            Key::Down => self.scroll_by(44.0),
            Key::PageUp => self.scroll_by(-page),
            Key::PageDown => self.scroll_by(page),
            Key::Char(' ') => self.scroll_by(if m.shift { -page } else { page }),
            Key::Home => self.scroll = 0.0,
            Key::End => self.scroll = self.max_scroll(),
            Key::Backspace => self.go_back(),
            Key::F(5) => {
                if let Some(p) = self.path.clone() {
                    self.load(&p);
                }
            }
            Key::F(3) => self.open_find(),
            _ => {}
        }
    }
    fn paste(&mut self, text: Option<String>) {
        if let (Some(f), Some(t)) = (self.find.as_mut(), text) {
            f.caret.insert(&mut f.query, t.lines().next().unwrap_or(""), 200);
            f.stale = true;
        }
    }
    /// Reload when the file changes on disk.
    fn tick(&mut self) -> (bool, Duration) {
        let every = Duration::from_millis(700);
        let mut changed = false;
        if self.checked.elapsed() >= every {
            self.checked = Instant::now();
            if let Some(p) = self.path.clone() {
                let now = Self::stamp_of(&p);
                // a missing file (being replaced) keeps the old text on screen
                if now.is_some() && now != self.stamp {
                    self.load(&p);
                    changed = true;
                }
            }
        }
        if self.status.as_ref().is_some_and(|s| s.1.elapsed() >= Duration::from_secs(4)) {
            self.status = None;
            changed = true;
        }
        (changed, every)
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
