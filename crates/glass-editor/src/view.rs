//! Drawing the editor and turning the pointer into actions.
use crate::syntax::Kind;
use crate::tab::advance;
use crate::{commands, Ask, App, Cmd, Drag, Focus, Menu, Mode, Side};
use glass_app::Button;
use glass_ui::caret::Line;
use glass_ui::edit::{Editor, Mods, Sel};
use glass_ui::{Canvas, Face, Rect, Tokens};
use std::time::{Duration, Instant};

pub const TABS_H: f32 = 38.0;
pub const STATUS_H: f32 = 26.0;
pub const SIDE_W: f32 = 250.0;
/// Narrower windows hide the side bar.
const SIDE_FROM: f32 = 560.0;
const TREE_ROW: f32 = 25.0;
const BAR: f32 = 12.0;
const FONT: f32 = 13.5;
const PICK_ROW: f32 = 28.0;
const MENU_ROW: f32 = 30.0;

type Rgba = [u8; 4];

fn colour(kind: Kind, t: &Tokens) -> Rgba {
    let rgb = if t.dark {
        match kind {
            Kind::Text => return t.text,
            Kind::Comment => [128, 158, 128],
            Kind::Keyword => [196, 148, 255],
            Kind::Type => [86, 208, 196],
            Kind::String => [236, 164, 118],
            Kind::Number => [178, 214, 142],
            Kind::Function => [122, 180, 255],
            Kind::Meta => [226, 202, 124],
            Kind::Punct => [178, 188, 210],
        }
    } else {
        match kind {
            Kind::Text => return t.text,
            Kind::Comment => [62, 112, 62],
            Kind::Keyword => [128, 32, 164],
            Kind::Type => [0, 112, 116],
            Kind::String => [160, 56, 16],
            Kind::Number => [14, 104, 60],
            Kind::Function => [16, 76, 184],
            Kind::Meta => [126, 88, 0],
            Kind::Punct => [78, 84, 102],
        }
    };
    [rgb[0], rgb[1], rgb[2], 255]
}
fn solid(c: Rgba, a: u8) -> Rgba {
    [c[0], c[1], c[2], a]
}

impl App {
    pub fn side_width(&self) -> f32 {
        if self.prefs.sidebar && self.w >= SIDE_FROM { SIDE_W.min((self.w * 0.4).round()) } else { 0.0 }
    }
    /// Everything between the tabs (and toolbar) and the status bar, beside the side bar.
    pub(crate) fn body_area(&self) -> Rect {
        let side = self.side_width();
        let top = TABS_H + self.md_top();
        Rect::new(side, top, (self.w - side).max(0.0), (self.h - top - STATUS_H).max(0.0))
    }
    /// Where the text is edited (empty while only the Markdown preview shows).
    pub fn editor_area(&self) -> Rect {
        let body = self.body_area();
        let preview = self.preview_area();
        Rect::new(body.x, body.y, (body.w - preview.w).max(0.0), body.h)
    }
    fn gutter(&self) -> f32 {
        let lines = self.tab().map_or(1, |t| t.ed.line_count());
        (lines.to_string().len().max(3) as f32 * self.cell.0 + 28.0).round()
    }
    fn text_width_px(&self) -> f32 {
        (self.editor_area().w - self.gutter() - BAR - 4.0).max(self.cell.0 * 4.0)
    }
    /// Where a control was drawn.
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| h.1)
    }
    /// The screen position of the character at `at` in the open file (middle of its row).
    pub fn point_of(&self, at: usize) -> (f32, f32) {
        let (Some(t), area) = (self.tab(), self.editor_area()) else { return (0.0, 0.0) };
        let i = t.row_of(at);
        let r = t.row(i);
        (area.x + self.gutter() + t.column(r, at) as f32 * self.cell.0 - t.scroll.0, area.y + i as f32 * self.cell.1 - t.scroll.1 + self.cell.1 / 2.0)
    }
    /// The row and (fractional) column under a point.
    fn spot(&self, x: f32, y: f32) -> Option<(usize, f32)> {
        let t = self.tab()?;
        let area = self.editor_area();
        let row = ((y - area.y + t.scroll.1) / self.cell.1).floor().max(0.0) as usize;
        let column = ((x - area.x - self.gutter() + t.scroll.0) / self.cell.0).max(0.0);
        Some((row.min(t.row_count() - 1), column))
    }
    fn offset_under(&self, x: f32, y: f32) -> Option<usize> {
        let (row, column) = self.spot(x, y)?;
        Some(self.tab()?.offset_at(row, column))
    }
    pub(crate) fn reveal_tree_row(&mut self, i: usize) {
        let view = (self.h - TABS_H - STATUS_H - 34.0).max(TREE_ROW);
        let y = i as f32 * TREE_ROW;
        self.tree_scroll = self.tree_scroll.clamp((y + TREE_ROW - view).max(0.0), y);
    }
    fn max_scroll(&mut self) -> (f32, f32) {
        let (cw, lh) = self.cell;
        let tw = self.text_width_px();
        let Some(t) = self.tabs.get_mut(self.active) else { return (0.0, 0.0) };
        let x = if t.wrap > 0 { 0.0 } else { (t.widest() as f32 * cw + 4.0 * cw - tw).max(0.0) };
        // the last line can be scrolled to the top
        (x, (t.row_count() as f32 - 1.0).max(0.0) * lh)
    }
    fn vbar(&mut self) -> Option<Rect> {
        let area = self.editor_area();
        let max = self.max_scroll().1;
        let t = self.tab()?;
        (max > 0.0).then(|| {
            let total = max + area.h;
            let h = (area.h * area.h / total).max(28.0).min(area.h);
            Rect::new(area.right() - BAR + 2.0, area.y + (area.h - h) * (t.scroll.1 / max).clamp(0.0, 1.0), BAR - 4.0, h)
        })
    }
    fn hbar(&mut self) -> Option<Rect> {
        let area = self.editor_area();
        let tw = self.text_width_px();
        let gutter = self.gutter();
        let max = self.max_scroll().0;
        let t = self.tab()?;
        (max > 0.0).then(|| {
            let w = (tw * tw / (max + tw)).max(36.0).min(tw);
            Rect::new(area.x + gutter + (tw - w) * (t.scroll.0 / max).clamp(0.0, 1.0), area.bottom() - 9.0, w, 6.0)
        })
    }

    // ------------------------------------------------------------------ drawing
    pub(crate) fn draw(&mut self, c: &mut Canvas) {
        // (`preview_area` and `md_top` decide how the space is shared)
        let (w, h) = c.logical_size();
        (self.w, self.h) = (w, h);
        let size = FONT * self.prefs.zoom;
        let cw = c.text_width_face("mmmmmmmmmm", size, Face::Mono) / 10.0;
        self.cell = (cw.max(1.0), (size * c.text_scale * 1.52).round().max(4.0));
        let t = self.tokens.clone();
        c.clear();
        let base: Rgba = if t.high_contrast {
            if t.dark { [0, 0, 0, 255] } else { [255, 255, 255, 255] }
        } else {
            // code wants a calm background: nearly solid, with a hint of the glass behind
            let s = if t.dark { [24, 26, 37] } else { [251, 251, 253] };
            [s[0], s[1], s[2], if t.opaque { 255 } else { 224 }]
        };
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, base);
        self.hits.clear();
        if self.editor_area().w > 0.0 || self.tabs.is_empty() {
            self.draw_editor(c);
        }
        self.draw_preview(c);
        self.draw_md_toolbar(c);
        self.draw_sidebar(c);
        self.draw_tabs(c);
        self.draw_find(c);
        self.draw_status(c);
        self.draw_palette(c);
        self.draw_menu(c);
        self.draw_dialog(c);
    }
    fn blocked(&self) -> bool {
        self.dialog.is_some() || self.menu.is_some() || self.palette.is_some()
    }
    fn over(&self, r: Rect) -> bool {
        !self.blocked() && r.contains(self.mx, self.my)
    }
    /// A small square or text button.
    pub(crate) fn button(&mut self, c: &mut Canvas, name: &str, r: Rect, on: bool) -> Rgba {
        c.cursor_area(r, "pointer");
        let t = &self.tokens;
        if on {
            c.fill_rrect(r, 6.0, solid(t.accent, 90));
        } else if self.over(r) {
            c.fill_rrect(r, 6.0, t.wash(36));
        }
        let col = t.text;
        self.hits.push((name.to_string(), r));
        col
    }
    fn draw_editor(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let area = self.editor_area();
        if self.tabs.is_empty() {
            let cx = area.x + area.w / 2.0;
            let mut y = area.y + area.h * 0.3;
            let title = "Editor";
            let tw = c.text_width(title, 26.0, true);
            c.text(cx - tw / 2.0, y, title, 26.0, true, t.text_dim);
            for cmd in [Cmd::New, Cmd::QuickOpen, Cmd::Open, Cmd::SearchFiles, Cmd::Palette] {
                y += 32.0;
                let (name, keys) = commands::title(cmd);
                let name = name.split(": ").last().unwrap_or(name);
                c.text(cx - 160.0, y + 14.0, name, 13.5, false, t.text_dim);
                let kw = c.text_width(keys, 12.5, true);
                c.text(cx + 160.0 - kw, y + 14.0, keys, 12.5, true, t.text_dim);
            }
            return;
        }
        let (cw, lh) = self.cell;
        let gutter = self.gutter();
        let tw = self.text_width_px();
        let wrap = if self.prefs.wrap { ((tw / cw) as usize).saturating_sub(1).max(8) } else { 0 };
        let focused = self.focus == Focus::Text && !self.blocked();
        {
            let tab = &mut self.tabs[self.active];
            tab.wrap = wrap;
            tab.layout();
            if std::mem::take(&mut tab.follow) {
                let head = tab.ed.head();
                let i = tab.row_of(head);
                let y = i as f32 * lh;
                let margin = if area.h > lh * 8.0 { lh * 2.0 } else { 0.0 };
                if y < tab.scroll.1 + margin {
                    // a jump far away lands in the middle of the view
                    tab.scroll.1 = if y < tab.scroll.1 - area.h { y - area.h / 2.0 } else { y - margin }.max(0.0);
                } else if y + lh > tab.scroll.1 + area.h - margin {
                    tab.scroll.1 = if y > tab.scroll.1 + 2.0 * area.h { y - area.h / 2.0 } else { y + lh + margin - area.h }.max(0.0);
                }
                let x = tab.column(tab.row(i), head) as f32 * cw;
                if wrap > 0 {
                    tab.scroll.0 = 0.0;
                } else if x < tab.scroll.0 {
                    tab.scroll.0 = (x - 4.0 * cw).max(0.0);
                } else if x > tab.scroll.0 + tw - 3.0 * cw {
                    tab.scroll.0 = x - tw + 6.0 * cw;
                }
            }
        }
        let max = self.max_scroll();
        let size = FONT * self.prefs.zoom;
        let matches: Vec<std::ops::Range<usize>> = self.find.as_ref().map(|f| f.matches.clone()).unwrap_or_default();
        let tab = &mut self.tabs[self.active];
        tab.scroll.0 = tab.scroll.0.clamp(0.0, max.0.max(0.0));
        tab.scroll.1 = tab.scroll.1.clamp(0.0, max.1.max(0.0));
        let (sx, sy) = tab.scroll;
        let first = (sy / lh).floor() as usize;
        let last = ((sy + area.h) / lh).ceil() as usize;
        let last = last.min(tab.row_count());
        let sels = tab.ed.selections().to_vec();
        let head_line = tab.ed.line_of(tab.ed.head());
        let one_caret = sels.len() == 1 && sels[0].is_empty();
        let word = (sels.len() == 1 && !sels[0].is_empty()).then(|| tab.ed.text()[sels[0].range()].to_string()).filter(|s| !s.contains('\n') && s.len() <= 100 && !s.trim().is_empty() && self.find.is_none());
        let brackets = one_caret.then(|| tab.ed.matching_bracket(tab.ed.head())).flatten();
        let text_x = area.x + gutter - sx;
        let clip = Rect::new(area.x + gutter - 3.0, area.y, (area.w - gutter + 3.0).max(0.0), area.h);
        for i in first..last {
            let row = tab.row(i);
            let y = area.y + i as f32 * lh - sy;
            let line_start = tab.ed.line_start(row.line);
            // margin: line numbers (not clipped sideways)
            c.push_clip(area);
            if one_caret && row.line == head_line {
                c.fill_rrect(Rect::new(area.x + 4.0, y, area.w - 4.0 - BAR, lh), 3.0, t.wash(if t.dark { 14 } else { 12 }));
            }
            if row.start == line_start {
                let n = (row.line + 1).to_string();
                let nw = n.len() as f32 * cw;
                c.text_face(area.x + gutter - 16.0 - nw, y + lh * 0.72, &n, size, Face::Mono, if row.line == head_line { t.text } else { t.wash(100) });
            }
            c.pop_clip();
            c.push_clip(clip);
            let span = |tab: &crate::Tab, a: usize, b: usize| {
                let (a, b) = (tab.column(row, a), tab.column(row, b));
                Rect::new(text_x + a as f32 * cw, y, (b - a) as f32 * cw, lh)
            };
            let from = matches.partition_point(|m| m.end <= row.start);
            for m in matches[from..].iter().take_while(|m| m.start < row.end).take(500) {
                let r = span(tab, m.start, m.end);
                c.fill_rrect(r, 2.0, [235, 160, 40, 78]);
            }
            if let Some(word) = &word {
                for (k, _) in tab.ed.text()[row.start..row.end].match_indices(word.as_str()).take(200) {
                    let a = row.start + k;
                    if a != sels[0].start() {
                        c.stroke_rrect(span(tab, a, a + word.len()).inset(0.5), 2.0, 1.0, t.wash(110));
                    }
                }
            }
            let from = sels.partition_point(|s| s.end() < row.start);
            for s in sels[from..].iter().take_while(|s| s.start() <= row.end).filter(|s| !s.is_empty()) {
                // a selected line end shows as a little more
                let ends_line = i + 1 >= tab.row_count() || tab.row(i + 1).line != row.line;
                let tail = if ends_line && s.end() > row.end && s.start() <= row.end { cw * 0.6 } else { 0.0 };
                if s.end() > row.start || tail > 0.0 {
                    let mut r = span(tab, s.start().max(row.start), s.end().min(row.end));
                    r.w += tail;
                    if r.w > 0.0 {
                        c.fill_rrect(r, 2.0, solid(t.accent, if focused { 96 } else { 60 }));
                    }
                }
            }
            if let Some((a, b)) = brackets {
                for p in [a, b] {
                    if p >= row.start && p < row.end {
                        c.stroke_rrect(span(tab, p, p + 1).inset(0.5), 2.0, 1.2, t.wash(190));
                    }
                }
            }
            // the text, coloured; plain runs are drawn at once, tabs and other characters at their columns
            let spans = tab.colours(row.line);
            let line = tab.ed.line(row.line);
            let (row_a, row_b) = (row.start - line_start, row.end - line_start);
            let tw_cols = ((sx + area.w) / cw) as usize + 2;
            let left_col = (sx / cw) as usize;
            let mut col = 0;
            for (r, kind) in spans {
                let (a, b) = (r.start.max(row_a), r.end.min(row_b));
                if a >= b || col > tw_cols {
                    continue;
                }
                let ink = colour(kind, &t);
                let mut run = String::new();
                let mut run_at = col;
                for ch in line[a..b].chars() {
                    let next = advance(col, ch, tab.ed.tab_width);
                    let visible = next + 4 >= left_col && col <= tw_cols;
                    if visible && ch.is_ascii_graphic() {
                        if run.is_empty() {
                            run_at = col;
                        }
                        run.push(ch);
                    } else {
                        if !run.is_empty() {
                            c.text_face(text_x + run_at as f32 * cw, y + lh * 0.72, &run, size, Face::Mono, ink);
                            run.clear();
                        }
                        if visible && !ch.is_whitespace() && !ch.is_control() {
                            c.text_face(text_x + col as f32 * cw, y + lh * 0.72, ch.encode_utf8(&mut [0; 4]), size, Face::Mono, ink);
                        }
                    }
                    col = next;
                }
                if !run.is_empty() {
                    c.text_face(text_x + run_at as f32 * cw, y + lh * 0.72, &run, size, Face::Mono, ink);
                }
            }
            for s in sels[from..].iter().take_while(|s| s.start() <= row.end) {
                if tab.row_of(s.head) == i {
                    let x = text_x + tab.column(row, s.head) as f32 * cw;
                    c.fill_rrect(Rect::new(x - 0.8, y + 1.5, if focused { 2.0 } else { 1.0 }, lh - 3.0), 0.8, if t.dark { [255, 255, 255, 255] } else { [10, 10, 14, 255] });
                }
            }
            c.pop_clip();
        }
        if let Some(b) = self.vbar() {
            let hot = matches!(self.drag, Some(Drag::VBar(_))) || self.over(Rect::new(area.right() - BAR, area.y, BAR, area.h));
            c.fill_rrect(b, 3.0, t.wash(if hot { 120 } else { 60 }));
        }
        if let Some(b) = self.hbar() {
            let hot = matches!(self.drag, Some(Drag::HBar(_))) || self.over(Rect::new(b.x - 400.0, b.y - 4.0, area.w, 12.0));
            c.fill_rrect(b, 3.0, t.wash(if hot { 120 } else { 55 }));
        }
    }
    fn draw_tabs(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let side = self.side_width();
        let area = Rect::new(side, 0.0, self.w - side, TABS_H);
        c.fill_rrect(area, 0.0, t.wash(10));
        c.fill_rrect(Rect::new(side, TABS_H - 1.0, area.w, 1.0), 0.0, t.wash(30));
        let widths: Vec<f32> = self.tabs.iter().map(|tab| (c.text_width(&tab.name(), 13.0, false) + 52.0).clamp(96.0, 230.0)).collect();
        let room = (area.w - 40.0 - if side == 0.0 { 36.0 } else { 0.0 }).max(60.0);
        let total: f32 = widths.iter().sum();
        let before: f32 = widths.iter().take(self.active).sum();
        if let Some(&a) = widths.get(self.active) {
            // the active tab stays in sight
            // (a tab wider than the strip shows its start)
            self.tab_scroll = self.tab_scroll.clamp((before + a - room).max(0.0).min(before.max(0.0)), before.max(0.0));
        }
        self.tab_scroll = self.tab_scroll.clamp(0.0, (total - room).max(0.0));
        let mut left = area.x;
        if side == 0.0 {
            // a way back to the side bar when it is hidden
            let b = Rect::new(left + 5.0, 6.0, 26.0, 26.0);
            let col = self.button(c, "sidebar", b, false);
            for k in 0..3 {
                c.line(b.x + 7.0, b.y + 8.0 + k as f32 * 5.0, b.x + 19.0, b.y + 8.0 + k as f32 * 5.0, 1.6, col);
            }
            left += 36.0;
        }
        let strip = Rect::new(left, 0.0, room, TABS_H);
        c.push_clip(strip);
        let mut x = left - self.tab_scroll;
        for i in 0..self.tabs.len() {
            let w = widths[i];
            let r = Rect::new(x, 0.0, w, TABS_H - 1.0);
            x += w;
            if r.right() < strip.x || r.x > strip.right() {
                continue;
            }
            let (id, name, dirty, conflict) = (self.tabs[i].id, self.tabs[i].name(), self.tabs[i].is_dirty(), self.tabs[i].conflict);
            let active = i == self.active;
            let hover = self.over(r) && strip.contains(self.mx, self.my);
            if active {
                c.fill_rrect(r, 0.0, t.wash(24));
                c.fill_rrect(Rect::new(r.x, r.bottom() - 2.0, r.w, 2.0), 0.0, t.accent);
            } else if hover {
                c.fill_rrect(r, 0.0, t.wash(14));
            }
            c.fill_rrect(Rect::new(r.right() - 1.0, 8.0, 1.0, TABS_H - 17.0), 0.0, t.wash(30));
            let label = c.ellipsize(&name, 13.0, false, w - 46.0);
            c.text(r.x + 14.0, 24.0, &label, 13.0, false, if conflict { [235, 150, 60, 255] } else if active { t.text } else { t.text_dim });
            let visible = |h: Rect| Rect::new(h.x.max(strip.x), h.y, (h.right().min(strip.right()) - h.x.max(strip.x)).max(0.0), h.h);
            self.hits.push((format!("tab:{id}"), visible(r)));
            let close = Rect::new(r.right() - 28.0, 8.0, 21.0, 21.0);
            let over_close = self.over(close) && strip.contains(self.mx, self.my);
            if over_close {
                c.fill_rrect(close, 5.0, t.wash(48));
            }
            let (cx, cy) = (close.x + 10.5, close.y + 10.5);
            if dirty && !over_close {
                c.fill_circle(cx, cy, 4.0, t.text);
            } else if active || hover {
                c.line(cx - 3.8, cy - 3.8, cx + 3.8, cy + 3.8, 1.5, t.text_dim);
                c.line(cx + 3.8, cy - 3.8, cx - 3.8, cy + 3.8, 1.5, t.text_dim);
            }
            self.hits.push((format!("close:{id}"), visible(close)));
        }
        c.pop_clip();
        let plus = Rect::new((left + total.min(room) + 6.0).min(self.w - 32.0), 6.0, 26.0, 26.0);
        let col = self.button(c, "newtab", plus, false);
        c.line(plus.x + 8.0, plus.y + 13.0, plus.x + 18.0, plus.y + 13.0, 1.6, col);
        c.line(plus.x + 13.0, plus.y + 8.0, plus.x + 13.0, plus.y + 18.0, 1.6, col);
    }
    #[allow(clippy::too_many_arguments)]
    fn draw_field(c: &mut Canvas, t: &Tokens, line: &mut Line, r: Rect, e: &Editor, placeholder: &str, focused: bool, error: bool) {
        c.fill_rrect(r, 6.0, if t.dark { [0, 0, 0, 90] } else { [255, 255, 255, 255] });
        c.stroke_rrect(r.inset(0.5), 6.0, 1.0, if error { t.danger } else if focused { t.accent } else { t.wash(55) });
        c.push_clip(r.inset(4.0));
        let base = r.y + r.h / 2.0 + 4.5;
        let sel = e.primary();
        let x = line.place(c, e.text(), 13.0, r.x + 8.0, r.w - 18.0, sel.head, focused, false);
        if e.text().is_empty() {
            c.text(x, base, placeholder, 13.0, false, t.text_dim);
        }
        if focused && !sel.is_empty() {
            let (a, b) = (line.x_of(sel.start()), line.x_of(sel.end()));
            c.fill_rrect(Rect::new(a, r.y + 5.0, b - a, r.h - 10.0), 2.0, solid(t.accent, 110));
        }
        c.text(x, base, e.text(), 13.0, false, t.text);
        if focused {
            c.fill_rrect(Rect::new(line.x_of(sel.head), r.y + 6.0, 1.5, r.h - 12.0), 0.7, t.text);
        }
        c.pop_clip();
    }
    fn draw_sidebar(&mut self, c: &mut Canvas) {
        let side = self.side_width();
        if side == 0.0 {
            return;
        }
        let t = self.tokens.clone();
        let area = Rect::new(0.0, 0.0, side, self.h - STATUS_H);
        c.fill_rrect(area, 0.0, t.wash(12));
        c.fill_rrect(Rect::new(side - 1.0, 0.0, 1.0, area.h), 0.0, t.wash(30));
        // the two views
        for (k, (name, which)) in [("side:explorer", Side::Explorer), ("side:search", Side::Search)].into_iter().enumerate() {
            let b = Rect::new(8.0 + k as f32 * 32.0, 6.0, 28.0, 26.0);
            let col = self.button(c, name, b, self.side == which);
            let (x, y) = (b.x + 14.0, b.y + 13.0);
            if which == Side::Explorer {
                c.stroke_rrect(Rect::new(x - 6.0, y - 7.0, 9.0, 11.0), 1.5, 1.4, col);
                c.stroke_rrect(Rect::new(x - 2.0, y - 3.0, 9.0, 11.0), 1.5, 1.4, col);
            } else {
                c.stroke_rrect(Rect::new(x - 6.0, y - 6.0, 10.0, 10.0), 5.0, 1.6, col);
                c.line(x + 2.5, y + 2.5, x + 6.5, y + 6.5, 2.0, col);
            }
        }
        let hide = Rect::new(side - 34.0, 6.0, 26.0, 26.0);
        let col = self.button(c, "sidebar", hide, false);
        c.line(hide.x + 15.0, hide.y + 8.0, hide.x + 10.0, hide.y + 13.0, 1.6, col);
        c.line(hide.x + 10.0, hide.y + 13.0, hide.x + 15.0, hide.y + 18.0, 1.6, col);
        c.fill_rrect(Rect::new(0.0, TABS_H - 1.0, side, 1.0), 0.0, t.wash(30));
        match self.side {
            Side::Explorer => self.draw_tree(c, side, area.h),
            Side::Search => self.draw_search(c, side, area.h),
        }
    }
    fn draw_tree(&mut self, c: &mut Canvas, side: f32, bottom: f32) {
        let t = self.tokens.clone();
        let top = TABS_H;
        let Some(root) = self.root.clone() else {
            c.text(16.0, top + 28.0, "No folder open", 13.0, false, t.text_dim);
            let b = Rect::new(16.0, top + 42.0, side - 32.0, 30.0);
            c.fill_rrect(b, 7.0, t.accent);
            let label = "Open Folder…";
            let w = c.text_width(label, 13.0, true);
            c.text(b.x + (b.w - w) / 2.0, b.y + 20.0, label, 13.0, true, t.accent_text);
            self.hits.push(("openfolder".into(), b));
            let folders = self.prefs.folders.clone();
            if !folders.is_empty() {
                c.text(16.0, top + 104.0, "Recent", 12.0, true, t.text_dim);
            }
            for (k, f) in folders.iter().enumerate() {
                let r = Rect::new(8.0, top + 112.0 + k as f32 * 38.0, side - 16.0, 36.0);
                if r.bottom() > bottom {
                    break;
                }
                self.button(c, &format!("folder:{k}"), r, false);
                let name = c.ellipsize(&f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), 13.0, true, r.w - 16.0);
                c.text(16.0, r.y + 15.0, &name, 13.0, true, t.text);
                let path = c.ellipsize(&f.display().to_string(), 11.0, false, r.w - 16.0);
                c.text(16.0, r.y + 30.0, &path, 11.0, false, t.text_dim);
            }
            return;
        };
        let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into()).to_uppercase();
        let name = c.ellipsize(&name, 11.5, true, side - 110.0);
        c.text(14.0, top + 21.0, &name, 11.5, true, t.text);
        for (k, id) in ["tree:newfile", "tree:newfolder", "tree:collapse"].into_iter().enumerate() {
            let b = Rect::new(side - 90.0 + k as f32 * 28.0, top + 5.0, 24.0, 24.0);
            let col = self.button(c, id, b, false);
            let (x, y) = (b.x + 12.0, b.y + 12.0);
            match k {
                0 => {
                    c.stroke_rrect(Rect::new(x - 6.0, y - 7.0, 9.0, 13.0), 1.5, 1.3, col);
                    c.line(x + 2.0, y + 4.0, x + 8.0, y + 4.0, 1.5, col);
                    c.line(x + 5.0, y + 1.0, x + 5.0, y + 7.0, 1.5, col);
                }
                1 => {
                    c.stroke_rrect(Rect::new(x - 7.0, y - 4.0, 12.0, 9.0), 1.5, 1.3, col);
                    c.line(x - 7.0, y - 6.0, x - 2.0, y - 6.0, 1.5, col);
                    c.line(x + 2.0, y + 5.0, x + 8.0, y + 5.0, 1.5, col);
                    c.line(x + 5.0, y + 2.0, x + 5.0, y + 8.0, 1.5, col);
                }
                _ => {
                    c.line(x - 5.0, y - 6.0, x, y - 2.0, 1.5, col);
                    c.line(x, y - 2.0, x + 5.0, y - 6.0, 1.5, col);
                    c.line(x - 5.0, y + 6.0, x, y + 2.0, 1.5, col);
                    c.line(x, y + 2.0, x + 5.0, y + 6.0, 1.5, col);
                }
            }
        }
        let list = Rect::new(0.0, top + 34.0, side - 1.0, (bottom - top - 34.0).max(0.0));
        self.tree_scroll = self.tree_scroll.clamp(0.0, (self.tree.len() as f32 * TREE_ROW - list.h + 8.0).max(0.0));
        let open = self.tab().and_then(|t| t.path.clone());
        c.push_clip(list);
        let first = (self.tree_scroll / TREE_ROW) as usize;
        for i in first..self.tree.len() {
            let r = Rect::new(4.0, list.y + i as f32 * TREE_ROW - self.tree_scroll, side - 9.0, TREE_ROW);
            if r.y > list.bottom() {
                break;
            }
            let (depth, path, dir) = (self.tree[i].depth, self.tree[i].path.clone(), self.tree[i].dir);
            let selected = self.tree_selected.as_ref() == Some(&path);
            if selected {
                c.fill_rrect(r, 5.0, if self.focus == Focus::Tree { solid(t.accent, 80) } else { t.wash(30) });
            } else if self.over(r) && list.contains(self.mx, self.my) {
                c.fill_rrect(r, 5.0, t.wash(18));
            }
            let x = 14.0 + depth as f32 * 13.0;
            if dir {
                let (cx, cy) = (x, r.y + TREE_ROW / 2.0);
                if self.expanded.contains(&path) {
                    c.line(cx - 3.5, cy - 2.0, cx, cy + 2.0, 1.5, t.text_dim);
                    c.line(cx, cy + 2.0, cx + 3.5, cy - 2.0, 1.5, t.text_dim);
                } else {
                    c.line(cx - 2.0, cy - 3.5, cx + 2.0, cy, 1.5, t.text_dim);
                    c.line(cx + 2.0, cy, cx - 2.0, cy + 3.5, 1.5, t.text_dim);
                }
            }
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let hidden = name.starts_with('.');
            let dirty = self.tabs.iter().any(|tb| tb.is_dirty() && tb.path.as_ref() == Some(&path));
            let label = c.ellipsize(&name, 13.0, false, (side - x - 34.0).max(10.0));
            let ink = if open.as_ref() == Some(&path) { t.text } else if hidden { t.wash(110) } else if dir { t.text } else { t.text_dim };
            c.text(x + 10.0, r.y + 17.0, &label, 13.0, open.as_ref() == Some(&path), ink);
            if dirty {
                c.fill_circle(side - 18.0, r.y + TREE_ROW / 2.0, 3.5, t.accent);
            }
            self.hits.push((format!("node:{i}"), Rect::new(r.x, r.y.max(list.y), r.w, (r.bottom().min(list.bottom()) - r.y.max(list.y)).max(0.0))));
        }
        c.pop_clip();
    }
    fn draw_search(&mut self, c: &mut Canvas, side: f32, bottom: f32) {
        let t = self.tokens.clone();
        let top = TABS_H;
        let input = Rect::new(10.0, top + 10.0, side - 20.0, 30.0);
        let focused = self.focus == Focus::Search && !self.blocked();
        Self::draw_field(c, &t, self.boxes.entry("searchbox").or_default(), input, &self.search.what, "Search in files (Enter)", focused, self.search.error.is_some());
        self.hits.push(("searchbox".into(), input));
        for (k, (name, label, on)) in [("stoggle:case", "Aa", self.search.case), ("stoggle:word", "ab", self.search.word), ("stoggle:regex", ".*", self.search.regex)].into_iter().enumerate() {
            let b = Rect::new(10.0 + k as f32 * 32.0, top + 46.0, 28.0, 22.0);
            let col = self.button(c, name, b, on);
            let w = c.text_width(label, 12.0, true);
            c.text(b.x + (b.w - w) / 2.0, b.y + 15.5, label, 12.0, true, col);
            if label == "ab" {
                c.line(b.x + 6.0, b.bottom() - 3.0, b.right() - 6.0, b.bottom() - 3.0, 1.2, col);
            }
        }
        let total: usize = self.search.results.iter().map(|f| f.hits.len()).sum();
        let summary = if let Some(e) = &self.search.error {
            e.clone()
        } else if self.base().is_none() {
            "Open a folder to search it".into()
        } else if self.search.running.is_some() {
            "Searching…".into()
        } else if self.search.done_for.as_ref().is_none_or(|q| q.text.is_empty()) {
            String::new()
        } else if total == 0 {
            "No results".into()
        } else {
            format!("{total}{} results in {} files", if self.search.cut { "+" } else { "" }, self.search.results.len())
        };
        let s = c.ellipsize(&summary, 11.5, false, side - 24.0);
        c.text(12.0, top + 88.0, &s, 11.5, false, if self.search.error.is_some() { t.danger } else { t.text_dim });
        let list = Rect::new(0.0, top + 98.0, side - 1.0, (bottom - top - 98.0).max(0.0));
        let height: f32 = self.search.results.iter().map(|f| TREE_ROW * (1 + if self.search.collapsed.contains(&f.path) { 0 } else { f.hits.len() }) as f32).sum();
        self.search.scroll = self.search.scroll.clamp(0.0, (height - list.h + 8.0).max(0.0));
        let base = self.base();
        let results = std::mem::take(&mut self.search.results);
        c.push_clip(list);
        let mut y = list.y - self.search.scroll;
        let visible = |r: Rect| Rect::new(r.x, r.y.max(list.y), r.w, (r.bottom().min(list.bottom()) - r.y.max(list.y)).max(0.0));
        'files: for (k, f) in results.iter().enumerate() {
            let head = Rect::new(4.0, y, side - 9.0, TREE_ROW);
            let folded = self.search.collapsed.contains(&f.path);
            if head.bottom() >= list.y && head.y <= list.bottom() {
                self.button(c, &format!("sfile:{k}"), visible(head), false);
                let (cx, cy) = (14.0, head.y + TREE_ROW / 2.0);
                if folded {
                    c.line(cx - 2.0, cy - 3.5, cx + 2.0, cy, 1.5, t.text_dim);
                    c.line(cx + 2.0, cy, cx - 2.0, cy + 3.5, 1.5, t.text_dim);
                } else {
                    c.line(cx - 3.5, cy - 2.0, cx, cy + 2.0, 1.5, t.text_dim);
                    c.line(cx, cy + 2.0, cx + 3.5, cy - 2.0, 1.5, t.text_dim);
                }
                let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let n = c.ellipsize(&name, 13.0, true, side - 90.0);
                let w = c.text(24.0, head.y + 17.0, &n, 13.0, true, t.text);
                let dir = f.path.parent().and_then(|d| base.as_ref().and_then(|b| d.strip_prefix(b).ok())).map(|d| d.display().to_string()).unwrap_or_default();
                let d = c.ellipsize(&dir, 11.0, false, (side - w - 70.0).max(0.0));
                c.text(30.0 + w, head.y + 17.0, &d, 11.0, false, t.text_dim);
                let count = f.hits.len().to_string();
                let cw = c.text_width(&count, 11.0, true);
                c.text(side - 14.0 - cw, head.y + 17.0, &count, 11.0, true, t.text_dim);
            }
            y += TREE_ROW;
            if folded {
                continue;
            }
            for (j, h) in f.hits.iter().enumerate() {
                let r = Rect::new(4.0, y, side - 9.0, TREE_ROW);
                y += TREE_ROW;
                if r.bottom() < list.y {
                    continue;
                }
                if r.y > list.bottom() {
                    break 'files;
                }
                self.button(c, &format!("shit:{k}:{j}"), visible(r), false);
                // slide the line so the match is visible
                let lead = &h.text[..h.mark.start];
                let mut from = 0;
                while from < lead.len() && c.text_width(&lead[from..], 12.5, false) > side * 0.4 {
                    from += lead[from..].chars().next().map_or(1, char::len_utf8);
                }
                let a = c.text_width(&h.text[from..h.mark.start], 12.5, false);
                let b = c.text_width(&h.text[from..h.mark.end], 12.5, false);
                c.fill_rrect(Rect::new(24.0 + a, r.y + 4.0, b - a, TREE_ROW - 8.0), 3.0, [235, 160, 40, 90]);
                c.text(24.0, r.y + 17.0, &h.text[from..], 12.5, false, t.text_dim);
            }
        }
        c.pop_clip();
        self.search.results = results;
    }
    fn draw_find(&mut self, c: &mut Canvas) {
        if self.find.is_none() || self.tabs.is_empty() {
            return;
        }
        self.refresh_matches();
        let t = self.tokens.clone();
        let area = self.editor_area();
        let current = self.current_match();
        let Some(f) = self.find.take() else { return };
        let w = 470.0f32.min(area.w - BAR - 8.0).max(250.0);
        let h = if f.replacing { 76.0 } else { 42.0 };
        let r = Rect::new(area.right() - w - BAR - 2.0, area.y + 4.0, w, h);
        c.soft_shadow(r, 10.0, 14.0, 0.5);
        c.fill_rrect(r, 10.0, solid(t.opaque_surface, 255));
        c.stroke_rrect(r.inset(0.5), 10.0, 1.0, t.wash(60));
        self.hits.push(("find:panel".into(), r));
        let chevron = Rect::new(r.x + 5.0, r.y + 8.0, 20.0, 26.0);
        let col = self.button(c, "find:toggle", chevron, false);
        let (cx, cy) = (chevron.x + 10.0, chevron.y + 13.0);
        if f.replacing {
            c.line(cx - 3.5, cy - 2.0, cx, cy + 2.0, 1.5, col);
            c.line(cx, cy + 2.0, cx + 3.5, cy - 2.0, 1.5, col);
        } else {
            c.line(cx - 2.0, cy - 3.5, cx + 2.0, cy, 1.5, col);
            c.line(cx + 2.0, cy, cx - 2.0, cy + 3.5, 1.5, col);
        }
        let focused = !self.blocked();
        // from the right: close, next, previous, count, toggles; the box takes the rest
        let wide = w >= 400.0;
        let buttons_x = r.right() - 84.0;
        let count_x = buttons_x - if wide { 70.0 } else { 0.0 };
        let toggles_x = count_x - 80.0;
        let input = Rect::new(r.x + 30.0, r.y + 7.0, (toggles_x - r.x - 36.0).max(60.0), 28.0);
        Self::draw_field(c, &t, self.boxes.entry("find:what").or_default(), input, &f.what, "Find", focused && self.focus == Focus::Find, f.error.is_some() || (!f.what.text().is_empty() && f.matches.is_empty()));
        self.hits.push(("find:what".into(), input));
        for (k, (name, label, on)) in [("find:case", "Aa", f.case), ("find:word", "ab", f.word), ("find:regex", ".*", f.regex)].into_iter().enumerate() {
            let b = Rect::new(toggles_x + k as f32 * 26.0, r.y + 10.0, 24.0, 22.0);
            let col = self.button(c, name, b, on);
            let tw = c.text_width(label, 11.5, true);
            c.text(b.x + (b.w - tw) / 2.0, b.y + 15.0, label, 11.5, true, col);
            if label == "ab" {
                c.line(b.x + 5.0, b.bottom() - 3.0, b.right() - 5.0, b.bottom() - 3.0, 1.1, col);
            }
        }
        if wide {
            let count = match (&f.error, f.what.text().is_empty(), f.matches.len(), current) {
                (Some(_), ..) => "Bad pattern".to_string(),
                (None, true, ..) => String::new(),
                (None, false, 0, _) => "No results".into(),
                (None, false, n, Some(i)) => format!("{} of {n}", i + 1),
                (None, false, n, None) => format!("{n} found"),
            };
            let tw = c.text_width(&count, 11.5, false);
            c.text(count_x + (66.0 - tw) / 2.0, r.y + 25.0, &count, 11.5, false, t.text_dim);
        }
        for (k, name) in ["find:prev", "find:next", "find:close"].into_iter().enumerate() {
            let b = Rect::new(buttons_x + k as f32 * 26.0, r.y + 9.0, 24.0, 24.0);
            let col = self.button(c, name, b, false);
            let (cx, cy) = (b.x + 12.0, b.y + 12.0);
            if k == 2 {
                c.line(cx - 4.0, cy - 4.0, cx + 4.0, cy + 4.0, 1.6, col);
                c.line(cx + 4.0, cy - 4.0, cx - 4.0, cy + 4.0, 1.6, col);
            } else {
                let d = if k == 0 { -1.0 } else { 1.0 };
                c.line(cx - 4.5, cy - 2.0 * d, cx, cy + 2.5 * d, 1.6, col);
                c.line(cx, cy + 2.5 * d, cx + 4.5, cy - 2.0 * d, 1.6, col);
            }
        }
        if f.replacing {
            let with = Rect::new(input.x, r.y + 40.0, input.w, 28.0);
            Self::draw_field(c, &t, self.boxes.entry("find:with").or_default(), with, &f.with, "Replace", focused && self.focus == Focus::Replace, false);
            self.hits.push(("find:with".into(), with));
            let mut x = with.right() + 6.0;
            for (name, label) in [("find:one", "Replace"), ("find:all", "All")] {
                let bw = c.text_width(label, 12.0, true) + 18.0;
                let b = Rect::new(x, r.y + 42.0, bw, 24.0);
                c.stroke_rrect(b.inset(0.5), 6.0, 1.0, t.wash(60));
                let col = self.button(c, name, b, false);
                c.text(b.x + 9.0, b.y + 16.0, label, 12.0, true, col);
                x += bw + 6.0;
            }
        }
        self.find = Some(f);
    }
    fn draw_status(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let r = Rect::new(0.0, self.h - STATUS_H, self.w, STATUS_H);
        c.fill_rrect(r, 0.0, solid(t.accent, if t.dark { 60 } else { 44 }));
        // the window frame.s resize grip sits in the corner
        let mut right = self.w - 20.0;
        if let Some(tab) = self.tab() {
            let (line, column) = tab.ed.position(tab.ed.head());
            let n = tab.ed.selections().len();
            let chosen: usize = tab.ed.selections().iter().map(|s| tab.ed.text()[s.range()].chars().count()).sum();
            let mut position = format!("Ln {}, Col {}", line + 1, column + 1);
            if n > 1 {
                position = format!("{n} cursors · {position}");
            }
            if chosen > 0 {
                position.push_str(&format!(" ({chosen} selected)"));
            }
            let indent = if tab.ed.hard_tabs { format!("Tabs: {}", tab.ed.tab_width) } else { format!("Spaces: {}", tab.ed.tab_width) };
            let eol = if tab.ed.crlf { "CRLF" } else { "LF" };
            let language = tab.lang.name;
            for (name, text) in [("st:language", language.to_string()), ("st:eol", eol.to_string()), ("st:indent", indent), ("st:position", position)] {
                let w = c.text_width(&text, 11.5, false) + 16.0;
                right -= w;
                if right < 8.0 {
                    break;
                }
                let b = Rect::new(right, r.y + 2.0, w, STATUS_H - 4.0);
                self.button(c, name, b, false);
                c.text(right + 8.0, r.y + 17.0, &text, 11.5, false, t.text);
            }
        }
        let left = match (&self.status, self.tab()) {
            (Some(s), _) => s.0.clone(),
            (None, Some(tab)) if tab.conflict => "Changed on disk; saving will ask before replacing it".into(),
            (None, Some(tab)) if tab.read_only.is_some() => format!("Read only ({})", tab.read_only.unwrap_or("")),
            (None, Some(tab)) => tab.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            _ => String::new(),
        };
        let left = c.ellipsize(&left, 11.5, false, (right - 24.0).max(0.0));
        c.text(12.0, r.y + 17.0, &left, 11.5, false, t.text);
    }
    fn palette_rect(&self) -> Rect {
        let w = 640.0f32.min(self.w - 24.0);
        let rows = self.palette.as_ref().map_or(0, |p| p.items.len().min(((self.h - 140.0) / PICK_ROW).clamp(1.0, 12.0) as usize));
        Rect::new(((self.w - w) / 2.0).round(), 44.0, w, 54.0 + rows as f32 * PICK_ROW + if rows > 0 { 6.0 } else { 0.0 })
    }
    fn draw_palette(&mut self, c: &mut Canvas) {
        if self.palette.is_none() {
            return;
        }
        let t = self.tokens.clone();
        let mut r = self.palette_rect();
        let Some(mut p) = self.palette.take() else { return };
        let hint = match &p.mode {
            Mode::Files => "Go to a file ( > for commands, : for a line )",
            Mode::Open => "Open a file or folder by its path",
            Mode::SaveAs(_) => "Save as",
            Mode::NewFile(_) => "Name of the new file",
            Mode::NewFolder(_) => "Name of the new folder",
            Mode::Rename(_) => "New name",
            Mode::Language => "Choose a language",
        };
        let titled = !matches!(p.mode, Mode::Files);
        let head = if titled { 20.0 } else { 0.0 };
        r.h += head;
        c.soft_shadow(r, 12.0, 26.0, 0.8);
        c.fill_rrect(r, 12.0, solid(t.opaque_surface, 255));
        c.stroke_rrect(r.inset(0.5), 12.0, 1.0, t.wash(60));
        self.hits.push(("palette".into(), r));
        if titled {
            c.text(r.x + 14.0, r.y + 20.0, hint, 12.0, true, t.text_dim);
        }
        let input = Rect::new(r.x + 10.0, r.y + 10.0 + head, r.w - 20.0, 34.0);
        Self::draw_field(c, &t, self.boxes.entry("palette:input").or_default(), input, &p.input, hint, true, false);
        self.hits.push(("palette:input".into(), input));
        let rows = ((r.bottom() - input.bottom() - 6.0) / PICK_ROW).floor().max(0.0) as usize;
        if rows > 0 {
            p.scroll = p.scroll.min(p.items.len().saturating_sub(rows)).clamp((p.selected + 1).saturating_sub(rows), p.selected.max((p.selected + 1).saturating_sub(rows)));
        }
        for (k, item) in p.items.iter().enumerate().skip(p.scroll).take(rows) {
            let row = Rect::new(r.x + 6.0, input.bottom() + 6.0 + (k - p.scroll) as f32 * PICK_ROW, r.w - 12.0, PICK_ROW);
            if k == p.selected {
                c.fill_rrect(row, 6.0, solid(t.accent, 90));
            } else if row.contains(self.mx, self.my) {
                c.fill_rrect(row, 6.0, t.wash(24));
            }
            let command = matches!(item.pick, crate::Pick::Command(_));
            let key_w = if command { c.text_width(&item.detail, 11.5, false) } else { 0.0 };
            let label = c.ellipsize(&item.label, 13.0, false, row.w - 24.0 - key_w);
            let w = c.text(row.x + 10.0, row.y + 19.0, &label, 13.0, false, t.text);
            if command {
                c.text(row.right() - 10.0 - key_w, row.y + 19.0, &item.detail, 11.5, false, t.text_dim);
            } else if !item.detail.is_empty() {
                let d = c.ellipsize(&item.detail, 11.5, false, (row.w - w - 34.0).max(0.0));
                c.text(row.x + 20.0 + w, row.y + 19.0, &d, 11.5, false, t.text_dim);
            }
            self.hits.push((format!("pick:{k}"), row));
        }
        self.palette = Some(p);
    }
    fn draw_menu(&mut self, c: &mut Canvas) {
        let Some(m) = &self.menu else { return };
        let (at, items) = (m.at, m.items.clone());
        let t = self.tokens.clone();
        let label = |cmd: Cmd| {
            let (title, keys) = commands::title(cmd);
            // out of the palette the category is dropped, except where the rest would not say what happens
            let short = if cmd == Cmd::Terminal { "Open Terminal Here" } else { title.split_once(": ").map_or(title, |x| x.1) };
            (short, keys)
        };
        let w = items.iter().map(|&i| c.text_width(label(i).0, 13.0, false) + c.text_width(label(i).1, 11.5, false) + 60.0).fold(180.0f32, f32::max);
        let h = items.len() as f32 * MENU_ROW + 10.0;
        let r = Rect::new(at.0.min(self.w - w - 6.0).max(6.0), at.1.min(self.h - h - 6.0).max(6.0), w, h);
        c.soft_shadow(r, 10.0, 18.0, 0.7);
        c.fill_rrect(r, 10.0, solid(t.opaque_surface, 255));
        c.stroke_rrect(r.inset(0.5), 10.0, 1.0, t.wash(60));
        for (k, &cmd) in items.iter().enumerate() {
            let row = Rect::new(r.x + 5.0, r.y + 5.0 + k as f32 * MENU_ROW, r.w - 10.0, MENU_ROW);
            if row.contains(self.mx, self.my) {
                c.fill_rrect(row, 6.0, solid(t.accent, 90));
            }
            let (title, keys) = label(cmd);
            c.text(row.x + 10.0, row.y + 20.0, title, 13.0, false, t.text);
            let kw = c.text_width(keys, 11.5, false);
            c.text(row.right() - 10.0 - kw, row.y + 20.0, keys, 11.5, false, t.text_dim);
            self.hits.push((format!("menu:{k}"), row));
        }
    }
    fn draw_dialog(&mut self, c: &mut Canvas) {
        if self.dialog.is_none() {
            return;
        }
        let t = self.tokens.clone();
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 100]);
        let Some(d) = &self.dialog else { return };
        let (title, detail, buttons, focused, danger) = (d.title.clone(), d.detail.clone(), d.buttons.clone(), d.focused, matches!(d.ask, Ask::Delete(_) | Ask::Overwrite(_)));
        let w = 440.0f32.min(self.w - 24.0);
        let r = Rect::new(((self.w - w) / 2.0).round(), ((self.h - 150.0) / 2.0).max(8.0).round(), w, 150.0);
        c.soft_shadow(r, 14.0, 28.0, 0.9);
        c.fill_rrect(r, 14.0, solid(t.opaque_surface, 255));
        c.stroke_rrect(r.inset(0.5), 14.0, 1.0, t.wash(60));
        let title = c.ellipsize(&title, 15.0, true, w - 40.0);
        c.text(r.x + 20.0, r.y + 36.0, &title, 15.0, true, t.text);
        let detail = c.ellipsize(&detail, 13.0, false, w - 40.0);
        c.text(r.x + 20.0, r.y + 64.0, &detail, 13.0, false, t.text_dim);
        let mut x = r.right() - 18.0;
        for (k, label) in buttons.iter().enumerate().rev() {
            let bw = (c.text_width(label, 13.0, true) + 28.0).max(84.0);
            x -= bw;
            let b = Rect::new(x, r.bottom() - 50.0, bw, 32.0);
            x -= 8.0;
            let primary = k == 0;
            let fill = if primary && danger { t.danger } else if primary { t.accent } else { t.wash(34) };
            c.fill_rrect(b, 8.0, fill);
            if k == focused {
                c.stroke_rrect(b.inset(-2.5), 10.0, 2.0, t.text);
            } else if b.contains(self.mx, self.my) {
                c.stroke_rrect(b.inset(0.5), 8.0, 1.0, t.wash(120));
            }
            let lw = c.text_width(label, 13.0, true);
            c.text(b.x + (bw - lw) / 2.0, b.y + 21.0, label, 13.0, true, if primary { t.accent_text } else { t.text });
            self.hits.push((format!("dlg:{label}"), b));
        }
    }

    // ------------------------------------------------------------------ pointer
    /// Wrapped rows are brought up to date before they are measured against.
    fn sync_layout(&mut self) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.layout();
        }
    }
    fn hit(&self, x: f32, y: f32) -> Option<String> {
        self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone())
    }
    pub(crate) fn moved(&mut self, x: f32, y: f32) {
        (self.mx, self.my) = (x, y);
        let Some(drag) = self.drag else { return };
        if let Drag::Field(name) = drag {
            return self.point_box(name, x, true);
        }
        self.sync_layout();
        let area = self.editor_area();
        match drag {
            Drag::Select | Drag::Lines(_) => {
                // dragging past the edge scrolls
                let (cw, lh) = self.cell;
                let tw = self.text_width_px();
                let gutter = self.gutter();
                let max = self.max_scroll();
                if let Some(t) = self.tab_mut() {
                    let dy = if y < area.y { y - area.y } else if y > area.bottom() { y - area.bottom() } else { 0.0 };
                    t.scroll.1 = (t.scroll.1 + dy.clamp(-3.0 * lh, 3.0 * lh)).clamp(0.0, max.1);
                    let left = area.x + gutter;
                    let dx = if x < left { x - left } else if x > left + tw { x - left - tw } else { 0.0 };
                    if matches!(drag, Drag::Select) {
                        t.scroll.0 = (t.scroll.0 + dx.clamp(-6.0 * cw, 6.0 * cw)).clamp(0.0, max.0);
                    }
                }
                let Some(at) = self.offset_under(x, y.clamp(area.y, area.bottom() - 1.0)) else { return };
                let Some(t) = self.tab_mut() else { return };
                let mut sels = t.ed.selections().to_vec();
                let p = t.ed.primary();
                let i = sels.iter().position(|s| *s == p).unwrap_or(0);
                sels[i] = match drag {
                    Drag::Lines(first) => {
                        let line = t.ed.line_of(at);
                        let next = |l: usize| if l + 1 < t.ed.line_count() { t.ed.line_start(l + 1) } else { t.ed.text().len() };
                        if line >= first { Sel::new(t.ed.line_start(first), next(line)) } else { Sel::new(next(first), t.ed.line_start(line)) }
                    }
                    _ => Sel::new(p.anchor, at),
                };
                t.ed.set_selections(sels, i);
            }
            Drag::Field(_) => {}
            Drag::VBar(grab) => {
                let max = self.max_scroll().1;
                if let Some(b) = self.vbar() {
                    let travel = (area.h - b.h).max(1.0);
                    if let Some(t) = self.tab_mut() {
                        t.scroll.1 = ((y - grab - area.y) / travel * max).clamp(0.0, max);
                    }
                }
            }
            Drag::HBar(grab) => {
                let max = self.max_scroll().0;
                let tw = self.text_width_px();
                let gutter = self.gutter();
                if let Some(b) = self.hbar() {
                    let travel = (tw - b.w).max(1.0);
                    if let Some(t) = self.tab_mut() {
                        t.scroll.0 = ((x - grab - area.x - gutter) / travel * max).clamp(0.0, max);
                    }
                }
            }
        }
    }
    /// Put the cursor of a one-line box where the pointer is (`extend`: keep the other end of the selection).
    fn point_box(&mut self, name: &'static str, x: f32, extend: bool) {
        let Some(line) = self.boxes.get(name).cloned() else { return };
        let e = match name {
            "searchbox" => Some(&mut self.search.what),
            "find:what" => self.find.as_mut().map(|f| &mut f.what),
            "find:with" => self.find.as_mut().map(|f| &mut f.with),
            _ => self.palette.as_mut().map(|p| &mut p.input),
        };
        let Some(e) = e else { return };
        let at = line.at(e.text(), x);
        let anchor = if extend { e.primary().anchor } else { at };
        e.select(anchor, at);
    }
    /// A press in a one-line box: the cursor there, or the word when pressed twice.
    fn press_box(&mut self, name: &'static str, x: f32, y: f32, m: Mods) {
        let twice = self.click_count(x, y) > 1;
        self.point_box(name, x, m.shift);
        if twice {
            let e = match name {
                "searchbox" => Some(&mut self.search.what),
                "find:what" => self.find.as_mut().map(|f| &mut f.what),
                "find:with" => self.find.as_mut().map(|f| &mut f.with),
                _ => self.palette.as_mut().map(|p| &mut p.input),
            };
            if let Some(e) = e {
                let at = e.primary().head;
                e.select_word(at);
            }
        } else {
            self.drag = Some(Drag::Field(name));
        }
    }
    /// Which click of a series this is (1, 2 or 3).
    fn click_count(&mut self, x: f32, y: f32) -> u8 {
        let n = match self.last_click {
            Some((t, px, py, n)) if t.elapsed() < Duration::from_millis(450) && (px - x).hypot(py - y) < 5.0 => n % 3 + 1,
            _ => 1,
        };
        self.last_click = Some((Instant::now(), x, y, n));
        n
    }
    pub(crate) fn pressed(&mut self, button: Button, x: f32, y: f32, m: Mods) {
        (self.mx, self.my) = (x, y);
        self.sync_layout();
        let hit = self.hit(x, y);
        let name = hit.as_deref().unwrap_or("");
        let index = |p: &str| name.strip_prefix(p).and_then(|k| k.parse::<usize>().ok());
        let tab_of = |app: &App, p: &str| name.strip_prefix(p).and_then(|k| k.parse::<u64>().ok()).and_then(|id| app.tabs.iter().position(|t| t.id == id));
        if let Button::Back | Button::Forward = button {
            if self.dialog.is_some() || self.palette.is_some() || self.menu.is_some() {
                if button == Button::Back {
                    self.handle_key(glass_ui::edit::Key::Escape, Mods::default());
                }
            } else {
                self.go_history(button == Button::Forward);
            }
            return;
        }
        if self.dialog.is_some() {
            if button == Button::Left {
                if let Some(label) = name.strip_prefix("dlg:") {
                    self.answer(label);
                }
            }
            return;
        }
        if let Some(menu) = self.menu.take() {
            if let Some(cmd) = index("menu:").and_then(|k| menu.items.get(k).copied()) {
                self.run_on(cmd, menu.target);
            }
            return;
        }
        if self.palette.is_some() {
            if let Some(k) = index("pick:") {
                if let Some(p) = self.palette.as_mut() {
                    p.selected = k;
                }
                self.accept();
            } else if name == "palette:input" {
                self.press_box("palette:input", x, y, m);
            } else if name != "palette" {
                self.palette = None;
            }
            return;
        }
        let area = self.editor_area();
        if button == Button::Middle {
            if let Some(i) = tab_of(self, "tab:").or_else(|| tab_of(self, "close:")) {
                self.close_tab(i);
            }
            return;
        }
        if button == Button::Right {
            let (items, target) = if let Some(i) = tab_of(self, "tab:").or_else(|| tab_of(self, "close:")) {
                self.activate(i);
                (vec![Cmd::Close, Cmd::CloseOthers, Cmd::CloseAll, Cmd::CopyPath, Cmd::RevealInFiles], self.tabs[i].path.clone())
            } else if self.side == Side::Explorer && x < self.side_width() && y > TABS_H && self.root.is_some() {
                match index("node:").and_then(|k| self.tree.get(k)).map(|r| r.path.clone()) {
                    Some(p) => {
                        self.tree_selected = Some(p.clone());
                        self.focus = Focus::Tree;
                        (vec![Cmd::NewFile, Cmd::NewFolder, Cmd::Rename, Cmd::Delete, Cmd::CopyPath, Cmd::RevealInFiles, Cmd::Terminal], Some(p))
                    }
                    None => (vec![Cmd::NewFile, Cmd::NewFolder, Cmd::CollapseFolders, Cmd::Terminal], self.root.clone()),
                }
            } else if area.contains(x, y) && !self.tabs.is_empty() && !name.starts_with("find:") {
                // right-clicking outside the selection moves the caret there first
                if let Some(at) = self.offset_under(x, y) {
                    if let Some(t) = self.tab_mut() {
                        if !t.ed.selections().iter().any(|s| s.start() <= at && at <= s.end() && !s.is_empty()) {
                            t.ed.click(at, false);
                        }
                    }
                }
                self.focus = Focus::Text;
                (vec![Cmd::Cut, Cmd::Copy, Cmd::Paste, Cmd::SelectAll, Cmd::AllOccurrences, Cmd::ToggleComment, Cmd::Palette], None)
            } else {
                return;
            };
            self.menu = Some(Menu { at: (x, y), items, target });
            return;
        }
        if button != Button::Left {
            return;
        }
        if self.md_button(name) {
            return;
        }
        let preview = self.preview_area();
        if preview.contains(x, y) && !name.starts_with("find:") {
            return self.preview_click(x, y);
        }
        match name {
            "newtab" => return self.new_file(),
            "sidebar" => return self.run(Cmd::ToggleSidebar),
            "side:explorer" => {
                self.side = Side::Explorer;
                self.focus = Focus::Text;
                return;
            }
            "side:search" => return self.open_search(),
            "openfolder" => return self.run(Cmd::OpenFolder),
            "tree:newfile" => return self.run(Cmd::NewFile),
            "tree:newfolder" => return self.run(Cmd::NewFolder),
            "tree:collapse" => return self.run(Cmd::CollapseFolders),
            "searchbox" => {
                self.focus = Focus::Search;
                return self.press_box("searchbox", x, y, m);
            }
            "stoggle:case" | "stoggle:word" | "stoggle:regex" => {
                self.focus = Focus::Search;
                return self.run(match name {
                    "stoggle:case" => Cmd::ToggleCase,
                    "stoggle:word" => Cmd::ToggleWord,
                    _ => Cmd::ToggleRegex,
                });
            }
            "find:panel" => return,
            "find:toggle" => {
                if let Some(f) = self.find.as_mut() {
                    f.replacing = !f.replacing;
                    if !f.replacing && self.focus == Focus::Replace {
                        self.focus = Focus::Find;
                    }
                }
                return;
            }
            "find:what" => {
                self.focus = Focus::Find;
                return self.press_box("find:what", x, y, m);
            }
            "find:with" => {
                self.focus = Focus::Replace;
                return self.press_box("find:with", x, y, m);
            }
            "find:case" | "find:word" | "find:regex" => {
                self.focus = Focus::Find;
                return self.run(match name {
                    "find:case" => Cmd::ToggleCase,
                    "find:word" => Cmd::ToggleWord,
                    _ => Cmd::ToggleRegex,
                });
            }
            "find:prev" => return self.find_step(true),
            "find:next" => return self.find_step(false),
            "find:close" => return self.close_find(),
            "find:one" => return self.replace_one(),
            "find:all" => return self.replace_all(),
            "st:position" => return self.run(Cmd::GotoLine),
            "st:eol" => return self.run(Cmd::ToggleEol),
            "st:language" => return self.run(Cmd::Language),
            "st:indent" => {
                // 4 spaces, 2 spaces, tabs
                let next = self.tab().map(|t| if t.ed.hard_tabs { Cmd::Spaces4 } else if t.ed.tab_width == 4 { Cmd::Spaces2 } else { Cmd::Tabs });
                if let Some(next) = next {
                    self.run(next);
                }
                return;
            }
            _ => {}
        }
        if let Some(i) = tab_of(self, "close:") {
            return self.close_tab(i);
        }
        if let Some(i) = tab_of(self, "tab:") {
            return self.activate(i);
        }
        if let Some(k) = index("node:") {
            if let Some((p, dir)) = self.tree.get(k).map(|r| (r.path.clone(), r.dir)) {
                self.tree_selected = Some(p.clone());
                if dir {
                    self.toggle_folder(&p);
                    self.focus = Focus::Tree;
                } else {
                    self.open(&p);
                }
            }
            return;
        }
        if let Some(f) = index("folder:").and_then(|k| self.prefs.folders.get(k).cloned()) {
            return if f.is_dir() { self.open_folder(&f) } else { self.say("That folder no longer exists") };
        }
        if let Some(path) = index("sfile:").and_then(|k| self.search.results.get(k)).map(|f| f.path.clone()) {
            if !self.search.collapsed.remove(&path) {
                self.search.collapsed.insert(path);
            }
            return;
        }
        if let Some((k, j)) = name.strip_prefix("shit:").and_then(|s| s.split_once(':')).and_then(|(a, b)| Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?))) {
            let found = self.search.results.get(k).and_then(|f| f.hits.get(j).map(|h| (f.path.clone(), h.line, h.column, h.text[h.mark.clone()].chars().count())));
            if let Some((path, line, column, len)) = found {
                self.open(&path);
                if self.tab().is_some_and(|t| t.path.as_ref() == Some(&path)) {
                    self.go_to(line, column, len);
                }
            }
            return;
        }
        if !area.contains(x, y) || self.tabs.is_empty() {
            return;
        }
        if x >= area.right() - BAR {
            if let Some(b) = self.vbar() {
                let grab = if y >= b.y && y <= b.bottom() { y - b.y } else { b.h / 2.0 };
                self.drag = Some(Drag::VBar(grab));
                self.moved(x, y);
            }
            return;
        }
        if let Some(b) = self.hbar() {
            if y >= b.y - 3.0 && x >= area.x + self.gutter() {
                let grab = if x >= b.x && x <= b.right() { x - b.x } else { b.w / 2.0 };
                self.drag = Some(Drag::HBar(grab));
                self.moved(x, y);
                return;
            }
        }
        self.focus = Focus::Text;
        self.sync_layout();
        let Some(at) = self.offset_under(x, y) else { return };
        let margin = x < area.x + self.gutter() - 6.0;
        let n = self.click_count(x, y);
        let Some(t) = self.tab_mut() else { return };
        if margin {
            let line = t.ed.line_of(at);
            let end = if line + 1 < t.ed.line_count() { t.ed.line_start(line + 1) } else { t.ed.text().len() };
            t.ed.select(t.ed.line_start(line), end);
            self.drag = Some(Drag::Lines(line));
        } else if m.alt {
            t.ed.add_caret(at);
        } else if n == 2 {
            t.ed.select_word(at);
        } else if n == 3 {
            t.ed.click(at, false);
            t.ed.select_line();
        } else {
            t.ed.click(at, m.shift);
            self.drag = Some(Drag::Select);
        }
    }
    pub(crate) fn scrolled(&mut self, lines: f32, sideways: f32, m: Mods) {
        self.sync_layout();
        if m.ctrl {
            if lines != 0.0 {
                self.run(if lines < 0.0 { Cmd::ZoomIn } else { Cmd::ZoomOut });
            }
            return;
        }
        if let Some(p) = self.palette.as_mut() {
            let n = p.items.len();
            if n > 0 {
                p.selected = (p.selected as f32 + lines.signum() * lines.abs().ceil()).clamp(0.0, (n - 1) as f32) as usize;
            }
            return;
        }
        if self.dialog.is_some() || self.menu.is_some() {
            return;
        }
        if self.mx < self.side_width() {
            match self.side {
                Side::Explorer => self.tree_scroll += lines * 3.0 * TREE_ROW,
                Side::Search => self.search.scroll += lines * 3.0 * TREE_ROW,
            }
            return;
        }
        if self.preview_area().contains(self.mx, self.my) {
            if let Some(m) = self.md.as_mut() {
                m.synced = false;
                m.scroll = (m.scroll + lines * 48.0).max(0.0);
            }
            return;
        }
        self.sync_preview();
        if self.my < TABS_H {
            self.tab_scroll = (self.tab_scroll + (lines + sideways) * 60.0).max(0.0);
            // scrolling the tab strip away from the active tab switches to the neighbour
            let n = self.tabs.len();
            if n > 1 {
                self.activate((self.active as isize + (lines + sideways).signum() as isize).clamp(0, n as isize - 1) as usize);
            }
            return;
        }
        let (cw, lh) = self.cell;
        let max = self.max_scroll();
        if let Some(t) = self.tab_mut() {
            t.follow = false;
            t.scroll.1 = (t.scroll.1 + lines * 3.0 * lh).clamp(0.0, max.1);
            t.scroll.0 = (t.scroll.0 + sideways * 6.0 * cw).clamp(0.0, max.0);
        }
    }
}
