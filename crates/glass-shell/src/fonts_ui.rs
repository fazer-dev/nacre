//! Fonts: the picker for installed and Google families, background downloads, and font themes.
use super::*;
use glass_ui::fonts::{self, Family};
use std::sync::{Arc, Mutex};

type Slot = Arc<Mutex<Option<Result<Family, String>>>>;
pub struct Job {
    pub name: String,
    pub(super) apply: bool,
    slot: Slot,
}
pub struct FontPicker {
    pub query: String,
    /// 0 = installed on this computer, 1 = Google Fonts
    pub tab: usize,
    pub scroll: usize,
    /// Choosing for one widget instead of the whole desktop.
    pub widget: Option<usize>,
}
const ROW: f32 = 32.0;

#[cfg(test)]
impl Job {
    /// A download that never finishes: tests use it so that nothing is fetched.
    pub(super) fn idle(name: &str) -> Job {
        Job { name: name.to_string(), apply: false, slot: Arc::new(Mutex::new(None)) }
    }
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
    /// Download a Google family in the background; when `apply`, use it as soon as it is there.
    pub fn install_font(&mut self, name: &str, apply: bool) {
        if self.font_job.is_some() {
            return;
        }
        let slot: Slot = Arc::new(Mutex::new(None));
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
            j.apply = false;
        }
        (self.wanted_font, self.font_msg) = (None, None);
        if name.is_empty() || self.font_installed(name) {
            self.settings.font_family = name.to_string();
        } else {
            self.settings.font_family = String::new();
            match self.font_job.as_mut() {
                Some(j) if j.name == name => j.apply = true,
                Some(_) => self.wanted_font = Some(name.to_string()),
                None => self.install_font(name, true),
            }
        }
        self.settings_dirty = true;
    }
    pub(super) fn poll_font_job(&mut self) {
        let done = self.font_job.as_ref().and_then(|j| j.slot.lock().unwrap().take());
        let Some(r) = done else { return };
        let job = self.font_job.take().unwrap();
        match r {
            Ok(f) => {
                self.fonts_cache = None;
                if job.apply {
                    self.use_font(&f.name);
                }
                self.font_msg = None;
            }
            Err(e) => self.font_msg = Some(format!("{}: {e}", job.name)),
        }
        if let Some(next) = self.wanted_font.take() {
            self.want_font(&next);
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
            self.install_font(fam, true);
        }
    }
    pub fn current_font_theme(&self) -> Option<usize> {
        fonts::THEMES.iter().position(|t| t.2.eq_ignore_ascii_case(&self.settings.font_family))
    }
    pub fn open_font_picker(&mut self) {
        self.fonts_cache = None;
        self.font_ui = Some(FontPicker { query: String::new(), tab: 0, scroll: 0, widget: None });
    }
    /// The same picker, choosing the font of widget `i`.
    pub fn open_widget_font_picker(&mut self, i: usize) {
        self.open_font_picker();
        if let Some(p) = self.font_ui.as_mut() {
            p.widget = Some(i);
        }
    }
    pub(super) fn font_key_text(&mut self, s: &str) {
        if let Some(p) = self.font_ui.as_mut() {
            for ch in s.chars().filter(|c| !c.is_control()) {
                if p.query.len() < 40 {
                    p.query.push(ch);
                    p.scroll = 0;
                }
            }
        }
    }
    pub(super) fn font_key_backspace(&mut self) {
        if let Some(p) = self.font_ui.as_mut() {
            p.query.pop();
            p.scroll = 0;
        }
    }
    pub(super) fn font_wheel(&mut self, lines: f32) -> bool {
        if let Some(p) = self.font_ui.as_mut() {
            let d = (lines * 2.0).round() as i64;
            p.scroll = (p.scroll as i64 + d).max(0) as usize;
            return true;
        }
        false
    }
    pub(super) fn draw_font_picker(&mut self, c: &mut Canvas) {
        let Some(pk) = self.font_ui.as_ref() else { return };
        let (query, tab, mut scroll, widget) = (pk.query.clone(), pk.tab, pk.scroll, pk.widget);
        let used = match widget {
            Some(i) => self.widgets.items.get(i).and_then(|p| p.w.font_choice()).unwrap_or_default(),
            None => self.settings.font_family.clone(),
        };
        let t = self.tokens.clone();
        let installed = self.installed_fonts();
        let q = query.to_ascii_lowercase();
        // rows: (name, installed?)
        let mut rows: Vec<(String, bool)> = vec![];
        if tab == 0 {
            if q.is_empty() || "default noto sans built in".contains(&q) {
                rows.push((String::new(), true));
            }
            rows.extend(installed.iter().filter(|f| f.name.to_ascii_lowercase().contains(&q)).map(|f| (f.name.clone(), true)));
        } else {
            for g in fonts::GOOGLE_CATALOG.iter().filter(|g| g.to_ascii_lowercase().contains(&q)) {
                rows.push((g.to_string(), installed.iter().any(|f| f.name.eq_ignore_ascii_case(g))));
            }
        }
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 140]);
        let p = self.primary();
        let (cw, chh) = ((p.w - 60.0).min(620.0), (p.h - 40.0).min(640.0));
        let card = Rect::new(p.x + (p.w - cw) / 2.0, p.y + (p.h - chh) / 2.0, cw, chh);
        c.soft_shadow(card, 22.0, 28.0, 0.8);
        c.glass(card, t.rad(22.0), &t);
        c.text(card.x + 26.0, card.y + 38.0, if widget.is_some() { "Choose the widget's font" } else { "Choose a font" }, 19.0, true, t.text);
        let mut new_tab = tab;
        for (i, label) in ["On this computer", "Google Fonts"].iter().enumerate() {
            let bw = c.text_width(label, 12.5, true) + 26.0;
            let bx = card.x + 26.0 + if i == 1 { c.text_width("On this computer", 12.5, true) + 26.0 + 6.0 } else { 0.0 };
            let b = Rect::new(bx, card.y + 54.0, bw, 30.0);
            self.reg_crop(&format!("font tab:{label}"), b);
            if self.ui.button(c, &t, 9870 + i as u32, b, label, tab == i) {
                new_tab = i;
            }
        }
        let field = Rect::new(card.x + 26.0, card.y + 94.0, card.w - 52.0, 34.0);
        c.fill_rrect(field, 10.0, if t.opaque { t.opaque_field } else { t.wash(22) });
        c.stroke_rrect(field.inset(0.5), 10.0, 2.0, t.accent);
        if query.is_empty() {
            c.text(field.x + 12.0, field.y + 22.0, "Type to search fonts", 13.5, false, t.text_dim);
        } else {
            let w = c.text(field.x + 12.0, field.y + 22.0, &query, 14.0, false, t.text);
            if (self.clock_ms / 530.0) as u32 % 2 == 0 {
                c.fill_rrect(Rect::new(field.x + 13.0 + w, field.y + 8.0, 1.6, 18.0), 0.8, t.text);
            }
        }
        let list_top = field.bottom() + 10.0;
        let foot = 96.0;
        let vis = (((card.bottom() - foot) - list_top) / ROW).floor().max(1.0) as usize;
        scroll = scroll.min(rows.len().saturating_sub(vis));
        let mut chosen: Option<String> = None;
        let mut install: Option<String> = None;
        for (i, (name, have)) in rows.iter().enumerate().skip(scroll).take(vis) {
            let r = Rect::new(card.x + 20.0, list_top + (i - scroll) as f32 * ROW, card.w - 40.0, ROW - 2.0);
            let cur = *name == used;
            let hov = r.contains(self.ui.mx, self.ui.my);
            if cur {
                c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], 70]);
            } else if hov {
                c.fill_rrect(r, 8.0, t.wash(18));
            }
            let label = if name.is_empty() { "Noto Sans (built in)" } else { name };
            c.text(r.x + 12.0, r.y + 21.0, label, 14.0, cur, t.text);
            let busy = self.font_job.as_ref().is_some_and(|j| j.name == *name);
            if cur {
                let w = c.text_width("In use", 12.0, true);
                c.text(r.right() - 12.0 - w, r.y + 21.0, "In use", 12.0, true, t.accent);
            } else if tab == 1 && !*have {
                let b = Rect::new(r.right() - 96.0, r.y + 2.0, 88.0, r.h - 4.0);
                self.reg_crop(&format!("font install:{name}"), b);
                if busy {
                    c.text(b.x + 6.0, r.y + 21.0, "Downloading…", 12.0, false, t.text_dim);
                } else if self.ui.button(c, &t, 9900 + i as u32, b, "Install", false) {
                    install = Some(name.clone());
                }
            } else {
                let tag = if *have && tab == 1 { "Installed" } else { "" };
                let w = c.text_width(tag, 12.0, false);
                c.text(r.right() - 12.0 - w, r.y + 21.0, tag, 12.0, false, t.text_dim);
            }
            self.reg_crop(&format!("font row:{label}"), r);
            if hov && self.ui.clicked && install.is_none() && *have && !cur {
                chosen = Some(name.clone());
                self.ui.clicked = false;
            }
        }
        if rows.is_empty() {
            c.text(card.x + 26.0, list_top + 30.0, "No fonts match.", 14.0, false, t.text_dim);
        }
        if rows.len() > vis {
            let (th, tr) = (card.bottom() - foot - list_top, Rect::new(card.right() - 14.0, list_top, 4.0, 1.0));
            let kh = (th * vis as f32 / rows.len() as f32).max(24.0);
            let ky = list_top + (th - kh) * scroll as f32 / (rows.len() - vis) as f32;
            c.fill_rrect(Rect::new(tr.x, ky, tr.w, kh), 2.0, t.wash(60));
        }
        let msg = self.font_msg.clone().or_else(|| self.font_job.as_ref().map(|j| format!("Downloading {}…", j.name)));
        if let Some(m) = msg {
            let m = c.ellipsize(&m, 12.5, false, card.w - 52.0 - 110.0);
            c.text(card.x + 26.0, card.bottom() - 30.0, &m, 12.5, false, if self.font_msg.is_some() { t.danger } else { t.text_dim });
        }
        c.text(card.x + 26.0, card.bottom() - 54.0, if tab == 1 { "Google Fonts are downloaded once and kept on this computer." } else { if widget.is_some() { "Pick one to use it for this widget." } else { "Pick one to use it everywhere in Nacre right away." } }, 12.0, false, t.text_dim);
        let done = Rect::new(card.right() - 26.0 - 90.0, card.bottom() - 44.0, 90.0, 34.0);
        self.reg_crop("font done", done);
        let close = self.ui.button(c, &t, 9871 + 5, done, "Done", true);
        if let Some(p) = self.font_ui.as_mut() {
            p.scroll = scroll;
            if new_tab != p.tab {
                p.tab = new_tab;
                p.scroll = 0;
            }
        }
        if let Some(n) = install {
            // for a widget the font is only fetched; choosing it is the next click
            self.install_font(&n, widget.is_none());
        }
        if let Some(n) = chosen {
            match widget {
                Some(i) => {
                    if let Some(p) = self.widgets.items.get_mut(i) {
                        p.w.set_config(&format!("font={n}"));
                        self.widgets_save();
                    }
                }
                None => self.use_font(&n),
            }
        }
        if close {
            self.font_ui = None;
        }
        self.settings_busy = true;
    }
}
