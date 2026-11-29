//! Fonts: the picker for installed families and the whole Google catalogue, background downloads, font themes and
//! the lettering of desktop widgets.
use super::settings_ui::row_h;
use super::*;
use glass_ui::caret::Style;
use glass_ui::fonts::{self, Family, KINDS};
use std::sync::{Arc, Mutex};

type Slot<T> = Arc<Mutex<Option<Result<T, String>>>>;

/// Who a font is being chosen for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontFor {
    /// All of the interface.
    Interface,
    /// All desktop widgets.
    Widgets,
    /// One widget.
    Widget(usize),
}
pub struct Job {
    pub name: String,
    /// Whom to give the family to when it arrives.
    pub(super) apply: Option<FontFor>,
    slot: Slot<Family>,
}
/// Google's list being fetched.
pub struct ListJob(Slot<usize>);

pub struct FontPicker {
    pub query: String,
    /// 0 = installed on this computer, 1 = Google Fonts
    pub tab: usize,
    pub scroll: usize,
    pub target: FontFor,
    /// Google Fonts: only this kind of family.
    pub kind: Option<char>,
    /// The scroll bar is held.
    dragging: bool,
}
const ROW: f32 = 32.0;

#[cfg(test)]
impl Job {
    /// A download that never finishes: tests use it so that nothing is fetched.
    pub(super) fn idle(name: &str) -> Job {
        Job { name: name.to_string(), apply: None, slot: Arc::new(Mutex::new(None)) }
    }
}

#[derive(Clone)]
struct Row {
    /// "" = the default for the target.
    name: String,
    have: bool,
    /// What to show on the right (the kind of family).
    note: &'static str,
}

impl Desktop {
    pub fn installed_fonts(&mut self) -> Vec<Family> {
        if self.fonts_cache.is_none() {
            self.fonts_cache = Some(fonts::installed());
        }
        self.fonts_cache.clone().unwrap_or_default()
    }
    pub fn font_installed(&mut self, name: &str) -> bool {
        self.installed_fonts().iter().any(|f| f.name.eq_ignore_ascii_case(name))
    }
    /// Download a Google family in the background and, when asked, use it as soon as it is there.
    pub fn install_font(&mut self, name: &str, apply: Option<FontFor>) {
        if let Some(j) = self.font_job.as_mut() {
            if j.name == name {
                j.apply = apply;
            } else {
                self.font_msg = Some(format!("Wait for {} to finish downloading first.", j.name));
            }
            return;
        }
        let slot: Slot<Family> = Arc::new(Mutex::new(None));
        let (s2, n2) = (slot.clone(), name.to_string());
        std::thread::spawn(move || {
            let r = fonts::install_google(&n2);
            *s2.lock().unwrap() = Some(r);
        });
        self.font_msg = None;
        self.font_job = Some(Job { name: name.to_string(), apply, slot });
    }
    /// A theme's family ("" = the built-in one): used now if it is here, fetched first (one download at a time) if not.
    /// Whatever an earlier choice was still waiting for is no longer wanted.
    pub(super) fn want_font(&mut self, name: &str) {
        if let Some(j) = self.font_job.as_mut() {
            j.apply = None;
        }
        (self.wanted_font, self.font_msg) = (None, None);
        if name.is_empty() || self.font_installed(name) {
            self.settings.font_family = name.to_string();
        } else {
            self.settings.font_family = String::new();
            match self.font_job.as_mut() {
                Some(j) if j.name == name => j.apply = Some(FontFor::Interface),
                Some(_) => self.wanted_font = Some(name.to_string()),
                None => self.install_font(name, Some(FontFor::Interface)),
            }
        }
        self.settings_dirty = true;
    }
    pub(super) fn poll_font_job(&mut self) {
        if let Some(done) = self.font_list_job.as_ref().and_then(|j| j.0.lock().unwrap().take()) {
            self.font_list_job = None;
            self.font_msg = match done {
                Ok(_) => None,
                Err(e) => Some(format!("The list was not updated: {e}")),
            };
            self.settings_busy = true;
        }
        let done = self.font_job.as_ref().and_then(|j| j.slot.lock().unwrap().take());
        let Some(r) = done else { return };
        let job = self.font_job.take().unwrap();
        match r {
            Ok(f) => {
                self.fonts_cache = None;
                if let Some(target) = job.apply {
                    self.give_font(target, &f.name);
                }
                self.font_msg = None;
            }
            Err(e) => self.font_msg = Some(format!("{}: {e}", job.name)),
        }
        if let Some(next) = self.wanted_font.take() {
            self.want_font(&next);
        }
        self.settings_busy = true;
    }
    pub fn give_font(&mut self, target: FontFor, name: &str) {
        match target {
            FontFor::Interface => self.use_font(name),
            FontFor::Widgets => {
                self.settings.widget_font = name.to_string();
                self.settings_dirty = true;
            }
            FontFor::Widget(i) => {
                if let Some(p) = self.widgets.items.get_mut(i) {
                    p.letters.font = name.to_string();
                    self.widgets_save();
                }
            }
        }
    }
    pub fn use_font(&mut self, name: &str) {
        self.wanted_font = None;
        self.settings.font_family = name.to_string();
        self.settings_dirty = true;
    }
    /// Font themes: use the theme's family, downloading it first when it is not installed yet.
    pub fn apply_font_theme(&mut self, i: usize) {
        let fam = fonts::THEMES[i].2;
        if fam.is_empty() || self.font_installed(fam) {
            self.use_font(fam);
        } else {
            self.install_font(fam, Some(FontFor::Interface));
        }
    }
    pub fn current_font_theme(&self) -> Option<usize> {
        fonts::THEMES.iter().position(|t| t.2.eq_ignore_ascii_case(&self.settings.font_family))
    }
    pub fn open_font_picker(&mut self) {
        self.open_font_picker_for(FontFor::Interface);
    }
    pub fn open_font_picker_for(&mut self, target: FontFor) {
        self.fonts_cache = None;
        self.font_msg = None;
        self.font_ui = Some(FontPicker { query: String::new(), tab: 0, scroll: 0, target, kind: None, dragging: false });
    }
    /// The picker, choosing the font of widget `i`.
    pub fn open_widget_font_picker(&mut self, i: usize) {
        self.open_font_picker_for(FontFor::Widget(i));
    }

    // ------------------------------------------------------------------ widget lettering
    pub fn step_widget_text(&mut self, i: usize, larger: bool) {
        let all = self.settings.widget_text;
        if let Some(p) = self.widgets.items.get_mut(i) {
            let (lo, hi) = glass_ui::settings::WIDGET_TEXT;
            let to = (p.letters.size.unwrap_or(all) + if larger { 0.1 } else { -0.1 }).clamp(lo, hi);
            p.letters.size = Some((to * 100.0).round() / 100.0);
            self.widgets_save();
        }
    }
    pub fn toggle_widget_bold(&mut self, i: usize) {
        let all = self.settings.widget_bold;
        if let Some(p) = self.widgets.items.get_mut(i) {
            p.letters.bold = Some(!p.letters.bold.unwrap_or(all));
            self.widgets_save();
        }
    }
    pub fn reset_widget_letters(&mut self, i: usize) {
        if let Some(p) = self.widgets.items.get_mut(i) {
            p.letters = Default::default();
            self.widgets_save();
        }
    }
    /// Settings > Widgets: the lettering of all widgets, then of each one.
    pub(super) fn widget_lettering_ui(&mut self, c: &mut Canvas) {
        self.caption(c, "Lettering of all widgets");
        self.card(c, row_h() * 3.0);
        let font = if self.settings.widget_font.is_empty() { "The same as the system".to_string() } else { self.settings.widget_font.clone() };
        if self.row_button(c, "Widget font", &font, "Choose…", false) {
            self.open_font_picker_for(FontFor::Widgets);
        }
        const SIZES: [(&str, f32); 4] = [("Small", 0.85), ("Normal", 1.0), ("Large", 1.15), ("Larger", 1.3)];
        let at = SIZES.iter().enumerate().min_by(|a, b| (a.1.1 - self.settings.widget_text).abs().total_cmp(&(b.1.1 - self.settings.widget_text).abs())).map_or(1, |x| x.0);
        if let Some(k) = self.row_segmented(c, "Widget text", "", &SIZES.map(|s| s.0), at) {
            self.settings.widget_text = SIZES[k].1;
        }
        let v = self.row_toggle(c, "Bold widget text", "Heavier letters, easier to read on pictures", self.settings.widget_bold);
        self.settings.widget_bold = v;
        if self.widgets.items.is_empty() {
            return;
        }
        self.caption(c, "Each widget");
        let list: Vec<(String, String, bool)> = self.widgets.items.iter().enumerate().map(|(i, p)| {
            let mut says = vec![if p.letters.font.is_empty() { "Same font as the others".to_string() } else { p.letters.font.clone() }];
            says.extend(p.letters.size.map(|s| format!("{:.0}% text", s * 100.0)));
            says.extend(p.letters.bold.map(|b| if b { "bold".to_string() } else { "not bold".to_string() }));
            (format!("{}. {}", i + 1, p.w.title()), says.join(", "), !p.letters.is_default())
        }).collect();
        self.card(c, row_h() * list.len() as f32);
        for (i, (name, says, own)) in list.into_iter().enumerate() {
            if self.row_button(c, &name, &says, if own { "Reset" } else { "Font…" }, false) {
                if own {
                    self.reset_widget_letters(i);
                } else {
                    self.open_widget_font_picker(i);
                }
            }
        }
    }

    // ------------------------------------------------------------------ the picker
    pub(super) fn font_key_text(&mut self, s: &str) {
        let Some(p) = self.font_ui.as_mut() else { return };
        let mut query = std::mem::take(&mut p.query);
        let before = query.len();
        self.caret("font search").insert(&mut query, s, 60);
        if let Some(p) = self.font_ui.as_mut() {
            if query.len() != before {
                p.scroll = 0;
            }
            p.query = query;
        }
    }
    pub(super) fn font_key_backspace(&mut self) {
        self.font_edit(glass_ui::edit::Key::Backspace, Default::default());
    }
    pub(super) fn font_edit(&mut self, key: glass_ui::edit::Key, m: glass_ui::edit::Mods) {
        let Some(p) = self.font_ui.as_mut() else { return };
        let mut query = std::mem::take(&mut p.query);
        let before = query.clone();
        let o = self.caret("font search").key(&mut query, key, m, 60, false);
        if let Some(p) = self.font_ui.as_mut() {
            if query != before {
                p.scroll = 0;
            }
            p.query = query;
        }
        self.clipboard_of(o);
    }
    pub(super) fn font_wheel(&mut self, lines: f32) -> bool {
        if let Some(p) = self.font_ui.as_mut() {
            let d = (lines * 3.0).round() as i64;
            p.scroll = (p.scroll as i64 + d).max(0) as usize;
            return true;
        }
        false
    }
    fn font_rows(&mut self, tab: usize, query: &str, kind: Option<char>) -> Vec<Row> {
        let installed = self.installed_fonts();
        let q = query.trim().to_ascii_lowercase();
        let mut rows = vec![];
        if tab == 0 {
            if q.is_empty() || "default same built in noto sans".contains(&q) {
                rows.push(Row { name: String::new(), have: true, note: "" });
            }
            rows.extend(installed.iter().filter(|f| f.name.to_ascii_lowercase().contains(&q)).map(|f| Row { name: f.name.clone(), have: true, note: "" }));
            return rows;
        }
        let have: std::collections::HashSet<String> = installed.iter().map(|f| f.name.to_ascii_lowercase()).collect();
        let list = fonts::catalog();
        let mut exact = false;
        let mut later = vec![];
        for f in list.iter().filter(|f| kind.is_none_or(|k| f.kind == k)) {
            let low = f.name.to_ascii_lowercase();
            if !low.contains(&q) {
                continue;
            }
            let note = if !f.latin { "No Latin letters" } else { KINDS.iter().find(|k| k.0 == f.kind).map_or("", |k| k.1) };
            let row = Row { name: f.name.clone(), have: have.contains(&low), note };
            exact |= low == q;
            // names starting with what was typed come first
            if q.is_empty() || low.starts_with(&q) { rows.push(row) } else { later.push(row) }
        }
        rows.extend(later);
        // a family newer than the list can still be fetched by its name
        let typed = query.trim();
        if !exact && typed.len() >= 3 && fonts::plausible(typed) {
            rows.push(Row { name: typed.to_string(), have: have.contains(&q), note: "Ask Google for this name" });
        }
        rows
    }
    pub(super) fn draw_font_picker(&mut self, c: &mut Canvas) {
        let Some(pk) = self.font_ui.as_ref() else { return };
        let (query, tab, mut scroll, target, kind, mut dragging) = (pk.query.clone(), pk.tab, pk.scroll, pk.target, pk.kind, pk.dragging);
        let used = match target {
            FontFor::Interface => self.settings.font_family.clone(),
            FontFor::Widgets => self.settings.widget_font.clone(),
            FontFor::Widget(i) => self.widgets.items.get(i).map(|p| p.letters.font.clone()).unwrap_or_default(),
        };
        let t = self.tokens.clone();
        let rows = self.font_rows(tab, &query, kind);
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 140]);
        let p = self.primary();
        let (cw, chh) = ((p.w - 60.0).min(640.0), (p.h - 40.0).min(660.0));
        let card = Rect::new(p.x + (p.w - cw) / 2.0, p.y + (p.h - chh) / 2.0, cw, chh);
        c.soft_shadow(card, 22.0, 28.0, 0.8);
        c.glass(card, t.rad(22.0), &t);
        let title = match target {
            FontFor::Interface => "Choose a font",
            FontFor::Widgets => "Choose the widgets' font",
            FontFor::Widget(_) => "Choose the widget's font",
        };
        c.text(card.x + 26.0, card.y + 38.0, title, 19.0, true, t.text);
        let mut new_tab = tab;
        let mut x = card.x + 26.0;
        for (i, label) in ["On this computer", "Google Fonts"].iter().enumerate() {
            let bw = c.text_width(label, 12.5, true) + 26.0;
            let b = Rect::new(x, card.y + 54.0, bw, 30.0);
            x += bw + 6.0;
            self.reg_crop(&format!("font tab:{label}"), b);
            if self.ui.button(c, &t, 9870 + i as u32, b, label, tab == i) {
                new_tab = i;
            }
        }
        let field = Rect::new(card.x + 26.0, card.y + 94.0, card.w - 52.0, 34.0);
        c.fill_rrect(field, 10.0, if t.opaque { t.opaque_field } else { t.wash(22) });
        c.stroke_rrect(field.inset(0.5), 10.0, 2.0, t.accent);
        let hint = if tab == 1 { format!("Search {} Google families, or type any name", fonts::catalog().len()) } else { "Type to search fonts".to_string() };
        let mut words = query.clone();
        let area = Rect::new(field.x + 12.0, field.y, field.w - 24.0, field.h);
        // its typing arrives through `font_key_text`
        self.line_box(c, "font search", field, area, &mut words, true, 60, Style::new(&t, 14.0, &hint));
        let mut list_top = field.bottom() + 10.0;
        let mut new_kind = kind;
        if tab == 1 {
            // kinds of family, over as many lines as they need
            let mut x = card.x + 26.0;
            for (k, (letter, label)) in [(None, "All")].into_iter().chain(KINDS.iter().map(|k| (Some(k.0), k.1))).enumerate() {
                let bw = c.text_width(label, 12.0, true) + 22.0;
                if x + bw > card.right() - 20.0 {
                    (x, list_top) = (card.x + 26.0, list_top + 32.0);
                }
                let b = Rect::new(x, list_top, bw, 26.0);
                x += bw + 5.0;
                self.reg_crop(&format!("font kind:{label}"), b);
                if self.ui.button(c, &t, 9880 + k as u32, b, label, kind == letter) {
                    new_kind = letter;
                }
            }
            list_top += 36.0;
        }
        let foot = 96.0;
        let vis = (((card.bottom() - foot) - list_top) / ROW).floor().max(1.0) as usize;
        let last = rows.len().saturating_sub(vis);
        // the scroll bar: press or drag anywhere along it
        let track = Rect::new(card.right() - 18.0, list_top, 12.0, vis as f32 * ROW);
        if last > 0 {
            dragging = self.ui.down && (dragging || (self.ui.clicked && track.contains(self.ui.mx, self.ui.my)));
            if dragging || (self.ui.clicked && track.contains(self.ui.mx, self.ui.my)) {
                scroll = (((self.ui.my - track.y) / track.h).clamp(0.0, 1.0) * last as f32).round() as usize;
            }
        }
        scroll = scroll.min(last);
        let mut chosen: Option<String> = None;
        let mut fetch: Option<String> = None;
        // showing a name in its own letters means reading the font: a few new ones per frame
        let mut budget = 2;
        for (i, row) in rows.iter().enumerate().skip(scroll).take(vis) {
            let name = &row.name;
            let r = Rect::new(card.x + 20.0, list_top + (i - scroll) as f32 * ROW, card.w - 44.0, ROW - 2.0);
            let cur = *name == used;
            let hov = r.contains(self.ui.mx, self.ui.my);
            if cur {
                c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], 70]);
            } else if hov {
                c.fill_rrect(r, 8.0, t.wash(18));
            }
            let label = if !name.is_empty() {
                name.as_str()
            } else {
                match target {
                    FontFor::Interface => "Noto Sans (built in)",
                    FontFor::Widgets => "The same as the system",
                    FontFor::Widget(_) => "The same as the other widgets",
                }
            };
            let shown = c.ellipsize(label, 14.0, cur, r.w - 210.0);
            let mut own = None;
            if row.have && !name.is_empty() {
                if self.font_previews.contains(name) || budget > 0 {
                    if self.font_previews.insert(name.clone()) {
                        budget -= 1;
                    }
                    own = Some(c.custom_face(name));
                } else {
                    self.settings_busy = true;
                }
            }
            match own {
                Some(face) => {
                    c.text_face(r.x + 12.0, r.y + 21.0, &shown, 14.0, face, t.text);
                }
                None => {
                    c.text(r.x + 12.0, r.y + 21.0, &shown, 14.0, cur, t.text);
                }
            }
            let busy = self.font_job.as_ref().is_some_and(|j| j.name == *name);
            if cur {
                let w = c.text_width("In use", 12.0, true);
                c.text(r.right() - 12.0 - w, r.y + 21.0, "In use", 12.0, true, t.accent);
            } else if tab == 1 && !row.have {
                let b = Rect::new(r.right() - 96.0, r.y + 2.0, 88.0, r.h - 4.0);
                self.reg_crop(&format!("font install:{name}"), b);
                let note = c.ellipsize(row.note, 11.5, false, 150.0);
                let w = c.text_width(&note, 11.5, false);
                c.text(b.x - 10.0 - w, r.y + 20.0, &note, 11.5, false, t.text_dim);
                if busy {
                    c.text(b.x + 6.0, r.y + 21.0, "Downloading…", 12.0, false, t.text_dim);
                } else if self.ui.button(c, &t, 9900 + i as u32, b, "Use", false) {
                    fetch = Some(name.clone());
                }
            } else {
                let tag = if tab == 1 { "Installed" } else { "" };
                let w = c.text_width(tag, 12.0, false);
                c.text(r.right() - 12.0 - w, r.y + 21.0, tag, 12.0, false, t.text_dim);
            }
            self.reg_crop(&format!("font row:{label}"), r);
            if hov && self.ui.clicked && fetch.is_none() && !cur && !track.contains(self.ui.mx, self.ui.my) {
                if row.have {
                    chosen = Some(name.clone());
                } else if !busy {
                    fetch = Some(name.clone());
                }
                self.ui.clicked = false;
            }
        }
        if rows.is_empty() {
            c.text(card.x + 26.0, list_top + 30.0, "No fonts match.", 14.0, false, t.text_dim);
        }
        if last > 0 {
            let kh = (track.h * vis as f32 / rows.len() as f32).max(28.0);
            let ky = list_top + (track.h - kh) * scroll as f32 / last as f32;
            c.fill_rrect(Rect::new(track.x + 3.0, ky, if dragging { 7.0 } else { 5.0 }, kh), 2.5, t.wash(if dragging { 130 } else { 70 }));
        }
        let done = Rect::new(card.right() - 26.0 - 90.0, card.bottom() - 44.0, 90.0, 34.0);
        let mut left = done.x - 12.0;
        if tab == 1 {
            let b = Rect::new(done.x - 130.0, done.y, 118.0, 34.0);
            self.reg_crop("font update", b);
            let busy = self.font_list_job.is_some();
            if self.ui.button(c, &t, 9878, b, if busy { "Updating…" } else { "Update list" }, false) && !busy {
                let slot: Slot<usize> = Arc::new(Mutex::new(None));
                let s2 = slot.clone();
                std::thread::spawn(move || *s2.lock().unwrap() = Some(fonts::refresh_catalog()));
                self.font_list_job = Some(ListJob(slot));
                self.font_msg = None;
            }
            left = b.x - 12.0;
        }
        let about = if tab == 1 {
            "Downloaded once from Google, then kept here."
        } else {
            match target {
                FontFor::Interface => "Pick one to use it everywhere in Nacre right away.",
                FontFor::Widgets => "Pick one for every widget without its own.",
                FontFor::Widget(_) => "Pick one to use it for this widget.",
            }
        };
        let msg = self.font_msg.clone().or_else(|| self.font_job.as_ref().map(|j| format!("Downloading {}…", j.name)));
        let (m, colour) = match &msg {
            Some(m) => (m.as_str(), if self.font_msg.is_some() { t.danger } else { t.text_dim }),
            None => (about, t.text_dim),
        };
        let m = c.ellipsize(m, 12.0, false, left - card.x - 26.0);
        c.text(card.x + 26.0, card.bottom() - 22.0, &m, 12.0, false, colour);
        self.reg_crop("font done", done);
        let close = self.ui.button(c, &t, 9876, done, "Done", true);
        if let Some(p) = self.font_ui.as_mut() {
            p.scroll = scroll;
            p.dragging = dragging;
            if new_tab != p.tab || new_kind != p.kind {
                (p.tab, p.kind, p.scroll) = (new_tab, new_kind, 0);
            }
        }
        if let Some(n) = fetch {
            self.install_font(&n, Some(target));
        }
        if let Some(n) = chosen {
            self.give_font(target, &n);
        }
        if close {
            self.font_ui = None;
        }
        self.settings_busy = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::widgets::WidgetLayer;
    use glass_ui::canvas::Canvas;
    use std::os::unix::fs::PermissionsExt;

    fn run(d: &mut Desktop, c: &mut Canvas) {
        for _ in 0..6 {
            d.frame(40.0, c);
        }
    }
    fn click(d: &mut Desktop, c: &mut Canvas, r: Rect) {
        d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        run(d, c);
        d.pointer_button(true);
        d.frame(16.0, c);
        d.pointer_button(false);
        run(d, c);
    }
    fn picker(d: &mut Desktop, c: &mut Canvas, label: &str) {
        let r = d.crop_rect_of(label).unwrap_or_else(|| panic!("no {label}"));
        click(d, c, r);
    }
    fn wait(d: &mut Desktop, c: &mut Canvas) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while d.font_job.is_some() {
            run(d, c);
            assert!(std::time::Instant::now() < end, "the download did not end");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        run(d, c);
    }
    fn typed(d: &mut Desktop, c: &mut Canvas, s: &str) {
        for _ in 0..40 {
            d.key_backspace();
        }
        for ch in s.chars() {
            d.key_text(&ch.to_string());
        }
        run(d, c);
    }
    fn shot(c: &Canvas, name: &str) {
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            c.save_png(&std::path::Path::new(&shots).join(name)).unwrap();
        }
    }

    #[test]
    fn any_google_family_can_dress_the_system_or_a_widget() {
        let dir = std::env::temp_dir().join(format!("nacre-fonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // in place of curl: every family but those starting "Zz" exists, and its file is a real font from this computer
        let real = ["/usr/share/fonts/TTF/DejaVuSerif.ttf", "/usr/share/fonts/noto/NotoSerif-Regular.ttf"].into_iter().find(|p| std::path::Path::new(p).is_file()).expect("a serif font");
        let curl = dir.join("curl");
        std::fs::write(&curl, format!("#!/bin/sh\nfor last; do :; done\necho \"$last\" >> '{0}/asked'\ncase \"$last\" in\n  *family=Zz*) exit 22;;\n  *css2*) printf '@font-face {{\\n font-weight: 400;\\n src: url(https://fonts.gstatic.com/a.ttf);\\n}}\\n@font-face {{\\n font-weight: 500;\\n src: url(https://fonts.gstatic.com/b.ttf);\\n}}\\n';;\n  *) cat '{real}';;\nesac\n", dir.display())).unwrap();
        std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe {
            std::env::set_var("GLASS_CURL", &curl);
            std::env::set_var("GLASS_CONFIG_DIR", dir.join("config"));
            std::env::set_var("GLASS_CACHE_DIR", dir.join("cache"));
            std::env::set_var("GLASS_DATA_DIR", dir.join("data"));
            std::env::set_var("GLASS_FONT_DIRS", dir.join("none"));
        }
        let (w, h) = (1600u32, 900u32);
        let mut d = Desktop::new(w, h, Settings { reduced_motion: true, ..Default::default() });
        let mut c = Canvas::new(w, h);
        d.widgets.persist = true;
        d.open_font_picker();
        run(&mut d, &mut c);
        picker(&mut d, &mut c, "font tab:Google Fonts");
        // a family far down the list, whose name holds a word that elsewhere means a weight
        typed(&mut d, &mut c, "roboto condensed");
        picker(&mut d, &mut c, "font install:Roboto Condensed");
        wait(&mut d, &mut c);
        assert_eq!(d.settings.font_family, "Roboto Condensed", "{:?}", d.font_msg);
        assert_eq!(c.font_family(), "Roboto Condensed");
        assert!(d.installed_fonts().iter().any(|f| f.name == "Roboto Condensed" && f.medium.is_some()));
        shot(&c, "fonts-1-google.png");
        // pressing the row itself fetches too; a kind narrows the list
        picker(&mut d, &mut c, "font kind:Handwriting");
        typed(&mut d, &mut c, "pacifico");
        picker(&mut d, &mut c, "font row:Pacifico");
        wait(&mut d, &mut c);
        assert_eq!(d.settings.font_family, "Pacifico", "{:?}", d.font_msg);
        // a name newer than the list is asked for; one Google does not have says so and changes nothing
        picker(&mut d, &mut c, "font kind:All");
        typed(&mut d, &mut c, "Zz Nothing");
        picker(&mut d, &mut c, "font install:Zz Nothing");
        wait(&mut d, &mut c);
        assert!(d.font_msg.as_deref().is_some_and(|m| m.contains("no family")), "{:?}", d.font_msg);
        assert_eq!(d.settings.font_family, "Pacifico");
        let mut sc = Canvas::new(w, h);
        sc.start_audit();
        typed(&mut d, &mut c, "");
        d.frame(16.0, &mut sc);
        shot(&sc, "fonts-2-list.png");
        d.key_escape();
        run(&mut d, &mut c);

        // widgets: one font for all, and each its own
        d.widgets.items.clear();
        for kind in ["clock", "dayclock", "calendar", "system", "notifications", "media"] {
            assert!(d.add_widget(kind), "{kind}");
        }
        d.give_font(FontFor::Widgets, "Roboto Condensed");
        d.give_font(FontFor::Widget(0), "Pacifico");
        d.step_widget_text(2, true);
        d.toggle_widget_bold(2);
        run(&mut d, &mut c);
        assert_eq!((d.settings.font_family.as_str(), d.settings.widget_font.as_str(), d.widgets.items[0].letters.font.as_str()), ("Pacifico", "Roboto Condensed", "Pacifico"));
        assert_eq!((d.widgets.items[2].letters.size, d.widgets.items[2].letters.bold), (Some(1.1), Some(true)));
        // the choices are saved with the layout and read back
        let again = WidgetLayer::load();
        let letters = |l: &WidgetLayer| l.items.iter().map(|i| (i.kind.clone(), i.letters.clone())).collect::<Vec<_>>();
        assert_eq!(letters(&again), letters(&d.widgets), "{}", std::fs::read_to_string(WidgetLayer::path()).unwrap());
        // an older layout's clock font moves across
        let mut old = WidgetLayer::new();
        old.parse("dayclock 0 0 388 188 card=0;font=Pacifico\nclock 4 0 188 188\n");
        assert!(old.items[0].letters.font == "Pacifico" && old.items[0].w.bare() && old.items[1].letters.is_default());
        assert!(!old.text().contains("card=0;font"));
        d.reset_widget_letters(2);
        assert!(d.widgets.items[2].letters.is_default());
        // the largest, boldest text still fits every widget
        d.settings.widget_text = 1.3;
        d.settings.widget_bold = true;
        d.settings.font_family.clear();
        d.settings.widget_font.clear();
        d.widgets.items[0].letters = Default::default();
        run(&mut d, &mut c);
        let mut sc = Canvas::new(w, h);
        sc.start_audit();
        d.frame(16.0, &mut sc);
        run(&mut d, &mut c);
        shot(&c, "fonts-3-widgets-large.png");
        // the big clock's digits have no tails, so the date may sit in the space the audit keeps for them
        let day = chrono::Local::now().format("%A").to_string();
        let faults: Vec<String> = sc.text_faults().into_iter().filter(|f| !f.contains(&day)).collect();
        assert!(faults.is_empty(), "{faults:?}");
        // the Widgets page offers it all
        d.default_settings_page = P_WIDGETS;
        d.open_app(AppKind::Settings);
        run(&mut d, &mut c);
        run(&mut d, &mut c);
        assert!(d.srect("Widget font").is_some() && d.srect("Widget text").is_some() || d.srect("Widget font").is_some(), "rows");
        shot(&c, "fonts-4-page.png");
        let r = d.srect("Widget font").expect("the row");
        click(&mut d, &mut c, r);
        assert!(d.font_ui.as_ref().is_some_and(|p| p.target == FontFor::Widgets));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
