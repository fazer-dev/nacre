//! The Markdown Editor: the editor with a formatting toolbar and a live preview beside the text.
use crate::{App, Focus, Tab};
use glass_app::Request;
use glass_ui::markdown::{self, Doc, Style};
use glass_ui::{Canvas, Face, Rect};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tiny_skia::Pixmap;

pub const TOOLBAR_H: f32 = 40.0;
const PAD: f32 = 22.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MdView {
    Write,
    Split,
    Preview,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Bold,
    Italic,
    Strike,
    Heading,
    Bullet,
    Number,
    Check,
    Quote,
    Code,
    Link,
    Table,
    /// A text colour (index into the colour names).
    Color(usize),
}
const BUTTONS: [(Format, &str, &str); 11] = [
    (Format::Bold, "B", "bold"),
    (Format::Italic, "I", "italic"),
    (Format::Strike, "S", "strike"),
    (Format::Heading, "H", "heading"),
    (Format::Bullet, "•", "bullet"),
    (Format::Number, "1.", "number"),
    (Format::Check, "☑", "check"),
    (Format::Quote, "❝", "quote"),
    (Format::Code, "<>", "code"),
    (Format::Link, "Link", "link"),
    (Format::Table, "Table", "table"),
];
const COLOURS: [usize; 5] = [0, 1, 3, 5, 6];

pub struct Markdown {
    pub view: MdView,
    /// The laid-out preview, for (tab, revision, width, look).
    doc: Option<(u64, Doc)>,
    pub scroll: f32,
    /// The preview follows the editor's scrolling until it is scrolled itself.
    pub synced: bool,
    images: HashMap<std::path::PathBuf, Option<Arc<Pixmap>>>,
}
impl Default for Markdown {
    fn default() -> Self {
        Markdown { view: MdView::Split, doc: None, scroll: 0.0, synced: true, images: HashMap::new() }
    }
}

impl App {
    /// Make this editor the Markdown Editor.
    pub fn markdown_mode(&mut self) {
        self.md = Some(Markdown::default());
    }
    /// The preview as laid out at the last draw.
    pub fn preview(&self) -> Option<&Doc> {
        self.md.as_ref()?.doc.as_ref().map(|d| &d.1)
    }
    pub(crate) fn md_top(&self) -> f32 {
        if self.md.is_some() { TOOLBAR_H } else { 0.0 }
    }
    /// Where the preview is drawn (empty when it is not shown).
    pub fn preview_area(&self) -> Rect {
        let Some(m) = &self.md else { return Rect::default() };
        let body = self.body_area();
        match m.view {
            MdView::Write => Rect::default(),
            MdView::Preview => body,
            // side by side; a narrow window shows only the text
            MdView::Split if body.w < 520.0 => Rect::default(),
            MdView::Split => {
                let w = (body.w / 2.0).floor();
                Rect::new(body.right() - w, body.y, w, body.h)
            }
        }
    }
    pub fn set_view(&mut self, view: MdView) {
        if let Some(m) = self.md.as_mut() {
            m.view = view;
            m.synced = view != MdView::Preview;
            if view == MdView::Preview {
                self.find = None;
            }
            self.focus = Focus::Text;
        }
    }
    pub fn cycle_view(&mut self) {
        if let Some(m) = &self.md {
            let next = match m.view {
                MdView::Write => MdView::Split,
                MdView::Split => MdView::Preview,
                MdView::Preview => MdView::Write,
            };
            self.set_view(next);
        }
    }
    pub fn format(&mut self, f: Format) {
        if self.md.as_ref().is_some_and(|m| m.view == MdView::Preview) {
            self.set_view(MdView::Split);
        }
        let Some(t) = self.tabs.get_mut(self.active).filter(|t| t.read_only.is_none()) else { return };
        match f {
            Format::Bold => t.ed.surround("**", "**"),
            Format::Italic => t.ed.surround("*", "*"),
            Format::Strike => t.ed.surround("~~", "~~"),
            Format::Code => {
                // several lines become a code block
                let s = t.ed.primary();
                if t.ed.line_of(s.start()) != t.ed.line_of(s.end()) {
                    t.ed.surround("```\n", "\n```");
                } else {
                    t.ed.surround("`", "`");
                }
            }
            Format::Heading => t.ed.toggle_line_prefix("## "),
            Format::Bullet => t.ed.toggle_line_prefix("- "),
            Format::Number => t.ed.toggle_line_prefix("1. "),
            Format::Check => t.ed.toggle_line_prefix("- [ ] "),
            Format::Quote => t.ed.toggle_line_prefix("> "),
            Format::Link => t.ed.surround("[", "](https://)"),
            Format::Table => {
                let at = t.ed.head();
                let lead = if at == 0 || t.ed.text()[..at].ends_with("\n\n") { "" } else if t.ed.text()[..at].ends_with('\n') { "\n" } else { "\n\n" };
                t.ed.insert(&format!("{lead}| Column | Column |\n|--------|--------|\n|        |        |\n"));
            }
            Format::Color(k) => t.ed.surround(&format!("{{{}}}", markdown::COLORS[k].0), "{/}"),
        }
        t.follow = true;
        self.focus = Focus::Text;
        self.sync_preview();
    }
    pub(crate) fn sync_preview(&mut self) {
        if let Some(m) = self.md.as_mut() {
            m.synced = m.view != MdView::Preview;
        }
    }

    pub(crate) fn draw_md_toolbar(&mut self, c: &mut Canvas) {
        if self.md.is_none() {
            return;
        }
        let t = self.tokens.clone();
        let side = self.side_width();
        let r = Rect::new(side, crate::view::TABS_H, self.w - side, TOOLBAR_H);
        c.fill_rrect(r, 0.0, t.wash(8));
        c.fill_rrect(Rect::new(r.x, r.bottom() - 1.0, r.w, 1.0), 0.0, t.wash(30));
        // the view switch keeps its place at the right
        let view = self.md.as_ref().map_or(MdView::Split, |m| m.view);
        let compact = r.w < 560.0;
        let seg = if compact { 30.0 } else { 62.0 };
        let mut right = r.right() - 8.0 - 3.0 * seg;
        for (k, (name, label, v)) in [("view:write", "Write", MdView::Write), ("view:split", "Split", MdView::Split), ("view:preview", "Preview", MdView::Preview)].into_iter().enumerate() {
            let b = Rect::new(right + k as f32 * seg, r.y + 6.0, seg - 2.0, 28.0);
            let col = self.button(c, name, b, view == v);
            let label = if compact { &label[..1] } else { label };
            let w = c.text_width(label, 12.5, true);
            c.text(b.x + (b.w - w) / 2.0, b.y + 18.5, label, 12.5, true, col);
        }
        right -= 10.0;
        let mut x = r.x + 8.0;
        for (_, label, name) in BUTTONS {
            let face = match name {
                "bold" | "heading" => Face::Bold,
                "italic" => Face::Italic,
                "code" => Face::Mono,
                _ => Face::Medium,
            };
            let w = (c.text_width_face(label, 13.0, face) + 18.0).max(28.0);
            if x + w > right {
                return;
            }
            let b = Rect::new(x, r.y + 6.0, w, 28.0);
            let col = self.button(c, &format!("md:{name}"), b, false);
            let tw = c.text_width_face(label, 13.0, face);
            c.text_face(b.x + (w - tw) / 2.0, b.y + 18.5, label, 13.0, face, col);
            if name == "strike" {
                c.line(b.x + (w - tw) / 2.0 - 1.0, b.y + 14.0, b.x + (w + tw) / 2.0 + 1.0, b.y + 14.0, 1.4, col);
            }
            x += w + 2.0;
        }
        x += 6.0;
        for k in COLOURS {
            if x + 22.0 > right {
                return;
            }
            let b = Rect::new(x, r.y + 9.0, 22.0, 22.0);
            self.button(c, &format!("md:color:{k}"), b, false);
            let colour = markdown::color(markdown::COLORS[k].0, !t.dark).unwrap_or(t.text);
            c.fill_circle(b.x + 11.0, b.y + 11.0, 7.0, colour);
            x += 24.0;
        }
    }
    pub(crate) fn md_button(&mut self, name: &str) -> bool {
        match name {
            "view:write" => self.set_view(MdView::Write),
            "view:split" => self.set_view(MdView::Split),
            "view:preview" => self.set_view(MdView::Preview),
            _ => {
                let Some(what) = name.strip_prefix("md:") else { return false };
                if let Some(k) = what.strip_prefix("color:").and_then(|k| k.parse::<usize>().ok()) {
                    self.format(Format::Color(k.min(markdown::COLORS.len() - 1)));
                } else if let Some(b) = BUTTONS.iter().find(|b| b.2 == what) {
                    self.format(b.0);
                }
            }
        }
        true
    }
    fn preview_layout(&mut self, c: &mut Canvas, width: f32) {
        use std::hash::{Hash, Hasher};
        let t = self.tokens.clone();
        let Some(tab) = self.tabs.get(self.active) else { return };
        let Some(m) = self.md.as_mut() else { return };
        let size = 15.0 * self.prefs.zoom;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (tab.id, tab.ed.revision, width.to_bits(), size.to_bits(), c.scale().to_bits(), t.text, t.dark).hash(&mut h);
        let key = h.finish();
        if m.doc.as_ref().is_some_and(|d| d.0 == key) {
            return;
        }
        let ink = if t.dark { [255, 255, 255] } else { [0, 0, 0] };
        let accent = if t.dark { t.accent } else { [(t.accent[0] as u32 * 2 / 3) as u8, (t.accent[1] as u32 * 2 / 3) as u8, (t.accent[2] as u32 * 2 / 3) as u8, 255] };
        let style = Style { size, text: t.text, dim: t.text_dim, accent, panel: [ink[0], ink[1], ink[2], 20], rule: [ink[0], ink[1], ink[2], 46], breaks: false };
        let base = tab.path.as_deref().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
        let images = &mut m.images;
        let doc = markdown::layout(c, tab.ed.text(), width, &style, &mut |url| {
            // only pictures on this computer: writing a document must not contact anyone
            if url.contains("://") || url.starts_with("data:") {
                return None;
            }
            let raw = glass_ui::mime::path_of(&format!("file://{}", url.split(['?', '#']).next().unwrap_or(url)));
            let p = if raw.is_absolute() && raw.exists() { raw } else { base.join(raw.strip_prefix("/").unwrap_or(&raw)) };
            if images.len() >= 100 && !images.contains_key(&p) {
                return None;
            }
            images.entry(p.clone()).or_insert_with(|| p.is_file().then(|| glass_ui::library::load(&p, 1400)).flatten().map(Arc::new)).clone()
        });
        m.doc = Some((key, doc));
    }
    pub(crate) fn draw_preview(&mut self, c: &mut Canvas) {
        let area = self.preview_area();
        if area.w <= 0.0 || self.tabs.is_empty() {
            return;
        }
        let t = self.tokens.clone();
        let column = (area.w - 2.0 * PAD).clamp(60.0, 820.0);
        self.preview_layout(c, column);
        // how far down the text is
        let editor = self.editor_area();
        let (lh, rows) = (self.cell.1, self.tabs.get(self.active).map_or(1, Tab::row_count));
        let top = self.tabs.get(self.active).map_or(0.0, |t| t.scroll.1);
        let written = (rows as f32 * lh - editor.h).max(1.0);
        let Some(m) = self.md.as_mut() else { return };
        let height = m.doc.as_ref().map_or(0.0, |d| d.1.height);
        let max = (height + 2.0 * PAD - area.h).max(0.0);
        if m.synced && editor.w > 0.0 {
            m.scroll = (top / written).clamp(0.0, 1.0) * max;
        }
        m.scroll = m.scroll.clamp(0.0, max);
        let scroll = m.scroll;
        if editor.w > 0.0 {
            c.fill_rrect(Rect::new(area.x, area.y, 1.0, area.h), 0.0, t.wash(36));
        }
        c.push_clip(area);
        let x = area.x + ((area.w - column) / 2.0).round();
        if let Some((_, doc)) = &m.doc {
            doc.draw(c, x, area.y + PAD - scroll, area);
        }
        if m.doc.as_ref().is_some_and(|d| d.1.height == 0.0) {
            c.text(x, area.y + PAD + 18.0, "The preview appears as you write.", 13.5, false, t.text_dim);
        }
        c.pop_clip();
        if max > 0.0 {
            let h = (area.h * area.h / (area.h + max)).max(28.0).min(area.h);
            c.fill_rrect(Rect::new(area.right() - 7.0, area.y + (area.h - h) * scroll / max, 4.0, h), 2.0, t.wash(70));
        }
    }
    /// A click in the preview: check boxes change the text, links open.
    pub(crate) fn preview_click(&mut self, x: f32, y: f32) {
        let area = self.preview_area();
        let Some(m) = self.md.as_ref() else { return };
        let Some((_, doc)) = &m.doc else { return };
        let column = (area.w - 2.0 * PAD).clamp(60.0, 820.0);
        let (dx, dy) = (x - area.x - ((area.w - column) / 2.0).round(), y - area.y - PAD + m.scroll);
        if let Some((at, _)) = doc.task_at(dx, dy) {
            if let Some(t) = self.tabs.get_mut(self.active).filter(|t| t.read_only.is_none()) {
                if let Some(new) = markdown::toggle_task(t.ed.text(), at) {
                    let head = t.ed.head();
                    t.ed.set_text(&new);
                    t.ed.select(head, head);
                }
            }
        } else if let Some(link) = doc.link_at(dx, dy) {
            let low = link.to_ascii_lowercase();
            if ["http://", "https://", "mailto:"].iter().any(|s| low.starts_with(s)) {
                self.requests.push(Request::Spawn(vec!["xdg-open".into(), link.to_string()]));
            } else {
                self.say("Open linked files from Files or the Reader");
            }
        }
    }
}
