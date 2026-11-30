//! Drawing the Files window.
use super::*;
use glass_ui::Canvas;

const FOLDER: [u8; 4] = [64, 156, 255, 255];
const FOLDER_TAB: [u8; 4] = [96, 190, 255, 255];

fn paper(c: &mut Canvas, r: Rect, accent: [u8; 4], tag: &str) {
    let body = Rect::new(r.x + r.w * 0.16, r.y + r.h * 0.04, r.w * 0.68, r.h * 0.92);
    c.fill_rrect(body, r.w * 0.1, [235, 240, 250, 255]);
    c.fill_poly(&[(body.right() - r.w * 0.2, body.y), (body.right(), body.y + r.h * 0.2), (body.right() - r.w * 0.2, body.y + r.h * 0.2)], [190, 200, 220, 255]);
    if tag.is_empty() || r.w < 40.0 {
        for k in 0..3 {
            let y = body.y + body.h * (0.45 + 0.17 * k as f32);
            c.line(body.x + body.w * 0.2, y, body.right() - body.w * 0.2, y, (r.w * 0.06).max(1.0), accent);
        }
    } else {
        let size = r.w * 0.16;
        let band = Rect::new(body.x, body.y + body.h * 0.55, body.w, size * 1.6);
        c.fill_rrect(band, 2.0, accent);
        let w = c.text_width(tag, size, true).min(band.w);
        c.text(band.x + (band.w - w) / 2.0, band.y + size * 1.2, tag, size, true, [255, 255, 255, 255]);
    }
}

/// The icon of an entry, filling `r`.
pub(crate) fn icon(c: &mut Canvas, r: Rect, e: &Entry) {
    // an icon the user chose for this item
    if let Some(choice) = glass_ui::glyphs::chosen(&e.path.display().to_string()) {
        if e.is_dir {
            glass_ui::glyphs::folder(c, r, &choice);
        } else {
            glass_ui::glyphs::tile(c, r.inset(r.w * 0.05), &choice);
        }
    } else if e.is_dir {
        c.fill_rrect(Rect::new(r.x + r.w * 0.05, r.y + r.h * 0.12, r.w * 0.42, r.h * 0.3), r.w * 0.08, FOLDER_TAB);
        c.fill_rrect(Rect::new(r.x + r.w * 0.05, r.y + r.h * 0.24, r.w * 0.9, r.h * 0.64), r.w * 0.12, FOLDER);
    } else {
        let name = std::path::Path::new(&e.name);
        let mime = glass_ui::mime::mime_of_name(&e.name);
        let ext = name.extension().map(|x| x.to_string_lossy().to_uppercase()).unwrap_or_default();
        let ext: String = ext.chars().take(4).collect();
        let (color, tag): ([u8; 4], &str) = if crate::archive::is_archive(name) {
            ([230, 160, 40, 255], &ext)
        } else {
            match mime.split('/').next().unwrap_or("") {
                "image" => ([60, 190, 140, 255], &ext),
                "video" => ([210, 80, 160, 255], &ext),
                "audio" => ([150, 110, 235, 255], &ext),
                _ if mime == "application/pdf" => ([230, 70, 70, 255], "PDF"),
                _ if e.is_exec => ([90, 110, 150, 255], "RUN"),
                _ => ([120, 130, 160, 255], ""),
            }
        };
        paper(c, r, color, tag);
    }
    if e.is_link {
        let s = (r.w * 0.34).max(8.0);
        let b = Rect::new(r.x, r.bottom() - s, s, s);
        c.fill_rrect(b, s * 0.25, [255, 255, 255, 255]);
        c.polyline(&[(b.x + s * 0.25, b.y + s * 0.75), (b.x + s * 0.72, b.y + s * 0.28)], (s * 0.14).max(1.0), [40, 50, 80, 255]);
        c.polyline(&[(b.x + s * 0.4, b.y + s * 0.28), (b.x + s * 0.72, b.y + s * 0.28), (b.x + s * 0.72, b.y + s * 0.6)], (s * 0.14).max(1.0), [40, 50, 80, 255]);
    }
}

fn chevron(c: &mut Canvas, cx: f32, cy: f32, col: [u8; 4]) {
    c.polyline(&[(cx - 3.5, cy - 2.0), (cx, cy + 2.0), (cx + 3.5, cy - 2.0)], 1.4, col);
}

impl Files {
    pub fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let (w, h) = (self.w, self.h);
        // Background: nothing (the shell's glass shows through) unless glass is off or contrast is maxed.
        let panel = if t.high_contrast {
            if t.dark { [0, 0, 0, 255] } else { [255, 255, 255, 255] }
        } else if t.opaque {
            t.opaque_surface
        } else {
            [0, 0, 0, 0]
        };
        c.clear();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, panel);
        self.hits.clear();
        self.draw_tabs(c);
        self.draw_toolbar(c);
        self.draw_commands(c);
        self.draw_sidebar(c);
        self.draw_header(c);
        self.draw_items(c);
        self.draw_preview(c);
        self.draw_status(c);
        self.draw_choosing(c);
        self.draw_jobs(c);
        self.draw_drag(c);
        self.draw_dialog(c);
        self.draw_overlays(c);
    }

    fn button(&mut self, c: &mut Canvas, r: Rect, label: &str, enabled: bool) -> bool {
        c.cursor_area(r, "pointer");
        let t = self.tokens.clone();
        let hov = enabled && r.contains(self.mx, self.my) && self.menu.is_none() && self.dialog.is_none();
        if hov {
            c.fill_rrect(r, 8.0, t.control_hover);
        }
        if enabled {
            self.hits.push((label.to_string(), r));
        }
        hov
    }
    fn draw_tabs(&mut self, c: &mut Canvas) {
        if self.tabs.len() < 2 {
            return;
        }
        let t = self.tokens.clone();
        let n = self.tabs.len() as f32;
        let tw = ((self.w - 60.0) / n).min(200.0).max(60.0);
        for k in 0..self.tabs.len() {
            let r = Rect::new(10.0 + k as f32 * (tw + 4.0), 6.0, tw, 28.0);
            let on = k == self.tab;
            c.fill_rrect(r, 8.0, if on { [t.accent[0], t.accent[1], t.accent[2], 80] } else { t.wash(if r.contains(self.mx, self.my) { 28 } else { 14 }) });
            let b = &self.tabs[k].b;
            let label = match &b.kind {
                Kind::Trash => "Trash".to_string(),
                Kind::Search(q) => format!("“{q}”"),
                Kind::Folder if b.dir == self.home => "Home".into(),
                Kind::Folder => b.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into()),
            };
            let label = c.ellipsize(&label, 12.5, on, tw - 36.0);
            c.text(r.x + 10.0, r.y + 19.0, &label, 12.5, on, t.text);
            self.hits.push((format!("tab:{k}"), r));
            let x = Rect::new(r.right() - 24.0, r.y + 4.0, 20.0, 20.0);
            if x.contains(self.mx, self.my) {
                c.fill_rrect(x, 6.0, t.wash(40));
            }
            c.text(x.x + 5.5, x.y + 15.0, "×", 15.0, false, t.text_dim);
            self.hits.push((format!("tabclose:{k}"), x));
        }
        let plus = Rect::new(10.0 + n * (tw + 4.0), 6.0, 28.0, 28.0);
        self.button(c, plus, "newtab", true);
        c.text(plus.x + 8.0, plus.y + 20.0, "+", 18.0, false, t.text);
    }
    fn draw_toolbar(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let top = self.tabs_h();
        let b = self.b();
        let (can_back, can_fwd, can_up) = (b.can_back(), b.can_forward(), b.dir.parent().is_some() || b.kind != Kind::Folder);
        for (k, (label, glyph, enabled)) in [("back", 0, can_back), ("forward", 1, can_fwd), ("up", 2, can_up)].into_iter().enumerate() {
            let r = Rect::new(10.0 + k as f32 * 36.0, top + 9.0, 32.0, 32.0);
            c.fill_rrect(r, 9.0, t.control_fill);
            self.button(c, r, label, enabled);
            let col = if enabled { t.text } else { t.wash(70) };
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            match glyph {
                0 => c.polyline(&[(cx + 3.5, cy - 6.5), (cx - 3.5, cy), (cx + 3.5, cy + 6.5)], 2.0, col),
                1 => c.polyline(&[(cx - 3.5, cy - 6.5), (cx + 3.5, cy), (cx - 3.5, cy + 6.5)], 2.0, col),
                _ => c.polyline(&[(cx - 6.5, cy + 3.0), (cx, cy - 4.0), (cx + 6.5, cy + 3.0)], 2.0, col),
            }
        }
        let sw = (self.w * 0.28).clamp(120.0, 250.0);
        let search = Rect::new(self.w - sw - 10.0, top + 9.0, sw, 32.0);
        let address = Rect::new(124.0, top + 9.0, (search.x - 132.0).max(60.0), 32.0);
        // the address bar: breadcrumbs, or the path as text while editing
        self.hits.push(("address".into(), address));
        if self.focus == Focus::Address {
            self.address.draw(c, address, &t, true, "Path");
        } else {
            c.fill_rrect(address, 9.0, t.wash(14));
            c.stroke_rrect(address.inset(0.5), 9.0, 1.0, t.wash(30));
            let crumbs = match &self.b().kind {
                Kind::Trash => vec![("Trash".to_string(), PathBuf::new())],
                _ => crumbs(&self.b().dir, &self.home),
            };
            let search_label = match &self.b().kind {
                Kind::Search(q) => Some(format!("Results for “{q}”")),
                _ => None,
            };
            let extra = search_label.as_ref().map(|s| c.text_width(s, 13.5, true) + 22.0).unwrap_or(0.0);
            let avail = (address.w - 24.0 - extra).max(40.0);
            let widths: Vec<f32> = crumbs.iter().map(|(n, _)| c.text_width(n, 13.5, true) + 22.0).collect();
            let mut first = 0;
            while first + 1 < crumbs.len() && widths[first..].iter().sum::<f32>() > avail {
                first += 1;
            }
            let mut x = address.x + 12.0;
            c.push_clip(address.inset(1.0));
            if first > 0 {
                c.text(x, address.y + 21.0, "…", 13.5, false, t.text_dim);
                x += 20.0;
            }
            for (i, (name, path)) in crumbs.iter().enumerate().skip(first) {
                let wd = c.text_width(name, 13.5, true);
                let r = Rect::new(x - 6.0, address.y + 3.0, wd + 12.0, 26.0);
                let last = i + 1 == crumbs.len() && search_label.is_none();
                if !path.as_os_str().is_empty() {
                    if r.contains(self.mx, self.my) && !last {
                        c.fill_rrect(r, 7.0, t.wash(24));
                    }
                    self.hits.push((format!("crumb:{}", path.display()), r));
                }
                c.text(x, address.y + 21.0, name, 13.5, last, if last { t.text } else { t.text_dim });
                x += wd;
                if i + 1 < crumbs.len() || search_label.is_some() {
                    c.text(x + 7.0, address.y + 21.0, "›", 13.5, false, t.text_dim);
                    x += 22.0;
                }
            }
            if let Some(s) = search_label {
                c.text(x, address.y + 21.0, &s, 13.5, true, t.text);
            }
            c.pop_clip();
        }
        // search: filters this folder as you type; Enter searches the folders below too
        self.hits.push(("search".into(), search));
        let mut field = self.search_text.clone();
        if self.focus != Focus::Search && !self.b().filter.is_empty() {
            let f = self.b().filter.clone();
            field.set(&f);
        }
        field.draw(c, search, &t, self.focus == Focus::Search, "Search");
        self.search_text.caret = field.caret.clone();
        if !field.text.is_empty() {
            let x = Rect::new(search.right() - 28.0, search.y + 4.0, 24.0, 24.0);
            c.fill_rrect(x, 6.0, if t.opaque { t.opaque_field } else { t.wash(18) });
            c.text(x.x + 7.0, x.y + 17.0, "×", 15.0, false, t.text);
            self.hits.push(("search clear".into(), x));
        }
    }
    fn draw_commands(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let top = self.tabs_h() + TOOLBAR_H;
        let some = !self.b().selected.is_empty();
        let sel = self.b().selection();
        let archives = some && sel.iter().all(|e| !e.is_dir && archive::is_archive(&e.path));
        // what is known: asking the system clipboard every frame would stall drawing
        let clip = self.clip.is_some();
        let in_trash = self.b().kind == Kind::Trash;
        let folder = self.here().is_some();
        // (label, enabled, drop-down, group start)
        let mut list: Vec<(&str, bool, bool, bool)> = if in_trash {
            vec![("Restore", some, false, false), ("Delete", some, false, false), ("Restore all", self.b().total() > 0, false, true), ("Empty Trash", self.b().total() > 0, false, false)]
        } else {
            vec![("New", folder, true, false), ("Cut", some, false, true), ("Copy", some, false, false), ("Paste", clip && folder, false, false), ("Rename", some, false, false), ("Delete", some, false, false)]
        };
        if archives {
            list.push(("Extract all", true, false, true));
        } else if some && !in_trash {
            list.push(("Compress", true, false, true));
        }
        if !self.undo.is_empty() {
            list.push(("Undo", true, false, true));
        }
        // "Sort by" and "View" sit at the right end, where a narrow window can never push them off
        let sort = self.b().sort;
        let key = match sort.key {
            crate::model::SortKey::Name => "Name",
            crate::model::SortKey::Size => "Size",
            crate::model::SortKey::Type => "Type",
            crate::model::SortKey::Modified => "Date",
        };
        let long = format!("Sort by: {key} {}", if sort.descending { "↓" } else { "↑" });
        let mut right = self.w - 8.0;
        for (hit, text) in [("View", "View"), ("Sort", long.as_str())] {
            // a short label when there is little room
            let text = if hit == "Sort" && self.w < 520.0 { "Sort by" } else { text };
            let bw = c.text_width(text, 13.0, false) + 34.0;
            right -= bw;
            let r = Rect::new(right, top + 5.0, bw, 30.0);
            self.button(c, r, &format!("cmd:{hit}"), true);
            c.text(r.x + 10.0, r.y + 20.0, text, 13.0, false, t.text);
            chevron(c, r.right() - 13.0, r.y + 16.0, t.text_dim);
            right -= 2.0;
        }
        let mut x = 10.0;
        for (label, enabled, drop, group) in list {
            let bw = c.text_width(label, 13.0, false) + if drop { 34.0 } else { 20.0 };
            if group {
                c.fill_rrect(Rect::new(x + 1.0, top + 9.0, 1.0, 22.0), 0.0, t.wash(30));
                x += 8.0;
            }
            if x + bw > right - 6.0 {
                break;
            }
            let r = Rect::new(x, top + 5.0, bw, 30.0);
            self.button(c, r, &format!("cmd:{label}"), enabled);
            c.text(r.x + 10.0, r.y + 20.0, label, 13.0, false, if enabled { t.text } else { t.wash(90) });
            if drop {
                chevron(c, r.right() - 13.0, r.y + 16.0, if enabled { t.text_dim } else { t.wash(70) });
            }
            x += bw + 2.0;
        }
        c.fill_rrect(Rect::new(0.0, top + COMMANDS_H - 1.0, self.w, 1.0), 0.0, t.wash(26));
    }
    fn draw_sidebar(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let sw = self.sidebar_w();
        if sw <= 0.0 {
            return;
        }
        let top = self.tabs_h() + TOOLBAR_H + COMMANDS_H;
        if t.opaque || t.high_contrast {
            c.fill_rrect(Rect::new(0.0, top, sw, self.h - top), 0.0, t.wash(10));
        }
        c.fill_rrect(Rect::new(sw - 1.0, top, 1.0, self.h - top), 0.0, t.wash(26));
        // (hit, label, path, icon kind, heading before)
        let mut items: Vec<(String, String, Option<PathBuf>, u8, Option<&str>)> = self.places.iter().map(|p| (format!("place:{}", p.path.display()), p.name.clone(), Some(p.path.clone()), 0, None)).collect();
        for (k, p) in self.pins.iter().enumerate() {
            items.push((format!("pin:{}", p.display()), p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), Some(p.clone()), 0, (k == 0).then_some("Pinned")));
        }
        items.push(("trash".into(), "Trash".into(), None, 1, Some("")));
        items.push(("place:/".into(), "File system".into(), Some("/".into()), 2, Some("Drives")));
        for d in &self.drives {
            items.push((format!("drive:{}", d.device), d.label.clone(), d.mounted.clone(), if d.removable { 3 } else { 2 }, None));
        }
        // fit them all: shorter rows in a short window
        let headings = items.iter().filter(|i| i.4.is_some()).count() as f32;
        let room = self.h - top - 12.0 - headings * 14.0;
        let row = (room / items.len() as f32).clamp(22.0, 32.0);
        c.push_clip(Rect::new(0.0, top, sw - 1.0, self.h - top));
        let mut y = top + 8.0;
        let in_trash = self.b().kind == Kind::Trash;
        for (hit, label, path, kind, heading) in items {
            if let Some(h) = heading {
                if h.is_empty() {
                    y += 8.0;
                } else {
                    c.text(18.0, y + 13.0, &h.to_uppercase(), 10.5, true, t.text_dim);
                    y += 18.0;
                }
            }
            let r = Rect::new(8.0, y, sw - 16.0, row - 2.0);
            let here = match kind {
                1 => in_trash,
                _ => self.b().kind == Kind::Folder && path.as_ref() == Some(&self.b().dir),
            };
            let target = matches!(&self.drag, Some(Drag::Items { .. })) && r.contains(self.mx, self.my);
            if here || target {
                c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], if target { 130 } else { 70 }]);
            } else if r.contains(self.mx, self.my) {
                c.fill_rrect(r, 8.0, t.wash(22));
            }
            let mid = r.y + r.h / 2.0;
            let ir = Rect::new(r.x + 8.0, mid - 9.0, 18.0, 18.0);
            match kind {
                1 => {
                    // a bin with a lid
                    c.fill_rrect(Rect::new(ir.x + 4.0, ir.y + 6.0, 10.0, 11.0), 2.0, [150, 165, 200, 255]);
                    c.fill_rrect(Rect::new(ir.x + 2.0, ir.y + 3.0, 14.0, 2.5), 1.2, [180, 195, 225, 255]);
                    c.fill_rrect(Rect::new(ir.x + 6.5, ir.y + 1.0, 5.0, 2.0), 1.0, [180, 195, 225, 255]);
                }
                2 | 3 => {
                    c.fill_rrect(Rect::new(ir.x + 1.0, ir.y + 4.0, 16.0, 11.0), 3.0, if kind == 3 { [90, 200, 150, 255] } else { [150, 160, 190, 255] });
                    c.fill_circle(ir.x + 13.0, ir.y + 11.5, 1.6, [30, 40, 60, 255]);
                }
                _ => {
                    c.fill_rrect(Rect::new(ir.x + 1.0, ir.y + 3.0, 7.0, 4.0), 1.5, FOLDER_TAB);
                    c.fill_rrect(Rect::new(ir.x + 1.0, ir.y + 5.0, 16.0, 11.0), 3.0, FOLDER);
                }
            }
            let dim = kind >= 2 && path.is_none();
            // only things you can pull out get an eject button (unmounting a fixed disk is in its menu)
            let eject = hit.starts_with("drive:") && kind == 3;
            let label = c.ellipsize(&label, 13.5, here, r.w - 40.0 - if eject { 24.0 } else { 0.0 });
            c.text(r.x + 36.0, mid + 4.8, &label, 13.5, here, if dim { t.text_dim } else { t.text });
            self.hits.push((hit.clone(), r));
            if eject {
                let e = Rect::new(r.right() - 24.0, mid - 11.0, 22.0, 22.0);
                if e.contains(self.mx, self.my) {
                    c.fill_rrect(e, 6.0, t.wash(40));
                }
                c.fill_poly(&[(e.x + 6.0, e.y + 12.0), (e.x + 11.0, e.y + 5.0), (e.x + 16.0, e.y + 12.0)], t.text_dim);
                c.fill_rrect(Rect::new(e.x + 6.0, e.y + 14.0, 10.0, 2.5), 1.0, t.text_dim);
                self.hits.push((format!("eject:{}", &hit[6..]), e));
            }
            y += row;
        }
        c.pop_clip();
    }
    fn columns_x(&self) -> (Option<f32>, Option<f32>, Option<f32>) {
        let l = self.list_rect();
        let (size, kind, date) = (self.w >= HIDE_SIZE_BELOW, self.w - self.preview_w() >= HIDE_TYPE_BELOW, self.w - self.preview_w() >= HIDE_MODIFIED_BELOW);
        let mut right = l.right() - 14.0;
        let date_x = date.then(|| {
            right -= 136.0;
            right
        });
        let kind_x = kind.then(|| {
            right -= 120.0;
            right
        });
        let size_x = size.then(|| {
            right -= 90.0;
            right
        });
        (size_x, kind_x, date_x)
    }
    /// Where the name column ends (details view).
    pub(crate) fn name_column_end(&self) -> f32 {
        let (size, kind, date) = self.columns_x();
        size.or(kind).or(date).map(|x| x - 10.0).unwrap_or(f32::MAX)
    }
    fn draw_header(&mut self, c: &mut Canvas) {
        if self.view != View::Details {
            return;
        }
        let t = self.tokens.clone();
        let l = self.list_rect();
        let top = l.y - HEADER_H;
        let (size_x, kind_x, date_x) = self.columns_x();
        let sort = self.b().sort;
        let cols = [("Name", Some(l.x + 48.0), SortKey::Name), ("Size", size_x, SortKey::Size), ("Type", kind_x, SortKey::Type), ("Modified", date_x, SortKey::Modified)];
        let mut edges: Vec<f32> = cols.iter().filter_map(|c| c.1).collect();
        edges.push(l.right());
        let mut k = 0;
        for (name, x, key) in cols {
            let Some(x) = x else { continue };
            let r = Rect::new(x - 8.0, top + 2.0, edges[k + 1] - x, HEADER_H - 4.0);
            k += 1;
            self.button(c, r, &format!("col:{name}"), true);
            let label = if name == "Modified" && self.b().kind == Kind::Trash { "Deleted" } else { name };
            let w = c.text(x, top + 19.0, label, 12.0, sort.key == key, t.text_dim);
            if sort.key == key {
                let (cx, cy) = (x + w + 10.0, top + 15.0);
                let d = if sort.descending { 1.0 } else { -1.0 };
                c.polyline(&[(cx - 3.5, cy - 1.8 * d), (cx, cy + 1.8 * d), (cx + 3.5, cy - 1.8 * d)], 1.4, t.text);
            }
        }
        c.fill_rrect(Rect::new(l.x, top + HEADER_H - 1.0, l.w, 1.0), 0.0, t.wash(18));
    }
    fn draw_items(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let l = self.list_rect();
        let n = self.b().visible().len();
        let scroll = self.t().scroll;
        let (first, last) = match self.view {
            View::Details => ((scroll / ROW_H).floor() as usize, (((scroll + l.h) / ROW_H).ceil() as usize).min(n)),
            View::Grid => {
                let cols = self.columns();
                (((scroll - 8.0) / CELL_H).floor().max(0.0) as usize * cols, ((((scroll + l.h) / CELL_H).ceil() as usize) * cols).min(n))
            }
        };
        let rows: Vec<(usize, Entry)> = self.b().visible().into_iter().enumerate().skip(first).take(last.saturating_sub(first)).map(|(i, e)| (i, e.clone())).collect();
        let cut: Vec<PathBuf> = self.clip.as_ref().filter(|c| c.cut).map(|c| c.paths.clone()).unwrap_or_default();
        let target = match &self.drag {
            Some(Drag::Items { paths, x, y }) => match self.drop_target(*x, *y) {
                Some(DropTarget::Folder(d)) if !paths.contains(&d) => Some(d),
                _ => None,
            },
            _ => None,
        };
        let (size_x, kind_x, date_x) = self.columns_x();
        c.push_clip(l);
        for (i, e) in rows {
            let r = self.row_rect(i);
            let selected = self.b().selected.contains(&e.path);
            let cursor = i == self.b().sel && !self.b().selected.is_empty();
            let hov = r.contains(self.mx, self.my) && l.contains(self.mx, self.my) && self.menu.is_none() && self.dialog.is_none();
            if selected {
                c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], 74]);
                c.stroke_rrect(r.inset(0.5), 8.0, 1.0, [t.accent[0], t.accent[1], t.accent[2], if cursor { 220 } else { 130 }]);
            } else if hov {
                c.fill_rrect(r, 8.0, t.wash(20));
            }
            if target.as_ref() == Some(&e.path) {
                c.stroke_rrect(r.inset(0.5), 8.0, 2.0, t.accent);
            }
            let faded = cut.contains(&e.path);
            let name_col = if faded { t.text_dim } else { t.text };
            match self.view {
                View::Details => {
                    icon(c, Rect::new(r.x + 10.0, r.y + 4.0, 20.0, 20.0), &e);
                    let name_right = size_x.or(kind_x).or(date_x).map(|x| x - 12.0).unwrap_or(r.right() - 8.0);
                    let searching = matches!(self.b().kind, Kind::Search(_));
                    let mut avail = name_right - r.x - 40.0;
                    if searching {
                        avail *= 0.55;
                    }
                    let label = c.ellipsize(&e.name, 13.5, false, avail);
                    let w = c.text(r.x + 40.0, r.y + 19.0, &label, 13.5, false, name_col);
                    if searching {
                        let dir = e.path.parent().map(|p| p.strip_prefix(&self.b().dir).map(|p| p.display().to_string()).unwrap_or_else(|_| p.display().to_string())).unwrap_or_default();
                        let dir = c.ellipsize(&dir, 11.5, false, name_right - r.x - 60.0 - w);
                        c.text(r.x + 52.0 + w, r.y + 19.0, &dir, 11.5, false, t.text_dim);
                    }
                    if let Some(x) = size_x {
                        let s = if e.is_dir { "—".to_string() } else { human_size(e.size) };
                        c.text(x, r.y + 19.0, &s, 12.0, false, t.text_dim);
                    }
                    if let Some(x) = kind_x {
                        let s = c.ellipsize(&type_name(&e), 12.0, false, 108.0);
                        c.text(x, r.y + 19.0, &s, 12.0, false, t.text_dim);
                    }
                    if let Some(x) = date_x {
                        let when = e.trashed.as_ref().map(|i| i.deleted.replace('T', " ").chars().take(16).collect()).unwrap_or_else(|| human_time(e.modified));
                        c.text(x, r.y + 19.0, &when, 12.0, false, t.text_dim);
                    }
                }
                View::Grid => {
                    let art = Rect::new(r.x + (r.w - 72.0) / 2.0, r.y + 8.0, 72.0, 72.0);
                    let picture = !e.is_dir && matches!(glass_ui::mime::mime_of_name(&e.name).split('/').next(), Some("image") | Some("video"));
                    let side = (72.0 * c.scale()) as u32;
                    match picture.then(|| self.thumbnail(&e.path, side)).flatten() {
                        Some(pm) => c.draw_image_k(art.x, art.y, &pm, art.w * c.scale() / pm.width() as f32, 8.0),
                        None => icon(c, art, &e),
                    }
                    // up to two lines of name
                    let max = r.w - 10.0;
                    let mut first_line = e.name.clone();
                    let mut second = String::new();
                    if c.text_width(&first_line, 12.0, false) > max {
                        let chars: Vec<char> = e.name.chars().collect();
                        let mut cut_at = chars.len();
                        while cut_at > 1 && c.text_width(&chars[..cut_at].iter().collect::<String>(), 12.0, false) > max {
                            cut_at -= 1;
                        }
                        // break at a space or dash where there is one
                        if let Some(k) = chars[..cut_at].iter().rposition(|&ch| ch == ' ' || ch == '-' || ch == '_').filter(|&k| k > cut_at / 2) {
                            cut_at = k + 1;
                        }
                        first_line = chars[..cut_at].iter().collect();
                        second = c.ellipsize(&chars[cut_at..].iter().collect::<String>(), 12.0, false, max);
                    }
                    for (k, line) in [first_line, second].iter().enumerate() {
                        let w = c.text_width(line, 12.0, false);
                        c.text(r.x + (r.w - w) / 2.0, r.y + 98.0 + k as f32 * 15.0, line, 12.0, false, name_col);
                    }
                }
            }
        }
        if n == 0 {
            let msg = match (&self.b().error, &self.b().kind) {
                (Some(e), _) => format!("Can't open this folder: {e}"),
                (None, _) if !self.b().filter.is_empty() => format!("No matches for “{}” here. Press Enter to search the folders below.", self.b().filter),
                (None, Kind::Search(_)) if self.t().searching => "Searching…".into(),
                (None, Kind::Search(q)) => format!("Nothing found for “{q}”"),
                (None, Kind::Trash) => "The Trash is empty".into(),
                (None, Kind::Folder) => "This folder is empty".into(),
            };
            let msg = c.ellipsize(&msg, 14.0, false, l.w - 48.0);
            c.text(l.x + 24.0, l.y + 40.0, &msg, 14.0, false, t.text_dim);
        }
        // the selection rectangle
        if let Some(Drag::Band { x, y, .. }) = &self.drag {
            let sy = y - self.t().scroll + l.y;
            let band = Rect::new(x.min(self.mx), sy.min(self.my), (self.mx - x).abs(), (self.my - sy).abs());
            if band.w > 2.0 || band.h > 2.0 {
                c.fill_rrect(band, 2.0, [t.accent[0], t.accent[1], t.accent[2], 40]);
                c.stroke_rrect(band.inset(0.5), 2.0, 1.0, t.accent);
            }
        }
        c.pop_clip();
        let max = self.max_scroll();
        if max > 0.0 {
            let active = matches!(self.drag, Some(Drag::Scrollbar)) || (self.mx >= l.right() - 14.0 && l.contains(self.mx, self.my));
            let w = if active { 8.0 } else { 5.0 };
            let th = (l.h * l.h / (l.h + max)).max(30.0);
            c.fill_rrect(Rect::new(l.right() - w - 3.0, l.y + (l.h - th) * self.t().scroll / max, w, th), w / 2.0, t.wash(if active { 180 } else { 110 }));
        }
    }
    fn draw_preview(&mut self, c: &mut Canvas) {
        let pw = self.preview_w();
        if pw <= 0.0 {
            return;
        }
        let t = self.tokens.clone();
        let top = self.tabs_h() + TOOLBAR_H + COMMANDS_H;
        let r = Rect::new(self.w - pw, top, pw, self.h - top - STATUS_H - self.choose_h());
        c.fill_rrect(Rect::new(r.x, r.y, 1.0, r.h), 0.0, t.wash(26));
        let sel = self.b().selection();
        c.push_clip(r);
        let x = r.x + 16.0;
        match sel.as_slice() {
            [] => {
                c.text(x, r.y + 36.0, "Select a file to see it here", 13.0, false, t.text_dim);
            }
            [e] => {
                let e = e.clone();
                let mime = glass_ui::mime::mime_of(&e.path);
                let art = Rect::new(x, r.y + 16.0, pw - 32.0, 150.0);
                let side = (art.w.min(art.h) * c.scale()) as u32;
                let picture = !e.is_dir && matches!(mime.split('/').next(), Some("image") | Some("video"));
                let text = !e.is_dir && (mime.starts_with("text/") || ["application/json", "application/x-shellscript", "application/xml", "application/toml"].contains(&mime.as_str()));
                match picture.then(|| self.thumbnail(&e.path, side)).flatten() {
                    Some(pm) => {
                        let s = art.w.min(art.h);
                        c.draw_image_k(art.x + (art.w - s) / 2.0, art.y, &pm, s * c.scale() / pm.width() as f32, 10.0)
                    }
                    None if text => {
                        if self.preview_text.as_ref().is_none_or(|(p, _)| p != &e.path) {
                            let mut buf = vec![0u8; 4096];
                            let n = std::fs::File::open(&e.path).and_then(|mut f| std::io::Read::read(&mut f, &mut buf)).unwrap_or(0);
                            let lines = String::from_utf8_lossy(&buf[..n]).lines().take(11).map(|l| l.replace('\t', "    ")).collect();
                            self.preview_text = Some((e.path.clone(), lines));
                        }
                        c.fill_rrect(art, 10.0, t.wash(14));
                        c.push_clip(art.inset(8.0));
                        for (k, line) in self.preview_text.as_ref().map(|p| p.1.clone()).unwrap_or_default().iter().enumerate() {
                            let line: String = line.chars().take(80).collect();
                            c.text(art.x + 10.0, art.y + 20.0 + k as f32 * 13.0, &line, 10.5, false, t.text);
                        }
                        c.pop_clip();
                    }
                    None => icon(c, Rect::new(art.x + (art.w - 100.0) / 2.0, art.y + 20.0, 100.0, 100.0), &e),
                }
                let mut y = r.y + 192.0;
                let name = c.ellipsize(&e.name, 15.0, true, pw - 32.0);
                c.text(x, y, &name, 15.0, true, t.text);
                y += 24.0;
                let mut facts = vec![("Type", type_name(&e))];
                if !e.is_dir {
                    facts.push(("Size", human_size(e.size)));
                }
                facts.push(("Modified", human_time(e.modified)));
                for (k, v) in facts {
                    c.text(x, y, k, 11.5, false, t.text_dim);
                    let v = c.ellipsize(&v, 12.5, false, pw - 110.0);
                    c.text(x + 76.0, y, &v, 12.5, false, t.text);
                    y += 20.0;
                }
            }
            many => {
                let size: u64 = many.iter().map(|e| e.size).sum();
                c.text(x, r.y + 36.0, &format!("{} selected", ops::count(many.len())), 15.0, true, t.text);
                c.text(x, r.y + 58.0, &format!("Files: {}", human_size(size)), 12.5, false, t.text_dim);
            }
        }
        c.pop_clip();
    }
    fn draw_status(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let sw = self.sidebar_w();
        let (w, sy) = (self.w, self.h - STATUS_H);
        c.fill_rrect(Rect::new(sw, sy, w - sw, 1.0), 0.0, t.wash(26));
        let shown = self.b().visible().len();
        let mut left = if shown == self.b().total() { ops::count(shown) } else { format!("{shown} of {}", ops::count(self.b().total())) };
        let sel = self.b().selection();
        if !sel.is_empty() {
            let size: u64 = sel.iter().map(|e| e.size).sum();
            left += &format!(" · {} selected", sel.len());
            if sel.iter().any(|e| !e.is_dir) {
                left += &format!(" · {}", human_size(size));
            }
        }
        if self.t().searching {
            left += " · searching…";
        }
        if let Some(s) = &self.status {
            left = s.clone();
        }
        let right = disk_space(&self.b().dir).filter(|_| self.b().kind == Kind::Folder).map(|(free, total)| format!("{} free of {}", human_size(free), human_size(total))).unwrap_or_default();
        let rw = c.text_width(&right, 12.0, false);
        let room = w - sw - 32.0 - if rw > 0.0 && w - sw > 420.0 { rw + 24.0 } else { 0.0 };
        let left = c.ellipsize(&left, 12.0, false, room);
        c.text(sw + 16.0, sy + 19.0, &left, 12.0, false, t.text_dim);
        if rw > 0.0 && w - sw > 420.0 {
            c.text(w - rw - 16.0, sy + 19.0, &right, 12.0, false, t.text_dim);
        }
    }
    /// Cards for running operations, bottom right. Quick ones never show.
    fn draw_jobs(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        // one waiting for an answer shows its question instead
        let show: Vec<usize> = (0..self.jobs.len()).filter(|&k| (self.synchronous || self.jobs[k].started.elapsed().as_millis() > 400) && self.jobs[k].job.shared.0.lock().unwrap().question.is_none()).collect();
        let jw = 330.0f32.min(self.w - 20.0);
        let mut y = self.h - STATUS_H - self.choose_h() - 8.0;
        for k in show.into_iter().rev().take(3) {
            let p = self.jobs[k].job.shared.0.lock().unwrap().progress.clone();
            let r = Rect::new(self.w - jw - 12.0, y - 78.0, jw, 74.0);
            y -= 82.0;
            c.soft_shadow(r, 12.0, 16.0, 0.6);
            c.fill_rrect(r, 12.0, if t.dark { [t.opaque_card[0], t.opaque_card[1], t.opaque_card[2], 245] } else { [250, 250, 253, 248] });
            let title = c.ellipsize(self.jobs[k].job.title.trim_end_matches('\u{200b}'), 13.0, true, jw - 90.0);
            c.text(r.x + 14.0, r.y + 22.0, &title, 13.0, true, t.text);
            let frac = if p.total_bytes > 0 { p.done_bytes as f32 / p.total_bytes as f32 } else if p.total_items > 0 { p.done_items as f32 / p.total_items as f32 } else { 0.0 }.clamp(0.0, 1.0);
            let bar = Rect::new(r.x + 14.0, r.y + 34.0, jw - 28.0, 6.0);
            c.fill_rrect(bar, 3.0, t.wash(30));
            c.fill_rrect(Rect::new(bar.x, bar.y, (bar.w * frac).max(6.0), bar.h), 3.0, t.accent);
            let detail = if p.total_bytes > 0 {
                format!("{} of {} · {}", human_size(p.done_bytes), human_size(p.total_bytes), p.current)
            } else if p.total_items > 0 {
                format!("{} of {} · {}", p.done_items, p.total_items, p.current)
            } else {
                "Preparing…".into()
            };
            let detail = c.ellipsize(&detail, 11.5, false, jw - 28.0);
            c.text(r.x + 14.0, r.y + 60.0, &detail, 11.5, false, t.text_dim);
            let stop = Rect::new(r.right() - 66.0, r.y + 8.0, 54.0, 22.0);
            c.fill_rrect(stop, 7.0, t.control_fill);
            c.text(stop.x + 13.0, stop.y + 15.0, "Stop", 12.0, true, t.text);
            self.hits.push((format!("stop job:{k}"), stop));
        }
    }
    fn draw_drag(&mut self, c: &mut Canvas) {
        if let (Some((x, y)), None) = (self.incoming, &self.drag) {
            let verb = match self.drop_target(x, y) {
                Some(DropTarget::Trash) => "Move to Trash",
                Some(DropTarget::Folder(_)) => "Drop here",
                None => return,
            };
            let w = c.text_width(verb, 12.5, true) + 24.0;
            let r = Rect::new((x + 14.0).min(self.w - w - 4.0), (y + 14.0).min(self.h - 32.0), w, 28.0);
            let accent = self.tokens.accent;
            c.soft_shadow(r, 8.0, 12.0, 0.6);
            c.fill_rrect(r, 8.0, [accent[0], accent[1], accent[2], 235]);
            c.text(r.x + 12.0, r.y + 18.0, verb, 12.5, true, [255, 255, 255, 255]);
            return;
        }
        let Some(Drag::Items { paths, x, y }) = self.drag.clone() else { return };
        let t = self.tokens.clone();
        let label = match paths.as_slice() {
            [p] => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            many => ops::count(many.len()),
        };
        let verb = match self.drop_target(x, y) {
            Some(DropTarget::Trash) => "Move to Trash",
            Some(DropTarget::Folder(_)) => "Move here (Ctrl copies)",
            None => "",
        };
        let label = c.ellipsize(&label, 12.5, true, 200.0);
        let w = c.text_width(&label, 12.5, true).max(c.text_width(verb, 11.0, false)) + 24.0;
        let r = Rect::new((x + 14.0).min(self.w - w - 4.0), (y + 14.0).min(self.h - 44.0), w, if verb.is_empty() { 28.0 } else { 42.0 });
        c.soft_shadow(r, 8.0, 12.0, 0.6);
        c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], 235]);
        c.text(r.x + 12.0, r.y + 18.0, &label, 12.5, true, [255, 255, 255, 255]);
        if !verb.is_empty() {
            c.text(r.x + 12.0, r.y + 33.0, verb, 11.0, false, [235, 240, 255, 255]);
        }
    }
}
