//! The Settings app, macOS-style: a sidebar of categories (coloured icons, grouped) and pages made of cards of rows.
//! A child module of `desktop`. Every control registers its rect under its label (`srect`) so tests and tools can find it.
use super::*;
use glass_ui::caret::Style;
use crate::services::{Cmd, PowerAction};
use glass_ui::icons::settings_icon;
use glass_ui::tokens::{DARK_STYLES, LIGHT_STYLES};

pub const SET_SIDEBAR_W: f32 = 214.0;
pub fn row_h() -> f32 {
    50.0 * glass_ui::tokens::density()
}
fn list_row_h() -> f32 {
    42.0 * glass_ui::tokens::density()
}

/// Glass style presets: refraction, dispersion, frost (blur px), bezel, tint, clarity, vibrancy, depth, edge highlight.
/// "Clean" (the default) is a quiet modern material: hairline edge, thin bezel, almost no rim glow. "Liquid" is the
/// showy lens look with a strong lit rim.
pub const PRESETS: [(&str, [f32; 9]); 5] = [
    ("Clean", [0.45, 0.2, 18.0, 14.0, 0.2, 0.55, 0.25, 0.15, 0.18]),
    ("Liquid", [0.8, 0.5, 14.0, 26.0, 0.16, 0.6, 0.3, 0.35, 0.6]),
    ("Crystal", [1.0, 0.7, 6.0, 30.0, 0.08, 0.9, 0.4, 0.3, 0.6]),
    ("Frosted", [0.3, 0.1, 34.0, 12.0, 0.5, 0.1, 0.2, 0.2, 0.12]),
    ("Dark", [0.45, 0.2, 22.0, 14.0, 0.4, 0.25, 0.1, 0.35, 0.15]),
];
pub fn preset_matches(s: &Settings, v: &[f32; 9]) -> bool {
    let near = |a: f32, b: f32, e: f32| (a - b).abs() < e;
    near(s.specular, v[8], 0.005) && near(s.refraction, v[0], 0.005) && near(s.chromatic, v[1], 0.005) && near(s.blur, v[2], 0.05) && near(s.bezel, v[3], 0.05) && near(s.glass_opacity, v[4], 0.005) && near(s.clarity, v[5], 0.005) && near(s.vibrancy, v[6], 0.005) && near(s.depth, v[7], 0.005)
}
pub fn sidebar_pos(page: usize) -> usize {
    let root = page_root(page);
    GROUPS.iter().flat_map(|g| g.iter()).position(|&p| p == root).unwrap_or(0)
}

/// Layout cursor of the page being drawn.
#[derive(Default)]
pub struct Pane {
    view: Rect,
    pub(super) x: f32,
    pub(super) w: f32,
    /// y of the next element
    pub(super) y: f32,
    /// y of the next row inside the current card
    pub(super) ry: f32,
    pub(super) first: bool,
    next_id: u32,
}

const GROUP_GAP: f32 = 12.0;
/// How far a sidebar of this height can scroll.
fn sidebar_overflow(h: f32) -> f32 {
    let rows: usize = GROUPS.iter().map(|g| g.len()).sum();
    let (pitch, _) = sidebar_metrics(h);
    (24.0 + rows as f32 * pitch + GROUPS.len() as f32 * GROUP_GAP - h).max(0.0)
}
/// Height of the page header (title and search box).
const PAGE_HEAD: f32 = 74.0;
fn page_body(content: Rect) -> Rect {
    Rect::new(content.x + SET_SIDEBAR_W, content.y + PAGE_HEAD, content.w - SET_SIDEBAR_W, (content.h - 4.0 - PAGE_HEAD).max(1.0))
}
/// (row pitch, row height) of the sidebar: 40/36 when there is room, tighter so every page always fits.
fn sidebar_metrics(h: f32) -> (f32, f32) {
    let rows: usize = GROUPS.iter().map(|g| g.len()).sum();
    let avail = h - 24.0 - GROUPS.len() as f32 * GROUP_GAP;
    let pitch = (avail / rows as f32).clamp(25.0, 40.0);
    (pitch, (pitch - 4.0).min(36.0))
}
pub(super) fn glyph_page_icon(c: &mut Canvas, r: Rect, page: usize) {
    settings_icon(c, r, PAGES[page].glyph);
}

impl Desktop {
    /// Rect of a control by its label, as drawn last frame (for tests and tooling).
    pub fn srect(&self, label: &str) -> Option<Rect> {
        self.srects.iter().find(|(l, _)| l == label).map(|(_, r)| *r)
    }
    /// The scrolling part of the Settings page (below the title and search box).
    pub fn settings_view(&self, win: Rect) -> Rect {
        page_body(content_rect(win))
    }
    pub fn sidebar_item_rect(&self, win: Rect, page: usize) -> Rect {
        let c = content_rect(win);
        let (pitch, item_h) = sidebar_metrics(c.h);
        let mut y = c.y + 12.0 - self.side_scroll;
        for g in GROUPS.iter() {
            for &p in g.iter() {
                if p == page {
                    return Rect::new(c.x + 10.0, y, SET_SIDEBAR_W - 20.0, item_h);
                }
                y += pitch;
            }
            y += GROUP_GAP;
        }
        Rect::new(0.0, 0.0, 0.0, 0.0)
    }
    /// Scroll the Settings page under the pointer. Returns true if something there consumed the wheel.
    pub fn wheel(&mut self, lines: f32) -> bool {
        if self.crop_wheel(lines) || self.font_wheel(lines) {
            return true;
        }
        if self.locked || self.input_captured() {
            return false;
        }
        if self.launcher_open {
            self.launcher_wheel(lines);
            return true;
        }
        if self.tray_wheel(lines) {
            return true;
        }
        if self.dropdown.is_some() {
            self.dropdown_wheel += lines;
            return true;
        }
        if self.tasks_wheel(lines) {
            return true;
        }
        if self.spotlight_wheel(lines) {
            return true;
        }
        if self.emoji_wheel(lines) {
            return true;
        }
        if self.shortcut_wheel(lines) {
            return true;
        }
        if self.notes_wheel(lines) {
            return true;
        }
        let (mx, my) = (self.ui.mx, self.ui.my);
        if let Some(i) = self.topmost_at(mx, my) {
            if self.windows[i].app == AppKind::Settings {
                let cr = content_rect(self.windows[i].rect);
                if Rect::new(cr.x, cr.y, SET_SIDEBAR_W, cr.h).contains(mx, my) {
                    self.side_scroll = (self.side_scroll + lines * 40.0).clamp(0.0, sidebar_overflow(cr.h));
                    return true;
                }
            }
            let cr = content_rect(self.windows[i].rect);
            if self.windows[i].app == AppKind::Settings && Rect::new(cr.x + SET_SIDEBAR_W, cr.y, cr.w - SET_SIDEBAR_W, cr.h).contains(mx, my) {
                let max = (self.set_content_h - self.settings_view(self.windows[i].rect).h).max(0.0);
                self.set_scroll = (self.set_scroll + lines * 54.0).clamp(0.0, max);
                return true;
            }
        }
        false
    }

    // ------------------------------------------------------------------ drawing the app
    pub(super) fn draw_settings(&mut self, c: &mut Canvas, i: usize, content: Rect, base: u32) {
        let t = self.tokens.clone();
        let before = self.settings.clone();
        self.srects.clear();
        let page = self.windows[i].page.min(N_PAGES - 1);
        if page != self.set_page_prev {
            self.set_page_prev = page;
            self.set_scroll = 0.0;
            self.sec_info = None; // account / login facts are read again when a page opens
            self.assoc = None;
        }
        // sidebar
        c.fill_rrect(Rect::new(content.x, content.y, SET_SIDEBAR_W, content.h), 0.0, if t.opaque { t.opaque_card } else { t.wash(8) });
        c.fill_rrect(Rect::new(content.x + SET_SIDEBAR_W - 1.0, content.y + 8.0, 1.0, content.h - 16.0), 0.0, t.wash(26));
        let (pitch, item_h) = sidebar_metrics(content.h);
        // a long sidebar scrolls (the wheel over it, or the page that is open coming into view)
        self.side_scroll = self.side_scroll.clamp(0.0, sidebar_overflow(content.h));
        let side = Rect::new(content.x, content.y, SET_SIDEBAR_W - 1.0, content.h);
        c.push_clip(side);
        let (smx0, smy0) = (self.ui.mx, self.ui.my);
        if !side.contains(smx0, smy0) {
            self.ui.mx = -1000.0;
        }
        let root = page_root(page);
        let mut y = content.y + 12.0 - self.side_scroll;
        for g in GROUPS.iter() {
            for &p in g.iter() {
                let r = Rect::new(content.x + 10.0, y, SET_SIDEBAR_W - 20.0, item_h);
                let id = base + 20 + p as u32;
                self.ui.ids.push(id);
                let sel = root == p;
                let hov = self.ui.hover(r) && side.contains(self.ui.mx, self.ui.my);
                if sel {
                    c.fill_rrect(r, 10.0, [t.accent[0], t.accent[1], t.accent[2], 190]);
                } else if hov {
                    c.fill_rrect(r, 10.0, t.wash(22));
                }
                if self.ui.focus == Some(id) {
                    c.stroke_rrect(r.inset(-1.0), 11.0, 2.0, t.text);
                }
                let ic = (item_h - 8.0).clamp(16.0, 24.0);
                glyph_page_icon(c, Rect::new(r.x + 8.0, r.y + (item_h - ic) / 2.0, ic, ic), p);
                c.text(r.x + 42.0, r.y + item_h / 2.0 + 5.0, page_title(p), 14.0, sel, if sel { [255, 255, 255, 255] } else { t.text });
                if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                    self.windows[i].page = p;
                    self.set_query.clear();
                    self.set_search_focus = false;
                }
                self.srects.push((format!("sidebar:{}", page_title(p)), r));
                y += pitch;
            }
            y += GROUP_GAP;
        }
        c.pop_clip();
        self.ui.mx = smx0;
        // page
        // the title, back button and search box stay put; the page scrolls underneath them (clipped, so nothing hides there)
        let pane = Rect::new(content.x + SET_SIDEBAR_W, content.y, content.w - SET_SIDEBAR_W, content.h - 4.0);
        let view = page_body(content);
        let (smx, smy, sclk) = (self.ui.mx, self.ui.my, self.ui.clicked);
        if !pane.contains(smx, smy) {
            self.ui.mx = -1000.0;
            self.ui.my = -1000.0;
            self.ui.clicked = false;
        }
        c.push_clip(pane);
        let top = view.y + 4.0 - self.set_scroll;
        self.sp = Pane { view, x: view.x + 24.0, w: view.w - 48.0, y: top, ry: top, first: true, next_id: base + 100 };
        let (px, py) = (self.sp.x, pane.y + 18.0);
        let searching = !self.set_query.trim().is_empty();
        let mut title_x = px;
        if let (false, Some(up)) = (searching, PAGES[page].parent) {
            let back = Rect::new(px - 4.0, py + 1.0, 28.0, 28.0);
            let id = self.nid();
            self.ui.ids.push(id);
            self.reg("back", back);
            let hov = self.ui.hover(back);
            c.fill_rrect(back, 14.0, t.wash(if hov { 36 } else { 18 }));
            c.polyline(&[(back.x + 16.5, back.y + 8.0), (back.x + 10.5, back.y + 14.0), (back.x + 16.5, back.y + 20.0)], 2.0, t.text);
            if self.ui.focus == Some(id) {
                c.stroke_rrect(back.inset(-1.5), 15.5, 2.0, t.text);
            }
            if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                self.windows[i].page = up;
                self.ui.clicked = false;
            }
            title_x += 36.0;
        }
        c.text(title_x, py + 22.0, if searching { "Search" } else { page_title(page) }, 24.0, true, t.text);
        if !searching {
            // what the page is for (the longer pages say it in their own words below)
            let about = c.ellipsize(PAGES[page].about, 13.0, false, (pane.w - 48.0 - 250.0 - (title_x - px)).max(80.0));
            c.text(title_x, py + 42.0, &about, 13.0, false, t.text_dim);
        }
        let is_top = self.top_index() == Some(i);
        self.draw_search_box(c, pane, is_top);
        if !view.contains(self.ui.mx, self.ui.my) {
            // rows scrolled under the header cannot be hovered or clicked
            self.ui.mx = -1000.0;
            self.ui.my = -1000.0;
            self.ui.clicked = false;
        }
        c.push_clip(view);
        if searching {
            self.page_search_results(c, i);
        } else {
            self.page_links(c, i, page);
            (PAGES[page].draw)(self, c, i);
        }
        self.set_content_h = self.sp.y - top + 24.0;
        self.follow_search_jump(c, view, page);
        let max = (self.set_content_h - view.h).max(0.0);
        self.set_scroll = self.set_scroll.clamp(0.0, max);
        // scrollbar
        if max > 0.0 {
            let track = Rect::new(view.right() - 9.0, view.y + 8.0, 4.0, view.h - 16.0);
            c.fill_rrect(track, 2.0, t.wash(22));
            let th = (track.h * view.h / self.set_content_h).max(26.0);
            c.fill_rrect(Rect::new(track.x, track.y + (track.h - th) * self.set_scroll / max, 4.0, th), 2.0, t.wash(110));
        }
        c.pop_clip();
        c.pop_clip();
        self.ui.mx = smx;
        self.ui.my = smy;
        self.ui.clicked = sclk;
        if self.settings != before {
            self.settings_dirty = true;
        }
    }

    // ------------------------------------------------------------------ layout helpers
    pub(super) fn nid(&mut self) -> u32 {
        self.sp.next_id += 1;
        self.sp.next_id
    }
    pub(super) fn reg(&mut self, label: &str, r: Rect) {
        self.srects.push((label.to_string(), r));
    }
    pub(super) fn caption(&mut self, c: &mut Canvas, text: &str) {
        let t = self.tokens.clone();
        c.text(self.sp.x + 4.0, self.sp.y + 14.0, &text.to_uppercase(), 11.0, true, t.text_dim);
        self.sp.y += 24.0;
    }
    /// A rounded card of the given height; rows are placed inside with `row_*`.
    pub(super) fn card(&mut self, c: &mut Canvas, h: f32) -> Rect {
        let t = self.tokens.clone();
        let r = Rect::new(self.sp.x, self.sp.y, self.sp.w, h);
        if t.opaque {
            // solid mode: a real card tone with the palette's own edge
            c.fill_rrect(r, 14.0, t.opaque_card);
            c.stroke_rrect(r.inset(0.5), 14.0, 1.0, t.opaque_edge);
        } else {
            c.fill_rrect(r, 14.0, t.wash(16));
            c.stroke_rrect(r.inset(0.5), 14.0, 1.0, t.wash(22));
        }
        self.sp.ry = r.y;
        self.sp.first = true;
        self.sp.y += h + 22.0;
        r
    }
    /// Start a row of `h` height; returns its rect and draws the separator and the label/sub text.
    pub(super) fn row_begin(&mut self, c: &mut Canvas, label: &str, sub: &str, h: f32) -> Rect {
        self.row_beside(c, label, sub, h, 0.0)
    }
    /// The same for a row with a control `taken` wide at its right: the writing stops short of it.
    pub(super) fn row_beside(&mut self, c: &mut Canvas, label: &str, sub: &str, h: f32, taken: f32) -> Rect {
        let t = self.tokens.clone();
        let r = Rect::new(self.sp.x, self.sp.ry, self.sp.w, h);
        if !self.sp.first {
            c.fill_rrect(Rect::new(r.x + 16.0, r.y, r.w - 32.0, 1.0), 0.0, t.wash(20));
        }
        self.sp.first = false;
        self.sp.ry += h;
        let room = (r.w - 32.0 - if taken > 0.0 { taken + 12.0 } else { 0.0 }).max(40.0);
        let label = c.ellipsize(label, 15.0, false, room);
        if sub.is_empty() {
            c.text(r.x + 16.0, r.y + h / 2.0 + 5.0, &label, 15.0, false, t.text);
        } else {
            let sub = c.ellipsize(sub, 12.0, false, room);
            c.text(r.x + 16.0, r.y + h / 2.0 - 3.0, &label, 15.0, false, t.text);
            c.text(r.x + 16.0, r.y + h / 2.0 + 14.0, &sub, 12.0, false, t.text_dim);
        }
        r
    }
    /// How wide a control can be (`usual`, but no narrower than `least`) while leaving its row's description whole.
    fn control_width(&self, c: &mut Canvas, sub: &str, usual: f32, least: f32) -> f32 {
        let free = self.sp.w - 32.0 - 12.0 - c.text_width(sub, 12.0, false);
        free.min(usual).max(least.min(usual))
    }
    pub(super) fn visible(&self, r: Rect) -> bool {
        r.bottom() > self.sp.view.y - 4.0 && r.y < self.sp.view.bottom() + 4.0
    }
    pub(super) fn row_toggle(&mut self, c: &mut Canvas, label: &str, sub: &str, value: bool) -> bool {
        let t = self.tokens.clone();
        let r = self.row_beside(c, label, sub, row_h(), 44.0);
        let id = self.nid();
        let tg = Rect::new(r.right() - 16.0 - 44.0, r.y + (r.h - 26.0) / 2.0, 44.0, 26.0);
        self.reg(label, tg);
        self.ui.toggle(c, &t, id, tg, value)
    }
    pub(super) fn row_slider(&mut self, c: &mut Canvas, label: &str, sub: &str, value: f32, min: f32, max: f32) -> f32 {
        let t = self.tokens.clone();
        // a slider gives way to its description in a narrow window
        let sw = self.control_width(c, sub, 220.0, 120.0);
        let r = self.row_beside(c, label, sub, row_h(), sw);
        let id = self.nid();
        let sl = Rect::new(r.right() - 16.0 - sw, r.y + (r.h - 10.0) / 2.0, sw, 10.0);
        self.reg(label, sl);
        self.ui.slider(c, &t, id, sl, value, min, max)
    }
    pub(super) fn row_segmented(&mut self, c: &mut Canvas, label: &str, sub: &str, opts: &[&str], sel: usize) -> Option<usize> {
        let t = self.tokens.clone();
        // every choice gets room around its word; all shrink together if the row cannot hold them
        let base = if opts.len() > 4 { 84.0 } else if opts.len() > 3 { 76.0 } else { 78.0 };
        let mut widths: Vec<f32> = opts.iter().map(|o| (c.text_width(o, 14.0, true) + 22.0).max(base)).collect();
        let gaps = (opts.len() as f32 - 1.0) * 6.0;
        let most = (self.sp.w - 32.0 - 12.0 - 150.0).max(120.0);
        let wanted: f32 = widths.iter().sum::<f32>() + gaps;
        if wanted > most {
            // first give up the spare room, then shrink evenly
            let tight: Vec<f32> = opts.iter().map(|o| c.text_width(o, 14.0, true) + 14.0).collect();
            let need: f32 = tight.iter().sum::<f32>() + gaps;
            let k = ((most - gaps) / (need - gaps).max(1.0)).min(1.0);
            widths = if need <= most { tight.iter().map(|w| w + (most - need) / opts.len() as f32).collect() } else { tight.iter().map(|w| w * k).collect() };
        }
        let total: f32 = widths.iter().sum::<f32>() + gaps;
        let r = self.row_beside(c, label, sub, row_h(), total);
        let mut out = None;
        let mut at = r.right() - 16.0 - total;
        for (k, name) in opts.iter().enumerate() {
            let id = self.nid();
            let bw = widths[k];
            let b = Rect::new(at, r.y + (r.h - 30.0) / 2.0, bw, 30.0);
            at += bw + 6.0;
            self.reg(&format!("{label}:{name}"), b);
            if self.ui.button(c, &t, id, b, name, sel == k) {
                out = Some(k);
            }
        }
        out
    }
    pub(super) fn row_button(&mut self, c: &mut Canvas, label: &str, sub: &str, btn: &str, primary: bool) -> bool {
        let t = self.tokens.clone();
        let bw = (c.text_width(btn, 14.0, true) + 24.0).max(120.0);
        let r = self.row_beside(c, label, sub, row_h(), bw);
        let id = self.nid();
        let b = Rect::new(r.right() - 16.0 - bw, r.y + (r.h - 30.0) / 2.0, bw, 30.0);
        self.reg(label, b);
        self.ui.button(c, &t, id, b, btn, primary)
    }
    pub(super) fn row_info(&mut self, c: &mut Canvas, label: &str, value: &str) {
        let t = self.tokens.clone();
        let most = (self.sp.w * 0.6).min((self.sp.w - 44.0 - c.text_width(label, 15.0, false)).max(self.sp.w * 0.35));
        let v = c.ellipsize(value, 14.0, false, most);
        let w = c.text_width(&v, 14.0, false);
        let r = self.row_beside(c, label, "", row_h() - 6.0, w);
        self.reg(label, r);
        c.text(r.right() - 16.0 - w, r.y + r.h / 2.0 + 5.0, &v, 14.0, false, t.text_dim);
    }
    fn list_row(&mut self, c: &mut Canvas, label: &str, selected: bool, h: f32) -> Option<Rect> {
        let t = self.tokens.clone();
        let r = Rect::new(self.sp.x + 6.0, self.sp.ry, self.sp.w - 12.0, h - 2.0);
        self.sp.ry += h;
        self.sp.first = false;
        if !self.visible(r) {
            return None;
        }
        let id = self.nid();
        self.ui.ids.push(id);
        let hov = self.ui.hover(r);
        if selected {
            c.fill_rrect(r, 9.0, [t.accent[0], t.accent[1], t.accent[2], 70]);
            c.stroke_rrect(r.inset(0.5), 9.0, 1.0, [t.accent[0], t.accent[1], t.accent[2], 170]);
        } else if hov {
            c.fill_rrect(r, 9.0, t.wash(22));
        }
        if self.ui.focus == Some(id) {
            c.stroke_rrect(r.inset(-1.0), 10.0, 2.0, t.text);
        }
        self.reg(label, r);
        if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
            self.ui_row_clicked = true;
        } else {
            self.ui_row_clicked = false;
        }
        Some(r)
    }
    fn error_line(&mut self, c: &mut Canvas) {
        if let Some(e) = self.sys.error.clone() {
            let t = self.tokens.clone();
            c.text(self.sp.x + 4.0, self.sp.y + 10.0, &e, 12.0, false, t.danger);
            self.sp.y += 26.0;
        }
    }

    // ------------------------------------------------------------------ pages
    pub(super) fn page_network(&mut self, c: &mut Canvas, _i: usize) {
        let t = self.tokens.clone();
        let s = self.sys.clone();
        if !s.wifi_present {
            self.card(c, row_h());
            self.row_info(c, "Wi-Fi", "No adapter found");
            c.text(self.sp.x + 4.0, self.sp.y, "Wired connections are managed by NetworkManager.", 12.0, false, t.text_dim);
            self.sp.y += 20.0;
            return self.network_extras(c);
        }
        self.card(c, row_h());
        let v = self.row_toggle(c, "Wi-Fi", &s.busy.clone().unwrap_or_else(|| s.wifi_status()), s.wifi_on);
        if v != s.wifi_on {
            self.svc(Cmd::WifiPower(v));
        }
        if !s.wifi_on {
            return self.network_extras(c);
        }
        self.caption(c, "Networks");
        let n = s.wifi_list.len();
        let h = (n.max(1) as f32) * list_row_h() + 8.0;
        let card = self.card(c, h);
        self.sp.ry = card.y + 4.0;
        if n == 0 {
            c.text(card.x + 18.0, card.y + 30.0, "No networks found. Try Scan.", 13.0, false, t.text_dim);
        }
        for net in s.wifi_list.iter() {
            let sel = self.net_sel.as_deref() == Some(net.ssid.as_str());
            if let Some(r) = self.list_row(c, &format!("net:{}", net.ssid), sel, list_row_h()) {
                if self.ui_row_clicked {
                    self.net_sel = Some(net.ssid.clone());
                    self.net_input = false;
                    self.net_password.clear();
                }
                let sig = net.signal;
                let lit = match sig {
                    0..=20 => 1,
                    21..=45 => 2,
                    46..=70 => 3,
                    _ => 4,
                };
                for k in 0..4 {
                    let hh = 4.0 + k as f32 * 3.0;
                    c.fill_rrect(Rect::new(r.x + 14.0 + k as f32 * 5.0, r.y + 28.0 - hh, 3.5, hh), 1.0, if k < lit { t.text } else { t.wash(60) });
                }
                c.text(r.x + 48.0, r.y + 26.0, &net.ssid, 14.0, net.active, t.text);
                let mut rx = r.right() - 14.0;
                if net.secured {
                    rx -= 12.0;
                    c.stroke_rrect(Rect::new(rx, r.y + 17.0, 11.0, 9.0), 2.0, 1.5, t.text_dim);
                    c.stroke_rrect(Rect::new(rx + 2.0, r.y + 11.0, 7.0, 8.0), 3.0, 1.4, t.text_dim);
                    rx -= 10.0;
                }
                if net.active {
                    let w = c.text_width("Connected", 12.0, false);
                    c.text(rx - w, r.y + 26.0, "Connected", 12.0, false, t.accent);
                }
            }
        }
        // actions for the selected network
        let sel = self.net_sel.as_ref().and_then(|ss| s.wifi_list.iter().find(|w| &w.ssid == ss).cloned());
        if let Some(net) = sel {
            let needs_pw = net.secured && !net.active;
            self.caption(c, &net.ssid);
            self.card(c, if needs_pw { row_h() * 2.0 } else { row_h() });
            let is_top = true;
            if needs_pw {
                let r = self.row_begin(c, "Password", "", row_h());
                let f = Rect::new(r.right() - 16.0 - 250.0, r.y + 10.0, 250.0, 34.0);
                self.ui.ids.push(self.sp.next_id + 1000);
                self.reg("Password", f);
                c.fill_rrect(f, 10.0, t.wash(30));
                c.stroke_rrect(f.inset(0.5), 10.0, 1.0, if self.net_input { t.accent } else { t.wash(50) });
                if self.ui.hover(f) && self.ui.clicked {
                    self.net_input = true;
                    self.net.focus = None;
                    self.ui.focus = None;
                }
                let mut password = std::mem::take(&mut self.net_password);
                let area = Rect::new(f.x + 12.0, f.y, f.w - 24.0, f.h);
                let style = Style::new(&t, 14.0, if self.net_input { "" } else { "Password" }).secret(true);
                self.line_box(c, "wifi password", f, area, &mut password, self.net_input && is_top, 128, style);
                self.net_password = password;
            }
            let label = if net.active { "Disconnect" } else { "Connect" };
            let r = self.row_begin(c, "", "", row_h());
            let id = self.nid();
            let b = Rect::new(r.right() - 16.0 - 110.0, r.y + 12.0, 110.0, 30.0);
            self.reg("Connect", b);
            let scan = Rect::new(b.x - 96.0, b.y, 86.0, 30.0);
            self.reg("Scan", scan);
            let id2 = self.nid();
            let go = (self.net_input && self.ui.activate) || self.ui.button(c, &t, id, b, label, !net.active);
            if self.ui.button(c, &t, id2, scan, "Scan", false) {
                self.svc(Cmd::Scan);
            }
            if go {
                if net.active {
                    self.svc(Cmd::WifiDisconnect);
                } else {
                    let pw = if needs_pw && !self.net_password.is_empty() { Some(std::mem::take(&mut self.net_password)) } else { None };
                    self.svc(Cmd::WifiConnect { ssid: net.ssid.clone(), password: pw });
                    self.net_input = false;
                }
            }
        } else {
            self.card(c, row_h());
            let r = self.row_begin(c, "", "", row_h());
            let id = self.nid();
            let scan = Rect::new(r.right() - 16.0 - 86.0, r.y + 12.0, 86.0, 30.0);
            self.reg("Scan", scan);
            c.text(r.x + 16.0, r.y + 32.0, "Select a network to connect.", 13.0, false, t.text_dim);
            if self.ui.button(c, &t, id, scan, "Scan", false) {
                self.svc(Cmd::Scan);
            }
        }
        self.error_line(c);
        self.network_extras(c);
    }

    pub(super) fn page_bluetooth(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let s = self.sys.clone();
        if !s.bt_present {
            self.card(c, row_h());
            self.row_info(c, "Bluetooth", "No adapter found");
            return;
        }
        self.card(c, row_h());
        let v = self.row_toggle(c, "Bluetooth", if s.bt_on { "On" } else { "Off" }, s.bt_on);
        if v != s.bt_on {
            self.bt_request(Cmd::BtPower(v));
        }
        if !s.bt_on {
            return;
        }
        self.bluetooth_discovery_section(c);
        self.caption(c, if self.bt.is_some() { "My devices" } else { "Devices" });
        let n = s.bt_devs.len();
        let open_rows: usize = s.bt_devs.iter().filter(|d| self.bt_open.as_deref() == Some(&d.addr)).map(|d| self.bluetooth_detail_rows(d)).sum();
        self.card(c, (n + open_rows).max(1) as f32 * row_h());
        if n == 0 {
            let empty = if self.bt.is_some() { "No paired devices yet. Choose Search to add one." } else { "No known devices. Pairing needs the Nacre session." };
            c.text(self.sp.x + 18.0, self.sp.ry + 32.0, empty, 13.0, false, t.text_dim);
        }
        for d in s.bt_devs.iter() {
            let is_open = self.bt_open.as_deref() == Some(&d.addr);
            let mut sub = d.kind().to_string();
            sub.push_str(if d.connected { " · Connected" } else if d.paired { " · Paired" } else { " · Not paired" });
            if let Some(b) = d.battery {
                sub.push_str(&format!(" · {b}%"));
            }
            let r = self.row_begin(c, &d.name, &sub, row_h());
            let row_hit = Rect::new(r.x, r.y, r.w - 140.0, r.h);
            self.reg(&format!("bt row:{}", d.name), row_hit);
            // a chevron: the row opens its details
            let (cx, cy) = (r.right() - 16.0 - 110.0 - 18.0, r.y + r.h / 2.0);
            if is_open {
                c.polyline(&[(cx - 4.0, cy - 2.0), (cx, cy + 3.0), (cx + 4.0, cy - 2.0)], 1.8, t.text_dim);
            } else {
                c.polyline(&[(cx - 2.0, cy - 4.0), (cx + 3.0, cy), (cx - 2.0, cy + 4.0)], 1.8, t.text_dim);
            }
            if self.ui.hover(row_hit) && self.ui.clicked {
                self.bt_open = if is_open { None } else { Some(d.addr.clone()) };
                self.bt_forget_armed = None;
                self.ui.clicked = false;
            }
            let id = self.nid();
            let b = Rect::new(r.right() - 16.0 - 110.0, r.y + 12.0, 110.0, 30.0);
            self.reg(&format!("bt:{}", d.name), b);
            let label = self.bt_button_label(d);
            if self.ui.button(c, &t, id, b, label, false) && label.ends_with("nect") {
                self.bt_request(Cmd::BtConnect { addr: d.addr.clone(), connect: !d.connected });
            }
            if is_open {
                self.row_info(c, "Type", d.kind());
                self.row_info(c, "Battery", &d.battery.map(|b| format!("{b}%")).unwrap_or_else(|| "Not reported".into()));
                let v = self.row_toggle(c, "Connect automatically", "Reconnects by itself when the device is switched on", d.trusted);
                if v != d.trusted {
                    self.bt_request(Cmd::BtTrust { addr: d.addr.clone(), trust: v });
                }
                self.bluetooth_device_extras(c, d);
                let armed = self.bt_forget_armed.as_deref() == Some(&d.addr);
                if self.row_button(c, "Forget this device", &d.addr, if armed { "Sure?" } else { "Forget" }, armed) {
                    if armed {
                        self.bt_request(Cmd::BtForget { addr: d.addr.clone() });
                        self.bt_forget_armed = None;
                        self.bt_open = None;
                    } else {
                        self.bt_forget_armed = Some(d.addr.clone());
                    }
                }
            }
        }
        if let Some(e) = self.bt_error() {
            c.text(self.sp.x + 4.0, self.sp.y + 10.0, &e, 12.0, false, t.danger);
            self.sp.y += 26.0;
        }
        self.error_line(c);
    }

    pub(super) fn page_sound(&mut self, c: &mut Canvas) {
        self.sound_settings(c);
        let s = self.sys.clone();
        let Some((v, muted)) = s.volume else {
            self.card(c, row_h());
            self.row_info(c, "Sound", "No audio service found");
            return;
        };
        let shown = self.pending_volume.map(|(p, _)| p).unwrap_or(v);
        self.caption(c, "Output");
        self.card(c, row_h() * 2.0);
        let nv = self.row_slider(c, "Output volume", &format!("{shown}%"), shown as f32, 0.0, 100.0);
        self.volume_changed(nv.round() as u8, shown);
        let on = self.row_toggle(c, "Sound on", if muted { "Muted" } else { "" }, !muted);
        if on == muted {
            self.svc(Cmd::SetMute(!on));
        }
        self.caption(c, "Output device");
        self.card(c, row_h());
        if s.sinks.is_empty() {
            self.row_info(c, "Output device", "None found");
        } else {
            let cur = s.sinks.iter().position(|k| k.default).unwrap_or(0);
            let names: Vec<String> = s.sinks.iter().map(|k| k.desc.clone()).collect();
            if let Some(i) = self.row_dropdown(c, "Output device", "Where sound plays", names, cur) {
                self.svc(Cmd::SetSink(s.sinks[i].name.clone()));
            }
        }
        self.caption(c, "Input");
        self.card(c, row_h());
        if s.sources.is_empty() {
            self.row_info(c, "Microphone", "None found");
        } else {
            let cur = s.sources.iter().position(|k| k.default).unwrap_or(0);
            let names: Vec<String> = s.sources.iter().map(|k| k.desc.clone()).collect();
            if let Some(i) = self.row_dropdown(c, "Microphone", "What applications record from", names, cur) {
                self.svc(Cmd::SetSource(s.sources[i].name.clone()));
            }
        }
    }

    pub(super) fn page_power(&mut self, c: &mut Canvas) {
        let s = self.sys.clone();
        self.caption(c, "Battery & display");
        self.card(c, row_h() * 2.0 - 6.0);
        match s.battery {
            Some((p, ch)) => self.row_info(c, "Battery", &format!("{p}%{}", if ch { " · charging" } else { "" })),
            None => self.row_info(c, "Battery", "No battery (desktop computer)"),
        }
        match s.brightness {
            Some((cur, max)) => {
                let nv = self.row_slider(c, "Screen brightness", &format!("{:.0}%", cur as f32 * 100.0 / max as f32), cur as f32, 0.0, max as f32);
                if (nv - cur as f32).abs() >= 1.0 {
                    self.svc(Cmd::SetBrightness(nv.round() as u32));
                }
            }
            None => self.row_info(c, "Screen brightness", "No built-in backlight"),
        }
        if let (Some(active), true) = (s.power_profile.clone(), !s.power_profiles.is_empty()) {
            self.caption(c, "Performance");
            self.card(c, row_h());
            let order = ["power-saver", "balanced", "performance"];
            let names: Vec<&str> = order.iter().copied().filter(|p| s.power_profiles.iter().any(|x| x == p)).collect();
            let labels: Vec<&str> = names.iter().map(|p| match *p { "power-saver" => "Saver", "balanced" => "Balanced", _ => "Performance" }).collect();
            let at = names.iter().position(|p| *p == active).unwrap_or(0);
            let sub = match active.as_str() { "power-saver" => "Longer battery life, a slower computer", "performance" => "Everything the computer can do, more heat and noise", _ => "A good mix of speed and battery life" };
            if let Some(k) = self.row_segmented(c, "Power mode", sub, &labels, at) {
                self.svc(Cmd::SetPowerProfile(names[k].to_string()));
            }
        }
        self.idle_settings(c);
        self.caption(c, "Session");
        self.card(c, row_h() * 4.0);
        let actions = [("Lock", None, "Lock"), ("Sleep", Some(PowerAction::Suspend), "Sleep"), ("Restart", Some(PowerAction::Reboot), "Restart"), ("Shut down", Some(PowerAction::PowerOff), "Shut Down")];
        for (label, act, btn) in actions {
            let armed = matches!((act, self.power_armed), (Some(a), Some(b)) if a == b);
            let sub = if act.is_some() { "Asks you to confirm" } else { "" };
            let label_btn = if armed { "Sure?" } else { btn };
            if self.row_button(c, label, sub, label_btn, armed) {
                match act {
                    None => self.svc(Cmd::Power(PowerAction::Lock)),
                    Some(a) if armed => {
                        self.power_armed = None;
                        self.power_pending = None;
                        self.svc(Cmd::Power(a));
                    }
                    Some(a) => {
                        self.power_armed = Some(a);
                        self.power_pending = Some((a, self.clock_ms));
                    }
                }
            }
        }
        if let Some((_, t0)) = self.power_pending {
            if self.clock_ms - t0 > 5000.0 {
                self.power_pending = None;
                self.power_armed = None;
            }
        }
        self.error_line(c);
    }


    /// When an idle computer dims, turns the screen off and sleeps, and what the lid does.
    fn idle_settings(&mut self, c: &mut Canvas) {
        use crate::desktop::power::{minutes_label, LID_NAMES, MINUTES};
        let options = || MINUTES.iter().map(|m| minutes_label(*m)).collect::<Vec<_>>();
        let at = |m: u32| MINUTES.iter().position(|x| *x == m).unwrap_or(0);
        if !self.power.managed {
            self.caption(c, "When idle (used when Nacre runs the screen itself, not in a window)");
        } else {
            self.caption(c, if self.on_battery() { "When idle on mains power" } else { "When idle on mains power (in use now)" });
        }
        self.card(c, row_h() * 2.0);
        let v = self.settings.screen_off_min;
        if let Some(k) = self.row_dropdown(c, "Turn off the screen", "On mains power", options(), at(v)) {
            self.settings.screen_off_min = MINUTES[k];
        }
        let v = self.settings.sleep_min;
        if let Some(k) = self.row_dropdown(c, "Put the computer to sleep", "On mains power", options(), at(v)) {
            self.settings.sleep_min = MINUTES[k];
        }
        self.caption(c, if self.on_battery() { "When idle on battery (in use now)" } else { "When idle on battery" });
        self.card(c, row_h() * 2.0);
        let v = self.settings.battery_screen_off_min;
        if let Some(k) = self.row_dropdown(c, "Turn off the screen on battery", "Laptops", options(), at(v)) {
            self.settings.battery_screen_off_min = MINUTES[k];
        }
        let v = self.settings.battery_sleep_min;
        if let Some(k) = self.row_dropdown(c, "Sleep on battery", "Laptops", options(), at(v)) {
            self.settings.battery_sleep_min = MINUTES[k];
        }
        self.caption(c, "Screen and lid");
        self.card(c, row_h() * 3.0);
        let v = self.settings.dim_before_off;
        self.settings.dim_before_off = self.row_toggle(c, "Dim before turning off", "Twenty seconds' notice", v);
        let v = self.settings.lock_on_screen_off;
        self.settings.lock_on_screen_off = self.row_toggle(c, "Lock when the screen turns off", "Needs your password to come back", v);
        let v = self.settings.lid_close as usize;
        if let Some(k) = self.row_segmented(c, "Closing the lid", "Ignored with a second screen attached", &LID_NAMES, v.min(2)) {
            self.settings.lid_close = k as u8;
        }
    }

    /// The links to a page's sub-pages (like macOS: icon, name, what is in it, a chevron).
    pub(super) fn page_links(&mut self, c: &mut Canvas, win: usize, page: usize) {
        let children: Vec<&'static PageDef> = page_children(page).collect();
        if children.is_empty() {
            return;
        }
        let t = self.tokens.clone();
        let h = 50.0f32;
        let card = self.card(c, children.len() as f32 * h);
        for (k, d) in children.into_iter().enumerate() {
            let r = Rect::new(card.x, card.y + k as f32 * h, card.w, h);
            let id = self.nid();
            self.ui.ids.push(id);
            self.reg(&format!("nav:{}", d.title), r);
            let hov = self.ui.hover(r);
            if hov {
                c.fill_rrect(r.inset(3.0), 11.0, t.wash(18));
            }
            if self.ui.focus == Some(id) {
                c.stroke_rrect(r.inset(2.0), 12.0, 2.0, t.text);
            }
            if k > 0 {
                c.fill_rrect(Rect::new(r.x + 52.0, r.y, r.w - 68.0, 1.0), 0.0, t.wash(20));
            }
            glyph_page_icon(c, Rect::new(r.x + 16.0, r.y + 12.0, 26.0, 26.0), d.id);
            c.text(r.x + 54.0, r.y + 23.0, d.title, 15.0, false, t.text);
            let about = c.ellipsize(d.about, 12.0, false, r.w - 100.0);
            c.text(r.x + 54.0, r.y + 40.0, &about, 12.0, false, t.text_dim);
            let (cx, cy) = (r.right() - 22.0, r.y + h / 2.0);
            c.polyline(&[(cx - 3.0, cy - 6.0), (cx + 3.0, cy), (cx - 3.0, cy + 6.0)], 1.8, t.text_dim);
            if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                self.windows[win].page = d.id;
                self.ui.clicked = false;
            }
        }
    }

    /// The General page: its sub-pages are listed above; below, the tools that live in the Task Manager.
    pub(super) fn page_general_tools(&mut self, c: &mut Canvas) {
        self.card(c, row_h() * 2.0);
        if self.row_button(c, "Startup apps", "What starts when you sign in", "Open", false) {
            self.open_task_manager(2);
        }
        if self.row_button(c, "Task Manager", "Processes and performance (Ctrl+Shift+Esc)", "Open", false) {
            self.open_task_manager(0);
        }
    }

    pub(super) fn page_about(&mut self, c: &mut Canvas) {
        let card = self.card(c, 104.0);
        let t = self.tokens.clone();
        glass_ui::brand::mark(c, Rect::new(card.x + 20.0, card.y + 20.0, 64.0, 64.0));
        c.text(card.x + 102.0, card.y + 50.0, "Nacre", 26.0, true, t.text);
        c.text(card.x + 102.0, card.y + 72.0, "A desktop with a pearl finish", 13.0, false, t.text_dim);
        self.card(c, (row_h() - 6.0) * 4.0);
        self.row_info(c, "Nacre Desktop", "0.1 (development)");
        let r = if self.renderer_info.is_empty() { "unknown".to_string() } else { self.renderer_info.clone() };
        self.row_info(c, "Renderer", &r);
        self.row_info(c, "Display", &format!("{} × {}", self.w as u32, self.h as u32));
        self.row_info(c, "Applications", &format!("{} installed", self.installed.len()));
        self.caption(c, "Speed");
        let lines = self.frame_report.len().max(1) as f32;
        self.card(c, row_h() + (row_h() - 6.0) * lines);
        let v = self.row_toggle(c, "Show frame times", "Timings of the desktop's frames at the top right of the screen", self.settings.show_frame_times);
        self.settings.show_frame_times = v;
        if self.frame_report.is_empty() {
            self.row_info(c, "Frame times", "Measured while the desktop runs on a display");
        }
        for l in self.frame_report.clone() {
            let (name, rest) = l.split_once(": ").unwrap_or(("", &l));
            self.row_info(c, name, rest);
        }
    }

    pub(super) fn page_datetime(&mut self, c: &mut Canvas) {
        self.card(c, row_h() * 3.0 - 6.0);
        let v = self.row_toggle(c, "24-hour clock", "Off shows 12-hour time with AM/PM", self.settings.clock_24h);
        self.settings.clock_24h = v;
        let v = self.row_toggle(c, "Show date in taskbar", "", self.settings.clock_show_date);
        self.settings.clock_show_date = v;
        let (time, date) = clock_strings(self.settings.clock_24h, true);
        self.row_info(c, "Now", &format!("{time}  ·  {date}"));
    }

    pub(super) fn page_reset(&mut self, c: &mut Canvas) {
        self.card(c, row_h());
        let label = if self.reset_armed { "Sure?" } else { "Reset…" };
        if self.row_button(c, "Reset all settings", "Restores every setting to its default", label, self.reset_armed) {
            if self.reset_armed {
                let extra = std::mem::take(&mut self.settings.extra);
                self.settings = Settings { extra, ..Settings::default() };
                self.reset_armed = false;
            } else {
                self.reset_armed = true;
            }
        }
    }

    /// Default apps: the web browser, and what opens each kind of file.
    pub(super) fn page_defaults(&mut self, c: &mut Canvas) {
        self.page_browser(c);
        self.caption(c, "Files");
        if self.assoc.is_none() {
            self.assoc = Some(glass_ui::mime::Associations::load());
        }
        let assoc = self.assoc.clone().unwrap_or_default();
        let browser = glass_ui::mime::browser_id(&self.settings.default_browser, &self.installed);
        self.card(c, row_h() * glass_ui::mime::CATEGORIES.len() as f32);
        for (id, label, mimes) in glass_ui::mime::CATEGORIES {
            // every app that opens one of the kind's types, by name
            let apps: Vec<(String, String)> = self.installed.iter().filter(|a| mimes.iter().any(|m| glass_ui::mime::handles(a, m))).map(|a| (a.id.clone(), a.name.clone())).collect();
            if apps.is_empty() {
                self.row_info(c, label, "No application installed");
                continue;
            }
            let current = assoc.default_for(mimes[0], &self.installed, &browser).map(|a| a.id.clone()).unwrap_or_default();
            let at = apps.iter().position(|(a, _)| *a == current).unwrap_or(usize::MAX);
            let mut names: Vec<String> = apps.iter().map(|(_, n)| n.clone()).collect();
            let at = if at == usize::MAX {
                names.insert(0, "Not set".into());
                None
            } else {
                Some(at)
            };
            let about = match id {
                "video" => "Films and clips",
                "audio" => "Songs and recordings",
                "image" => "Photos, GIFs and drawings",
                "pdf" => "Opens in your web browser unless you pick another",
                "text" => "Notes, logs and source code",
                _ => "Zip, tar and other bundles",
            };
            if let Some(k) = self.row_dropdown(c, label, about, names, at.unwrap_or(0)) {
                let k = if at.is_none() { k.checked_sub(1) } else { Some(k) };
                if let Some((app, _)) = k.and_then(|k| apps.get(k)) {
                    match glass_ui::mime::set_default(mimes, app) {
                        Ok(()) => self.assoc = None,
                        Err(e) => {
                            self.notify("Default apps", &format!("Could not save: {e}"));
                        }
                    }
                }
            }
        }
        self.sp.y += 4.0;
        c.text(self.sp.x + 4.0, self.sp.y, "Right-click a file in Files to open it with something else.", 12.0, false, self.tokens.text_dim);
        self.sp.y += 20.0;
    }

    /// Default web browser: every link opened anywhere in the session goes to the chosen one.
    pub(super) fn page_browser(&mut self, c: &mut Canvas) {
        self.caption(c, "Default web browser");
        let list: Vec<(String, String)> = crate::links::browsers(&self.installed).iter().map(|b| (b.id.clone(), b.name.clone())).collect();
        if list.is_empty() {
            self.card(c, row_h());
            self.row_info(c, "Web browser", "None installed");
            return;
        }
        let cur = crate::links::chosen(&self.settings, &self.installed).map(|b| b.id.clone()).unwrap_or_default();
        self.card(c, row_h() * 2.0);
        let at = list.iter().position(|(id, _)| *id == cur).unwrap_or(0);
        let names: Vec<String> = list.iter().map(|(_, n)| n.clone()).collect();
        if let Some(i) = self.row_dropdown(c, "Web browser", "Links from every app open in it", names, at) {
            self.settings.default_browser = list[i].0.clone();
        }
        if self.row_button(c, "Open a test link", "Links from every app and window use this browser", "Open", false) {
            self.open_url("https://example.org/");
        }
    }

    pub(super) fn page_appearance(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        self.caption(c, "Mode");
        self.card(c, row_h() * 3.0);
        let th = self.settings.theme.min(2);
        if let Some(k) = self.row_segmented(c, "Mode", ["Light", "Dark", "Auto"][th], &["Light", "Dark", "Auto"], th) {
            self.settings.theme = k;
        }
        let ds = self.settings.dark_style.min(3);
        if let Some(k) = self.row_segmented(c, "Dark style", DARK_STYLES[ds], &DARK_STYLES, ds) {
            self.settings.dark_style = k;
            self.settings.theme = 1;
        }
        let ls = self.settings.light_style.min(3);
        if let Some(k) = self.row_segmented(c, "Light style", LIGHT_STYLES[ls], &LIGHT_STYLES, ls) {
            self.settings.light_style = k;
            self.settings.theme = 0;
        }
        self.caption(c, "Accent colour");
        // beside the label when they all fit there, else on lines of their own below it
        const STEP: f32 = 30.0;
        let beside = self.sp.w - 170.0 >= ACCENTS.len() as f32 * STEP;
        let per_line = if beside { ACCENTS.len() } else { (((self.sp.w - 28.0) / STEP) as usize).max(1) };
        let below = if beside { 0.0 } else { ACCENTS.len().div_ceil(per_line) as f32 * 34.0 + 6.0 };
        self.card(c, row_h() + below);
        let r = self.row_begin(c, "Accent colour", ACCENTS[self.settings.accent.min(ACCENTS.len() - 1)].0, row_h());
        self.sp.ry += below;
        for (k, (name, col)) in ACCENTS.iter().enumerate() {
            let id = self.nid();
            self.ui.ids.push(id);
            let sw = if beside {
                Rect::new(r.right() - 16.0 - (ACCENTS.len() - k) as f32 * STEP, r.y + (r.h - 28.0) / 2.0, 28.0, 28.0)
            } else {
                Rect::new(r.x + 14.0 + (k % per_line) as f32 * STEP, r.bottom() + (k / per_line) as f32 * 34.0, 28.0, 28.0)
            };
            self.reg(&format!("accent:{name}"), sw);
            c.fill_circle(sw.x + 14.0, sw.y + 14.0, 11.0, *col);
            let hov = self.ui.hover(sw);
            if self.settings.accent == k {
                c.stroke_rrect(sw.inset(1.5), 13.0, 2.0, t.text);
            } else if hov {
                c.stroke_rrect(sw.inset(1.5), 13.0, 1.5, t.wash(120));
            }
            if self.ui.focus == Some(id) {
                c.stroke_rrect(sw.inset(-1.0), 15.0, 2.0, t.text);
            }
            if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                self.settings.accent = k;
            }
        }
        self.caption(c, "Colour tint");
        let on = self.settings.tint_on;
        self.card(c, row_h() * if on { 5.0 } else { 1.0 });
        let v = self.row_toggle(c, "Tint with a colour", "Frosts the glass and solid surfaces in a colour", self.settings.tint_on);
        self.settings.tint_on = v;
        if self.settings.tint_on {
            let r = self.row_begin(c, "Colour", "", row_h());
            let swatches: [(f32, f32, &str); 13] = [(0.0, 0.7, "Red"), (24.0, 0.8, "Orange"), (42.0, 0.85, "Amber"), (58.0, 0.8, "Yellow"), (90.0, 0.6, "Lime"), (140.0, 0.55, "Green"), (172.0, 0.6, "Teal"), (192.0, 0.7, "Cyan"), (215.0, 0.75, "Blue"), (250.0, 0.6, "Indigo"), (280.0, 0.55, "Violet"), (320.0, 0.6, "Pink"), (0.0, 0.0, "Gray")];
            let step = 29.0;
            for (k, (hue, sat, name)) in swatches.iter().enumerate() {
                let id = self.nid();
                self.ui.ids.push(id);
                let sw = Rect::new(r.right() - 16.0 - swatches.len() as f32 * step + k as f32 * step, r.y + (r.h - 24.0) / 2.0, 24.0, 24.0);
                self.reg(&format!("Colour:{name}"), sw);
                let col = if *sat == 0.0 { [150, 154, 162, 255] } else { glass_ui::tokens::hsl(*hue, 0.7, 0.55) };
                c.fill_circle(sw.x + 12.0, sw.y + 12.0, 10.0, col);
                let chosen = if *sat == 0.0 { self.settings.tint_sat < 0.05 } else { self.settings.tint_sat >= 0.05 && (self.settings.tint_hue - hue).abs().min(360.0 - (self.settings.tint_hue - hue).abs()) < 12.0 };
                let hov = self.ui.hover(sw);
                if chosen {
                    c.stroke_rrect(sw.inset(1.0), 12.0, 2.0, t.text);
                } else if hov {
                    c.stroke_rrect(sw.inset(1.0), 12.0, 1.5, t.wash(120));
                }
                if self.ui.focus == Some(id) {
                    c.stroke_rrect(sw.inset(-1.5), 13.5, 2.0, t.text);
                }
                if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                    self.settings.tint_hue = *hue;
                    self.settings.tint_sat = if *sat == 0.0 { 0.0 } else { *sat };
                }
            }
            let a = self.settings.tint_amount;
            self.settings.tint_amount = self.row_slider(c, "Strength", &format!("{:.0}%", a * 100.0), a, 0.0, 1.0);
            let sa = self.settings.tint_sat;
            self.settings.tint_sat = self.row_slider(c, "Colour saturation", &format!("{:.0}%", sa * 100.0), sa, 0.0, 1.0);
            let v = self.row_toggle(c, "Tint icons", "Recolour app icons to match", self.settings.tint_icons);
            self.settings.tint_icons = v;
        }
        self.caption(c, "Surfaces");
        self.card(c, row_h() * 3.0);
        let dn = self.settings.density.min(2);
        if let Some(k) = self.row_segmented(c, "Density", ["Tighter spacing", "Balanced", "Roomier"][dn], &["Compact", "Comfortable", "Spacious"], dn) {
            self.settings.density = k;
        }
        let v = self.row_toggle(c, "Opaque windows", "Replace glass with solid surfaces", self.settings.opaque);
        self.settings.opaque = v;
        let gq = self.settings.glass_quality.min(3) as usize;
        let sub = if gq == 0 && !self.glass_note.is_empty() { self.glass_note.clone() } else { ["Chosen from how fast the graphics are", "All the glass effects", "Without the lens's extra blur", "Flat tinted panes, the lightest"][gq].to_string() };
        if let Some(k) = self.row_segmented(c, "Glass quality", &sub, &["Automatic", "Full", "Reduced", "Flat"], gq) {
            self.settings.glass_quality = k as u8;
        }
    }

    /// The pack the current animation settings match.
    fn current_pack(&self) -> Option<usize> {
        let s = &self.settings;
        glass_ui::anim::PACKS.iter().position(|p| s.anim_window == p.2 && (s.anim_speed - p.3).abs() < 0.01 && (s.anim_bounce - p.4).abs() < 0.01 && s.anim_hover == p.5 && s.anim_press == p.6)
    }
    pub(super) fn page_animations(&mut self, c: &mut Canvas) {
        use glass_ui::anim::{effect, hover, PACKS};
        let t = self.tokens.clone();
        self.caption(c, "Preview");
        let card = self.card(c, 120.0);
        // a little window opening and closing with the current effect, speed and bounce
        let period = 2200.0;
        let open = (self.clock_ms % period) < period * 0.62;
        let sp = &mut self.anim_demo;
        sp.target = if open { 1.0 } else { 0.0 };
        (sp.omega, sp.zeta) = if open { glass_ui::anim::SPRING_POP } else { glass_ui::anim::SPRING_SMOOTH };
        let dt = (self.clock_ms - self.anim_demo_at).clamp(0.0, 100.0);
        self.anim_demo_at = self.clock_ms;
        sp.step(dt, self.tokens.reduced_motion || self.settings.anim_window == effect::NONE);
        let e = sp.x;
        let full = Rect::new(card.x + card.w / 2.0 - 70.0, card.y + 18.0, 140.0, 80.0);
        let icon = (card.x + 40.0, card.bottom() - 20.0);
        c.fill_rrect(Rect::new(icon.0 - 11.0, icon.1 - 11.0, 22.0, 22.0), 6.0, t.accent);
        let k = e.clamp(0.0, 1.1);
        let (sc, ax, ay, dy) = match self.settings.anim_window {
            effect::GENIE => (0.1 + 0.9 * k, icon.0, icon.1, 0.0),
            effect::ZOOM => (0.86 + 0.14 * k, full.x + 70.0, full.y + 40.0, 0.0),
            effect::POP => (0.55 + 0.45 * k, full.x + 70.0, full.y + 40.0, 0.0),
            effect::SLIDE => (1.0, 0.0, 0.0, (1.0 - e) * 40.0),
            _ => (1.0, 0.0, 0.0, 0.0),
        };
        let a = e.clamp(0.0, 1.0);
        if a > 0.02 {
            let r = Rect::new(ax + (full.x - ax) * sc, ay + (full.y - ay) * sc + dy, full.w * sc, full.h * sc);
            c.push_clip(card);
            c.fill_rrect(r, 10.0 * sc, [t.opaque_card[0], t.opaque_card[1], t.opaque_card[2], (240.0 * a) as u8]);
            c.stroke_rrect(r.inset(0.5), 10.0 * sc, 1.0, t.wash((90.0 * a) as u8));
            c.fill_rrect(Rect::new(r.x + 8.0 * sc, r.y + 8.0 * sc, r.w * 0.45, 6.0 * sc), 3.0, [t.accent[0], t.accent[1], t.accent[2], (220.0 * a) as u8]);
            c.pop_clip();
        }
        self.settings_busy = true;

        self.caption(c, "Animation pack");
        self.card(c, row_h());
        let cur = self.current_pack();
        let names: Vec<String> = PACKS.iter().map(|p| p.0.to_string()).chain(cur.is_none().then(|| "Custom".to_string())).collect();
        let about = cur.map(|i| PACKS[i].1).unwrap_or("Your own mix");
        if let Some(i) = self.row_dropdown(c, "Pack", about, names, cur.unwrap_or(PACKS.len())) {
            if let Some(p) = PACKS.get(i) {
                let s = &mut self.settings;
                (s.anim_window, s.anim_speed, s.anim_bounce, s.anim_hover, s.anim_press) = (p.2, p.3, p.4, p.5, p.6);
            }
        }
        self.caption(c, "Windows");
        self.card(c, row_h() * 4.0);
        let w = self.settings.anim_window.min(5);
        if let Some(i) = self.row_dropdown(c, "Window effect", "Opening, closing and minimizing", effect::NAMES.iter().map(|s| s.to_string()).collect(), w) {
            self.settings.anim_window = i;
        }
        let held = self.settings.anim_drag.min(drag_fx::STILL);
        if let Some(i) = self.row_dropdown(c, "While dragging", drag_fx::about(held), drag_fx::NAMES.iter().map(|s| s.to_string()).collect(), held) {
            self.settings.anim_drag = i;
        }
        let sp = self.settings.anim_speed;
        self.settings.anim_speed = self.row_slider(c, "Speed", &format!("{:.0}%", sp * 100.0), sp, 0.5, 2.0);
        let b = self.settings.anim_bounce;
        self.settings.anim_bounce = self.row_slider(c, "Bounciness", &if b < 0.05 { "None".to_string() } else { format!("{:.0}%", b * 100.0) }, b, 0.0, 2.0);
        self.caption(c, "Interactions");
        let h = self.settings.anim_hover.min(3);
        self.card(c, row_h() * if h == hover::MAGNIFY { 5.0 } else { 4.0 });
        if let Some(i) = self.row_dropdown(c, "Taskbar hover", "What an icon does under the pointer", hover::NAMES.iter().map(|s| s.to_string()).collect(), h) {
            self.settings.anim_hover = i;
        }
        if h == hover::MAGNIFY {
            let m = self.settings.bar_magnify;
            self.settings.bar_magnify = self.row_slider(c, "Magnification", &format!("{:.0}%", m * 100.0), m, 0.0, 0.6);
        }
        let v = self.row_toggle(c, "Press feedback", "Icons dip while pressed", self.settings.anim_press);
        self.settings.anim_press = v;
        let v = self.row_toggle(c, "Wavy sliders", "A moving wave along a slider while you adjust it", self.settings.slider_waves);
        if v != self.settings.slider_waves {
            self.settings.slider_waves = v;
            self.settings_dirty = true;
        }
        let v = self.row_toggle(c, "Reduce motion", "Turns all movement off, whatever is chosen here", self.settings.reduced_motion);
        self.settings.reduced_motion = v;
    }

    pub(super) fn page_icons(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        self.caption(c, "Preview");
        let card = self.card(c, 96.0);
        // built-in icons and the first few installed ones, as they look everywhere
        let mut x = card.x + 18.0;
        use glass_ui::icons::{app_icon, themed_icon, Icon};
        for icon in [Icon::Files, Icon::Settings, Icon::Notes, Icon::Launcher] {
            app_icon(c, Rect::new(x, card.y + 20.0, 56.0, 56.0), icon);
            x += 70.0;
        }
        for i in 0..self.installed.len() {
            if x + 56.0 > card.right() - 12.0 {
                break;
            }
            if let Some(pm) = self.installed_icon(i) {
                themed_icon(c, Rect::new(x, card.y + 20.0, 56.0, 56.0), &pm);
                x += 70.0;
            }
        }
        self.caption(c, "Style");
        let style = self.settings.icon_style.min(3);
        self.card(c, row_h() * if style == 0 { 1.0 } else if self.settings.icon_match_accent { 2.0 } else { 3.0 });
        let about = ["Their own colours", "One colour", "White on glass", "On dark tiles"][style];
        if let Some(k) = self.row_segmented(c, "Icon style", about, &glass_ui::icons::style::NAMES, style) {
            self.settings.icon_style = k;
        }
        if style != 0 {
            let v = self.row_toggle(c, "Match the accent colour", "Or choose a colour for the icons", self.settings.icon_match_accent);
            self.settings.icon_match_accent = v;
            if !self.settings.icon_match_accent {
                let r = self.row_begin(c, "Icon colour", "", row_h());
                let swatches: [(f32, &str); 12] = [(0.0, "Red"), (24.0, "Orange"), (42.0, "Amber"), (58.0, "Yellow"), (90.0, "Lime"), (140.0, "Green"), (172.0, "Teal"), (192.0, "Cyan"), (215.0, "Blue"), (250.0, "Indigo"), (280.0, "Violet"), (320.0, "Pink")];
                let step = 29.0;
                for (k, (hue, name)) in swatches.iter().enumerate() {
                    let id = self.nid();
                    self.ui.ids.push(id);
                    let sw = Rect::new(r.right() - 16.0 - swatches.len() as f32 * step + k as f32 * step, r.y + (r.h - 24.0) / 2.0, 24.0, 24.0);
                    self.reg(&format!("Icon colour:{name}"), sw);
                    c.fill_circle(sw.x + 12.0, sw.y + 12.0, 10.0, glass_ui::tokens::hsl(*hue, 0.75, 0.56));
                    let hov = self.ui.hover(sw);
                    if (self.settings.icon_hue - hue).abs() < 6.0 {
                        c.stroke_rrect(sw.inset(1.0), 12.0, 2.0, t.text);
                    } else if hov {
                        c.stroke_rrect(sw.inset(1.0), 12.0, 1.5, t.wash(120));
                    }
                    if self.ui.focus == Some(id) {
                        c.stroke_rrect(sw.inset(-1.5), 13.5, 2.0, t.text);
                    }
                    if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                        self.settings.icon_hue = *hue;
                    }
                }
            }
        }
    }

    pub(super) fn page_wallpaper(&mut self, c: &mut Canvas) {
        self.caption(c, "Wallpaper");
        self.card(c, row_h());
        let wp = self.settings.wallpaper.min(3);
        // the chosen picture by name (a built-in one when none is chosen from the library)
        let id = self.settings.wallpaper_id.clone();
        let picture = self.library_entry(&id).map(|e| format!("{}: {}", e.group, e.name)).unwrap_or_else(|| glass_ui::wallpaper::PICTURES[self.settings.wallpaper_pic.min(15)].0.to_string());
        if let Some(k) = self.row_segmented(c, "Wallpaper", ["Silk, follows the palette", "Soft colour blobs", "One palette colour", picture.as_str()][wp], &["Silk", "Aurora", "Solid", "Picture"], wp) {
            self.settings.wallpaper = k;
        }
        self.wallpaper_library_ui(c);
    }

    pub(super) fn page_fonts(&mut self, c: &mut Canvas) {
        self.font_section(c);
    }

    /// A small screen showing how maximized and split windows will sit.
    fn gap_preview(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let card = self.card(c, 132.0);
        let st = &self.settings;
        for (k, split) in [false, true].into_iter().enumerate() {
            let w = ((card.w - 48.0) / 2.0).min(190.0);
            let screen = Rect::new(card.x + 16.0 + k as f32 * (w + 16.0), card.y + 12.0, w, w * 0.5);
            c.fill_rrect(screen, 6.0, t.wash(30));
            // drawn at a sixth of the real size, so small gaps still show
            let s = |v: f32| v / 3.0;
            let bar = Rect::new(screen.x + 6.0, screen.bottom() - 12.0, screen.w - 12.0, 8.0);
            c.fill_rrect(bar, 3.0, t.wash(90));
            let area = Rect::new(screen.x + s(st.win_gap_edge), screen.y + s(st.win_gap_edge), screen.w - 2.0 * s(st.win_gap_edge), bar.y - s(st.win_gap_bar) - screen.y - s(st.win_gap_edge));
            let rad = if st.win_square_snapped { 0.0 } else { (st.win_radius / 3.0).max(0.0) };
            let g = s(st.win_gap_split);
            let accent = [t.accent[0], t.accent[1], t.accent[2], 210];
            if split {
                let half = (area.w - g) / 2.0;
                c.fill_rrect(Rect::new(area.x, area.y, half, area.h), rad, accent);
                c.fill_rrect(Rect::new(area.x + half + g, area.y, half, area.h), rad, accent);
            } else {
                c.fill_rrect(area, rad, accent);
            }
            c.text(screen.x, screen.bottom() + 17.0, if split { "Split" } else { "Maximized" }, 12.0, false, t.text_dim);
        }
    }
    pub(super) fn page_windows(&mut self, c: &mut Canvas) {
        self.caption(c, "Maximized and split windows");
        self.gap_preview(c);
        self.card(c, row_h() * 4.0);
        let px = |v: f32| if v < 0.5 { "None".to_string() } else { format!("{v:.0} px") };
        let v = self.settings.win_gap_edge;
        self.settings.win_gap_edge = self.row_slider(c, "Gap to screen edges", &px(v), v, 0.0, 64.0).round();
        let v = self.settings.win_gap_bar;
        self.settings.win_gap_bar = self.row_slider(c, "Gap to the taskbar", &px(v), v, 0.0, 64.0).round();
        let v = self.settings.win_gap_split;
        self.settings.win_gap_split = self.row_slider(c, "Gap between split windows", &px(v), v, 0.0, 64.0).round();
        let v = self.settings.win_square_snapped;
        self.settings.win_square_snapped = self.row_toggle(c, "Square corners", "On maximized and split windows", v);
        self.electric_settings(c);
        self.caption(c, "Title bar");
        self.card(c, row_h() * 4.0);
        let th = self.settings.title_height;
        self.settings.title_height = self.row_slider(c, "Title bar height", &format!("{th:.0} px"), th, 24.0, 64.0);
        let b = self.settings.win_button_size;
        self.settings.win_button_size = self.row_slider(c, "Button size", &format!("{b:.0} px"), b, 16.0, 36.0).round();
        let ts = self.settings.win_title_size;
        self.settings.win_title_size = self.row_slider(c, "Title text size", &format!("{ts:.0} px"), ts, 11.0, 20.0).round();
        let left = self.settings.win_buttons_left;
        if let Some(k) = self.row_segmented(c, "Window buttons", if left { "Left, like macOS" } else { "Right, like Windows" }, &["Right", "Left"], left as usize) {
            self.settings.win_buttons_left = k == 1;
        }
        self.caption(c, "Window frames");
        self.card(c, row_h() * 4.0);
        let st = self.settings.clone();
        self.settings.win_radius = self.row_slider(c, "Corner radius", &format!("{:.0} px", st.win_radius), st.win_radius, 0.0, 32.0);
        self.settings.win_border = self.row_slider(c, "Border", &format!("{:.0}%", st.win_border * 100.0), st.win_border, 0.0, 1.0);
        let sh = self.settings.win_shadow;
        self.settings.win_shadow = self.row_slider(c, "Shadow", &if sh < 0.01 { "None".to_string() } else { format!("{:.0}%", sh * 100.0) }, sh, 0.0, 2.0);
        self.settings.win_pad = self.row_slider(c, "Content padding", "Space between the frame and the app", st.win_pad, 0.0, 14.0);
    }

    /// The built-in picture pack as a grid of thumbnails under the wallpaper row.
    fn wallpaper_grid(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let n = glass_ui::wallpaper::PICTURES.len();
        let (cols, gap) = (8usize, 8.0f32);
        let tw = ((self.sp.w - 32.0 - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let th = (tw * 9.0 / 16.0).floor();
        let rows = n.div_ceil(cols);
        let card = self.card(c, rows as f32 * (th + gap) + gap + 22.0);
        // make a few previews per frame so opening the page never stalls
        if self.wp_thumbs.len() != n {
            self.wp_thumbs = vec![None; n];
        }
        let mut budget = 4;
        for i in 0..n {
            if self.wp_thumbs[i].is_none() && budget > 0 {
                budget -= 1;
                let (pw, ph) = ((tw * 2.0) as u32, (th * 2.0) as u32);
                self.wp_thumbs[i] = Some(std::sync::Arc::new(glass_ui::wallpaper::thumbnail(i, pw, ph)));
            }
        }
        c.text(card.x + 16.0, card.y + 18.0, "Pictures", 12.0, true, t.text_dim);
        for i in 0..n {
            let (col, row) = (i % cols, i / cols);
            let r = Rect::new(card.x + 16.0 + col as f32 * (tw + gap), card.y + 28.0 + row as f32 * (th + gap), tw, th);
            let id = self.nid();
            self.ui.ids.push(id);
            let name = glass_ui::wallpaper::PICTURES[i].0;
            self.reg(&format!("wallpaper:{name}"), r);
            match &self.wp_thumbs[i] {
                Some(pm) => {
                    let k = tw * c.scale() / pm.width() as f32;
                    c.draw_image_k(r.x, r.y, pm, k, 6.0);
                }
                None => c.fill_rrect(r, 6.0, t.wash(20)),
            }
            let sel = self.settings.wallpaper == 3 && self.settings.wallpaper_pic == i;
            let hov = self.ui.hover(r);
            if sel {
                c.stroke_rrect(r.inset(-1.5), 7.5, 2.5, t.accent);
            } else if hov {
                c.stroke_rrect(r.inset(-1.0), 7.0, 1.5, t.wash(140));
            }
            if self.ui.focus == Some(id) {
                c.stroke_rrect(r.inset(-3.0), 9.0, 2.0, t.text);
            }
            if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                self.settings.wallpaper = 3;
                self.settings.wallpaper_pic = i;
            }
        }
    }

    pub(super) fn page_glass(&mut self, c: &mut Canvas) {
        // live preview first: a lens over bright, detailed content
        self.caption(c, "Preview");
        let card = self.card(c, 130.0);
        let pr = Rect::new(card.x + 14.0, card.y + 14.0, card.w - 28.0, 102.0);
        c.push_clip(pr);
        c.fill_rrect(pr, 12.0, [24, 28, 70, 255]);
        for k in 0..16 {
            let cx = pr.x + 24.0 + k as f32 * ((pr.w - 48.0) / 15.0);
            c.fill_circle(cx, pr.y + 26.0 + (k % 3) as f32 * 24.0, 14.0, ACCENTS[k % 4].1);
            c.line(cx - 14.0, pr.bottom() - 12.0, cx + 14.0, pr.y + 12.0, 3.0, [255, 255, 255, 220]);
        }
        c.pop_clip();
        self.tokens = Tokens::from_settings(&self.settings);
        let tk = self.tokens.clone();
        let lens = Rect::new(pr.x + pr.w * 0.2, pr.y + 12.0, pr.w * 0.6, pr.h - 24.0);
        c.glass(lens, 28.0, &tk);
        let lw = c.text_width("Liquid glass", 16.0, true);
        c.text(lens.x + (lens.w - lw) / 2.0, lens.y + lens.h / 2.0 + 6.0, "Liquid glass", 16.0, true, tk.text);
        self.reg("preview", lens);

        self.caption(c, "Style");
        self.card(c, row_h());
        let cur = PRESETS.iter().position(|(_, v)| preset_matches(&self.settings, v));
        let names: Vec<&str> = PRESETS.iter().map(|(n, _)| *n).collect();
        if let Some(k) = self.row_segmented(c, "Style", cur.map(|k| PRESETS[k].0).unwrap_or("Custom"), &names, cur.unwrap_or(99)) {
            let v = PRESETS[k].1;
            let st = &mut self.settings;
            (st.refraction, st.chromatic, st.blur, st.bezel, st.glass_opacity, st.clarity, st.vibrancy, st.depth, st.specular) = (v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8]);
        }
        self.caption(c, "Material");
        self.card(c, row_h() * 4.0);
        let st = self.settings.clone();
        self.settings.clarity = self.row_slider(c, "Clarity", &format!("{:.0}%", st.clarity * 100.0), st.clarity, 0.0, 1.0);
        self.settings.blur = self.row_slider(c, "Frost", &format!("{:.0} px", st.blur), st.blur, 0.0, 40.0);
        self.settings.vibrancy = self.row_slider(c, "Vibrancy", &format!("{:.0}%", st.vibrancy * 100.0), st.vibrancy, 0.0, 1.0);
        self.settings.glass_opacity = self.row_slider(c, "Tint", &format!("{:.0}%", st.glass_opacity * 100.0), st.glass_opacity, 0.0, 1.0);
        self.caption(c, "Lens");
        self.card(c, row_h() * 6.0);
        self.settings.refraction = self.row_slider(c, "Refraction", &format!("{:.0}%", st.refraction * 100.0), st.refraction, 0.0, 1.0);
        self.settings.chromatic = self.row_slider(c, "Dispersion", &format!("{:.0}%", st.chromatic * 100.0), st.chromatic, 0.0, 1.0);
        self.settings.bezel = self.row_slider(c, "Bezel width", &format!("{:.0} px", st.bezel), st.bezel, 6.0, 36.0);
        self.settings.specular = self.row_slider(c, "Specular highlight", &format!("{:.0}%", st.specular * 100.0), st.specular, 0.0, 1.0);
        self.settings.light_angle = self.row_slider(c, "Light direction", &format!("{:.0}°", st.light_angle), st.light_angle, 0.0, 360.0);
        self.settings.depth = self.row_slider(c, "Depth", &format!("{:.0}%", st.depth * 100.0), st.depth, 0.0, 1.0);
        self.caption(c, "Legibility");
        self.card(c, row_h());
        let v = self.row_toggle(c, "Readable text", "Darkens glass only where the backdrop would hide text", self.settings.legibility);
        self.settings.legibility = v;
    }

    pub(super) fn page_widgets(&mut self, c: &mut Canvas) {
        self.caption(c, "Desktop widgets");
        self.card(c, row_h() * 2.0);
        let v = self.row_toggle(c, "Show widgets", "Clock, calendar and more on the desktop", self.settings.widgets_show);
        self.settings.widgets_show = v;
        if self.row_button(c, "Arrange widgets", "Drag, resize and add on the desktop (Super+W)", "Edit", false) {
            self.toggle_widget_edit();
        }
        self.widget_lettering_ui(c);
        self.caption(c, "Add a widget");
        let kinds = self.widgets.registry.kinds();
        self.card(c, kinds.len() as f32 * row_h());
        for kind in kinds {
            let Some(w) = self.widgets.registry.create(kind) else { continue };
            let have = self.widgets.items.iter().filter(|p| p.kind == kind).count();
            let sub = if have == 0 { w.about().to_string() } else { format!("{} · {have} on the desktop", w.about()) };
            if self.row_button(c, w.title(), &sub, "Add", false) {
                self.add_widget(kind);
            }
        }
    }

    pub(super) fn page_displays(&mut self, c: &mut Canvas) {
        if self.monitors().len() > 1 {
            return self.page_monitors(c);
        }
        let d = self.display.clone();
        let scale = self.scale;
        self.mode_confirm_card(c);
        self.caption(c, "Display");
        self.card(c, (row_h() - 6.0) * 4.0);
        self.row_info(c, "Display", &if d.name.is_empty() { "Built-in output".to_string() } else { d.name.clone() });
        self.row_info(c, "Resolution", &format!("{} × {} pixels", d.width, d.height));
        self.row_info(c, "Refresh rate", &if d.refresh_mhz > 0 { format!("{} Hz", (d.refresh_mhz as f32 / 1000.0).round()) } else { "Not reported".into() });
        let size = match (d.diagonal_inches(), d.dpi(), d.mm) {
            (Some(inch), Some(dpi), Some((w, h))) => format!("{inch:.1}\" ({w} × {h} mm) · {dpi:.0} pixels per inch"),
            _ => "Size not reported by the display".into(),
        };
        self.row_info(c, "Size", &size);
        // resolution and refresh rate (only where the backend can switch modes)
        self.caption(c, "Resolution");
        let modes = d.resolutions();
        if modes.is_empty() {
            self.card(c, row_h());
            self.row_info(c, "Resolution", "Follows the window (cannot be changed here)");
        } else {
            let rates = d.refresh_rates(d.width, d.height);
            self.card(c, row_h() * if rates.len() > 1 { 2.0 } else { 1.0 });
            let cur = modes.iter().position(|m| (m.w, m.h) == (d.width, d.height)).unwrap_or(0);
            let names: Vec<String> = modes.iter().map(|m| format!("{} × {}", m.w, m.h)).collect();
            let window = d.host_scale.is_some();
            if let Some(i) = self.row_dropdown(c, "Screen resolution", if window { "The size of Nacre's window; the monitor's size fills the screen" } else { "How many pixels the display shows" }, names, cur) {
                let m = modes[i];
                if (m.w, m.h) != (d.width, d.height) {
                    let hz = d.refresh_rates(m.w, m.h).into_iter().find(|h| *h as f32 * 1000.0 <= d.refresh_mhz as f32 + 500.0).unwrap_or(m.hz);
                    self.try_mode(&d.name, (m.w, m.h, hz), (d.width, d.height, hz_of(&d)));
                }
            }
            if rates.len() > 1 {
                let names: Vec<String> = rates.iter().map(|h| format!("{h} Hz")).collect();
                let cur = rates.iter().position(|h| (*h as f32 * 1000.0 - d.refresh_mhz as f32).abs() < 1500.0).unwrap_or(0);
                if let Some(k) = self.row_dropdown(c, "Refresh rate", if window { "How often the window is drawn, up to your monitor's rate" } else { "Higher is smoother" }, names, cur) {
                    self.try_mode(&d.name, (d.width, d.height, rates[k]), (d.width, d.height, hz_of(&d)));
                }
            }
        }
        // UI scale
        self.caption(c, "Scale");
        self.card(c, row_h() * 3.0);
        let auto = d.auto_scale();
        let cur = if self.settings.scale_auto { 0 } else { 1 };
        if let Some(k) = self.row_segmented(c, "Scale mode", &format!("Automatic is {:.0}% for this display", auto * 100.0), &["Automatic", "Manual"], cur) {
            self.settings.scale_auto = k == 0;
            if k == 1 {
                self.settings.ui_scale = scale.clamp(0.75, 3.0);
            }
        }
        if self.settings.scale_auto {
            let v = self.settings.scale_adjust;
            self.settings.scale_adjust = self.row_slider(c, "Adjust automatic scale", &format!("{:.0}% of automatic", v * 100.0), v, 0.7, 1.5);
        } else {
            let v = self.settings.ui_scale;
            self.settings.ui_scale = self.row_slider(c, "Scale", &format!("{:.0}%", v * 100.0), v, 0.75, 3.0);
        }
        let (lw, lh) = (self.w as u32, self.h as u32);
        self.row_info(c, "In effect", &format!("{:.0}% · {} × {} layout units", scale * 100.0, lw, lh));
        self.night_rows(c);
        self.vrr_row(c);
    }
    /// After a change of resolution or refresh rate: keep it, or it goes back by itself.
    pub(super) fn mode_confirm_card(&mut self, c: &mut Canvas) {
        let Some(left) = self.mode_confirm.as_ref().map(|m| (m.left_ms / 1000.0).ceil().max(0.0) as u32) else { return };
        self.caption(c, "Keep these display settings?");
        self.card(c, row_h() * 2.0);
        if self.row_button(c, "Keep the new setting", &format!("Going back in {left} seconds"), "Keep", true) {
            self.keep_mode();
        }
        if self.row_button(c, "Go back", "The way it was before", "Revert", false) {
            self.revert_mode();
        }
    }
    pub(super) fn night_rows(&mut self, c: &mut Canvas) {
        self.caption(c, "Night light");
        let on = self.settings.night_light;
        let auto = self.settings.night_auto;
        // in a window there is no screen whose colours we may change
        let note = if self.display.host_scale.is_some() || self.display.modes.is_empty() { Some("Seen in the real Nacre session, not in a window") } else if self.night_taken == Some(false) { Some("This screen does not accept colour changes") } else { None };
        let rows = 1.0 + if on { 2.0 + if auto { 2.0 } else { 0.0 } } else { 0.0 };
        self.card(c, row_h() * rows);
        let v = self.row_toggle(c, "Night light", note.unwrap_or("Warmer colours, easier on the eyes in the evening"), on);
        self.settings.night_light = v;
        if !on {
            return;
        }
        let w = self.settings.night_warmth;
        self.settings.night_warmth = self.row_slider(c, "Warmth", &format!("{:.0}%", w * 100.0), w, 0.05, 1.0);
        let v = self.row_toggle(c, "Only between set hours", "Off keeps it on all day", auto);
        self.settings.night_auto = v;
        if auto {
            let hours: Vec<String> = (0..24).map(|h| if self.settings.clock_24h { format!("{h:02}:00") } else { format!("{} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" }) }).collect();
            if let Some(h) = self.row_dropdown(c, "From", "", hours.clone(), self.settings.night_from as usize) {
                self.settings.night_from = h as u8;
            }
            if let Some(h) = self.row_dropdown(c, "Until", "", hours, self.settings.night_to as usize) {
                self.settings.night_to = h as u8;
            }
        }
    }
    /// Variable refresh rate (the display session turns it on while one app owns a screen that supports it).
    pub(super) fn vrr_row(&mut self, c: &mut Canvas) {
        self.caption(c, "Games");
        self.card(c, row_h());
        let v = self.row_toggle(c, "Adaptive sync", "FreeSync / G-Sync for fullscreen apps, on screens that support it", self.settings.vrr);
        self.settings.vrr = v;
    }

    pub(super) fn page_taskbar(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        // ---- style: a live preview you can flip through, plus the list
        self.taskbar_items_settings(c);
        self.caption(c, "Style");
        let card = self.card(c, 188.0);
        let style = self.settings.bar_style.min(4);
        let pv = Rect::new(card.x + (card.w - 300.0) / 2.0, card.y + 14.0, 300.0, 140.0);
        self.draw_bar_preview(c, pv);
        // flip arrows either side
        for (dir, bx) in [(-1i32, card.x + 16.0), (1, card.right() - 16.0 - 36.0)] {
            let b = Rect::new(bx, pv.y + pv.h / 2.0 - 18.0, 36.0, 36.0);
            let id = self.nid();
            self.ui.ids.push(id);
            self.reg(if dir < 0 { "style previous" } else { "style next" }, b);
            let hov = self.ui.hover(b);
            c.fill_circle(b.x + 18.0, b.y + 18.0, 18.0, t.wash(if hov { 44 } else { 24 }));
            let (px, py) = (b.x + 18.0, b.y + 18.0);
            if dir < 0 {
                c.polyline(&[(px + 3.5, py - 7.0), (px - 3.5, py), (px + 3.5, py + 7.0)], 2.0, t.text);
            } else {
                c.polyline(&[(px - 3.5, py - 7.0), (px + 3.5, py), (px - 3.5, py + 7.0)], 2.0, t.text);
            }
            if self.ui.focus == Some(id) {
                c.stroke_rrect(b.inset(-2.0), 20.0, 2.0, t.text);
            }
            if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                let n = (style as i32 + dir).rem_euclid(5) as u8;
                self.settings.apply_bar_style(n);
            }
        }
        let name = glass_ui::settings::BAR_STYLES[style as usize];
        let nw = c.text_width(name, 15.0, true);
        c.text(card.x + (card.w - nw) / 2.0, card.bottom() - 16.0, name, 15.0, true, t.text);
        self.card(c, row_h());
        if let Some(k) = self.row_segmented(c, "Style", "", &glass_ui::settings::BAR_STYLES, style as usize) {
            self.settings.apply_bar_style(k as u8);
        }
        // ---- the bar
        self.caption(c, "Bar");
        let fit = self.settings.bar_fit;
        let floating = self.settings.bar_floating;
        let rows = 10 + usize::from(!fit) * 2 + usize::from(floating);
        self.card(c, row_h() * rows as f32);
        let pos = self.settings.dock_pos.min(3);
        if let Some(k) = self.row_segmented(c, "Position", ["Bottom", "Left", "Top", "Right"][pos], &["Bottom", "Left", "Top", "Right"], pos) {
            self.settings.dock_pos = k;
        }
        let v = self.settings.dock_icon;
        self.settings.dock_icon = self.row_slider(c, "Icon size", &format!("{v:.0} px"), v, 28.0, 64.0);
        let v = self.row_toggle(c, "Floating", "Float above the edge with a gap, or sit flush against it", self.settings.bar_floating);
        self.settings.bar_floating = v;
        let v = self.row_toggle(c, "Shrink to fit", "Only as long as its icons, like a dock", self.settings.bar_fit);
        self.settings.bar_fit = v;
        if !self.settings.bar_fit {
            let l = self.settings.bar_length;
            self.settings.bar_length = self.row_slider(c, "Length", &format!("{:.0}% of the screen edge", l * 100.0), l, 0.3, 1.0);
            let al = self.settings.bar_align.min(2) as usize;
            if let Some(k) = self.row_segmented(c, "Alignment", ["Start", "Middle", "End"][al], &["Start", "Middle", "End"], al) {
                self.settings.bar_align = k as u8;
            }
        } else {
            // a shrunk bar can still be moved along its edge
        }
        if self.settings.bar_fit {
            // (alignment matters here too, but the row count above only reserves it when not shrunk)
        }
        let g = self.settings.icon_gap;
        self.settings.icon_gap = self.row_slider(c, "Icon spacing", &format!("{g:.0} px"), g, 0.0, 20.0);
        let m = self.settings.bar_magnify;
        self.settings.bar_magnify = self.row_slider(c, "Magnify on hover", &format!("{:.0}%", m * 100.0), m, 0.0, 0.6);
        let v = self.row_toggle(c, "Nacre logo button", "Off shows a grid of dots for the app launcher", self.settings.launcher_logo);
        self.settings.launcher_logo = v;
        let ind = self.settings.bar_indicator.min(2) as usize;
        if let Some(k) = self.row_segmented(c, "Running apps", ["Bar under the icon", "Dot", "No marker"][ind], &["Bar", "Dot", "None"], ind) {
            self.settings.bar_indicator = k as u8;
        }
        if self.settings.bar_floating {
            let br = self.settings.bar_radius;
            self.settings.bar_radius = self.row_slider(c, "Corner radius", &format!("{br:.0} px"), br, 0.0, 32.0);
        }
        let v = self.row_toggle(c, "Center icons", "Place the app icons in the middle of the bar", self.settings.dock_center);
        self.settings.dock_center = v;
        let v = self.row_toggle(c, "Automatically hide", "Slides away until the pointer touches the screen edge", self.settings.dock_autohide);
        self.settings.dock_autohide = v;
        if self.has_panel() {
            self.caption(c, "Top panel");
            self.card(c, row_h());
            let h = self.settings.panel_height;
            self.settings.panel_height = self.row_slider(c, "Panel height", &format!("{h:.0} px"), h, 22.0, 44.0);
        }
        self.caption(c, "Virtual desktops");
        self.card(c, row_h());
        let counts = [1usize, 2, 3, 4, 6, 8];
        let cur = counts.iter().position(|&n| n == self.settings.desktops).unwrap_or(3);
        let names: Vec<String> = counts.iter().map(|n| if *n == 1 { "1 (off)".to_string() } else { n.to_string() }).collect();
        if let Some(k) = self.row_dropdown(c, "Virtual desktops", "Super+Ctrl+Left / Right switches, Super+Tab shows all", names, cur) {
            self.settings.desktops = counts[k];
        }
        self.caption(c, "Pinned apps");
        let pins = self.settings.dock_pins.len();
        self.card(c, row_h() - 6.0);
        self.row_info(c, "Pinned to the taskbar", &format!("{pins} app{} (manage in Software)", if pins == 1 { "" } else { "s" }));
        self.caption(c, "Hot corners");
        self.card(c, row_h() * 4.0);
        for (label, which) in [("Top left", 0usize), ("Top right", 1), ("Bottom left", 2), ("Bottom right", 3)] {
            let cur = [self.settings.corner_tl, self.settings.corner_tr, self.settings.corner_bl, self.settings.corner_br][which].min(3) as usize;
            let sub = ["Nothing", "Shows all windows", "Shows the desktop", "Opens the launcher"][cur];
            if let Some(k) = self.row_segmented(c, label, sub, &["Off", "Overview", "Desktop", "Launcher"], cur) {
                let k = k as u8;
                match which {
                    0 => self.settings.corner_tl = k,
                    1 => self.settings.corner_tr = k,
                    2 => self.settings.corner_bl = k,
                    _ => self.settings.corner_br = k,
                }
            }
        }
    }

    /// A small schematic of the bar the settings describe (position, floating, length, panel), drawn live.
    fn draw_bar_preview(&mut self, c: &mut Canvas, r: Rect) {
        let t = self.tokens.clone();
        let st = self.settings.clone();
        c.vgradient_rrect(r, 12.0, [60, 78, 150, 255], [120, 70, 140, 255]);
        c.push_clip_rounded(r, 12.0);
        // two faint windows
        c.fill_rrect(Rect::new(r.x + r.w * 0.2, r.y + r.h * 0.28, r.w * 0.34, r.h * 0.38), 5.0, [255, 255, 255, 40]);
        c.fill_rrect(Rect::new(r.x + r.w * 0.42, r.y + r.h * 0.4, r.w * 0.36, r.h * 0.34), 5.0, [255, 255, 255, 56]);
        let ph = if matches!(st.bar_style, 2..=4) { (st.panel_height / 30.0 * 11.0).clamp(8.0, 16.0) } else { 0.0 };
        if ph > 0.0 {
            c.fill_rrect(Rect::new(r.x, r.y, r.w, ph), 0.0, [20, 24, 40, 170]);
            let ml = if st.bar_style == 2 { 10.0 } else { 22.0 };
            c.fill_rrect(Rect::new(r.x + 6.0, r.y + ph / 2.0 - 2.0, ml, 4.0), 2.0, [255, 255, 255, 190]);
            c.fill_rrect(Rect::new(r.right() - 34.0, r.y + ph / 2.0 - 2.0, 28.0, 4.0), 2.0, [255, 255, 255, 190]);
            if st.bar_style != 2 {
                c.fill_rrect(Rect::new(r.x + r.w / 2.0 - 12.0, r.y + ph / 2.0 - 2.0, 24.0, 4.0), 2.0, [255, 255, 255, 190]);
            }
        }
        // the bar: same maths as the real one, scaled down
        let k = r.w / 1280.0;
        let thick = ((st.dock_icon + 16.0) * k * 1.6).clamp(9.0, 30.0);
        let m = if st.bar_floating { 6.0 } else { 0.0 };
        let vertical = matches!(st.dock_pos, 1 | 3);
        let (start, avail) = if vertical { (ph + m, r.h - ph - 2.0 * m) } else { (m, r.w - 2.0 * m) };
        let n_icons = 7.0f32;
        let icon = (st.dock_icon * k * 1.6).clamp(5.0, 20.0);
        let fit_len = n_icons * icon + (n_icons - 1.0) * (st.icon_gap * k * 1.6) + 12.0 + if ph > 0.0 { 0.0 } else { 34.0 };
        let len = if st.bar_fit { fit_len.min(avail) } else { avail * st.bar_length };
        let off = match st.bar_align { 0 => 0.0, 2 => avail - len, _ => (avail - len) / 2.0 };
        let a = start + off;
        let br = match st.dock_pos {
            1 => Rect::new(r.x + m, r.y + a, thick, len),
            2 => Rect::new(r.x + a, r.y + ph + m, len, thick),
            3 => Rect::new(r.right() - m - thick, r.y + a, thick, len),
            _ => Rect::new(r.x + a, r.bottom() - m - thick, len, thick),
        };
        let rad = if st.bar_floating { (st.bar_radius * k * 1.6).min(thick / 2.0) } else { 0.0 };
        c.fill_rrect(br, rad, [235, 240, 255, 70]);
        c.stroke_rrect(br.inset(0.5), rad, 1.0, [255, 255, 255, 120]);
        // icons
        let cols = [[255, 130, 110, 255], [255, 200, 90, 255], [110, 200, 140, 255], [100, 170, 255, 255], [170, 130, 255, 255], [255, 130, 190, 255], [150, 210, 230, 255]];
        let span = n_icons * icon + (n_icons - 1.0) * (st.icon_gap * k * 1.6);
        let along = if vertical { br.h } else { br.w };
        let first = if st.dock_center || st.bar_fit { ((along - span) / 2.0).max(5.0) } else { 6.0 };
        for (i, col) in cols.iter().enumerate() {
            let o = first + i as f32 * (icon + st.icon_gap * k * 1.6);
            let ir = if vertical { Rect::new(br.x + (br.w - icon) / 2.0, br.y + o, icon, icon) } else { Rect::new(br.x + o, br.y + (br.h - icon) / 2.0, icon, icon) };
            if if vertical { ir.bottom() > br.bottom() - 3.0 } else { ir.right() > br.right() - 3.0 } {
                break;
            }
            c.fill_rrect(ir, icon * 0.28, *col);
        }
        c.pop_clip();
        c.stroke_rrect(r.inset(0.5), 12.0, 1.0, t.wash(50));
    }

    pub(super) fn page_notifications(&mut self, c: &mut Canvas) {
        self.caption(c, "Pop-ups");
        self.card(c, row_h() * 2.0);
        let v = self.row_toggle(c, "Do not disturb", "Hide pop-up notifications", self.settings.dnd);
        self.settings.dnd = v;
        if self.row_button(c, "Test notification", if self.settings.dnd { "Disabled while Do not disturb is on" } else { "Show a sample pop-up" }, "Send", false) {
            self.notify("Test notification", "Nacre notifications are working.");
        }
    }

    pub(super) fn page_accessibility(&mut self, c: &mut Canvas) {
        self.caption(c, "Display");
        self.card(c, row_h() * 3.0);
        let sc = self.settings.text_scale.min(2);
        if let Some(k) = self.row_segmented(c, "Text size", ["Small", "Normal", "Large"][sc], &["Small", "Normal", "Large"], sc) {
            self.settings.text_scale = k;
        }
        let v = self.row_toggle(c, "High contrast", "Stronger borders and text", self.settings.high_contrast);
        self.settings.high_contrast = v;
        let v = self.row_toggle(c, "Readable text", "Darkens glass only where the backdrop would hide text", self.settings.legibility);
        self.settings.legibility = v;
        self.caption(c, "Motion");
        self.card(c, row_h());
        let v = self.row_toggle(c, "Reduce motion", "Skip animations", self.settings.reduced_motion);
        self.settings.reduced_motion = v;
    }

    pub(super) fn page_software(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        self.card(c, row_h() * 2.0);
        if self.row_button(c, "Get or remove software", "Arch packages, the AUR and Flatpak applications", "Open", false) {
            self.open_software(&[]);
        }
        if self.row_button(c, "Software updates", "What can be updated", "Open", false) {
            self.open_settings_page(super::settings_pages::P_UPDATES);
        }
        let n = self.installed.len();
        self.caption(c, &format!("Installed applications ({n})"));
        if n == 0 {
            self.card(c, row_h());
            self.row_info(c, "Applications", "Available in the Nacre session");
            return;
        }
        self.card(c, n as f32 * row_h());
        let apps: Vec<(String, String, String)> = self.installed.iter().map(|a| (a.id.clone(), a.name.clone(), a.comment.clone())).collect();
        for (id, name, comment) in apps {
            let r = Rect::new(self.sp.x, self.sp.ry, self.sp.w, row_h());
            if !self.visible(r) {
                self.sp.ry += row_h();
                self.sp.first = false;
                continue;
            }
            let pinned = self.settings.dock_pins.contains(&id);
            let mut sub = comment.clone();
            while c.text_width(&sub, 12.0, false) > r.w - 260.0 && sub.pop().is_some() {}
            let row = self.row_begin(c, &name, &sub, row_h());
                        let tb = self.nid();
            let bt = Rect::new(row.right() - 16.0 - 96.0, row.y + (row.h - 30.0) / 2.0, 96.0, 30.0);
            self.reg(&name, bt);
            if self.ui.button(c, &t, tb, bt, if pinned { "Unpin" } else { "Pin to taskbar" }, !pinned) {
                if pinned {
                    self.settings.dock_pins.retain(|p| p != &id);
                } else {
                    self.settings.dock_pins.push(id.clone());
                }
            }
        }
    }
}

// ---------------------------------------------------------------------- Users & Accounts, Login & Security
use crate::desktop::accounts_ui::SecInfo;

impl Desktop {
    fn sec(&mut self) -> SecInfo {
        if self.sec_info.is_none() {
            self.sec_info = Some(crate::desktop::accounts_ui::load());
        }
        self.sec_info.clone().unwrap_or_default()
    }
    /// Run a command in a terminal emulator and keep the window open until Enter, so its output can be read.
    /// Used for everything that needs administrator rights: the password is typed into the terminal, never into Glass.
    pub(super) fn run_in_terminal(&mut self, shell_line: &str) {
        let argv: Vec<String> = vec!["sh".into(), "-c".into(), format!("{shell_line}; echo; printf 'Press Enter to close this window.'; read _")];
        let wrapped = crate::apps::terminal_wrap(&argv, &|p| crate::apps::in_path(p));
        if wrapped == argv {
            self.notify("No terminal found", "Install a terminal emulator (kitty, foot, konsole, ...) or run the command yourself.");
        } else {
            self.events.push(ShellEvent::Launch { argv: wrapped });
        }
    }
    fn role(a: &glass_auth::accounts::Account) -> &'static str {
        if a.admin { "Administrator" } else { "Standard user" }
    }

    pub(super) fn page_accounts(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let info = self.sec();
        self.caption(c, "Your account");
        let Some(me) = info.me.clone() else {
            self.card(c, row_h());
            self.row_info(c, "Account", "The current user could not be found");
            return;
        };
        // header card: avatar, name, role
        let card = self.card(c, 92.0);
        let (ar, ax, ay) = (28.0, card.x + 24.0 + 28.0, card.y + 46.0);
        let avatar = self.avatar_image(info.avatar_path.as_deref());
        match avatar {
            Some(pm) => {
                let k = (2.0 * ar) * c.scale() / pm.width() as f32;
                c.draw_image_k(ax - ar, ay - ar, &pm, k, ar);
            }
            None => {
                c.vgradient_rrect(Rect::new(ax - ar, ay - ar, 2.0 * ar, 2.0 * ar), ar, crate::desktop::lock::hsl(me.hue(), 0.55, 0.62), crate::desktop::lock::hsl(me.hue() + 24.0, 0.6, 0.42));
                let ini = me.initials();
                let w = c.text_width(&ini, 20.0, true);
                c.text(ax - w / 2.0, ay + 7.0, &ini, 20.0, true, [255, 255, 255, 255]);
            }
        }
        c.text(ax + ar + 18.0, ay - 4.0, me.display(), 18.0, true, t.text);
        c.text(ax + ar + 18.0, ay + 18.0, &format!("{} · {}", Self::role(&me), me.name), 13.0, false, t.text_dim);
        self.card(c, row_h() * 5.0 - 30.0);
        self.row_info(c, "User name", &me.name);
        self.row_info(c, "Account type", Self::role(&me));
        self.row_info(c, "Home folder", &me.home.to_string_lossy());
        self.row_info(c, "Login shell", &me.shell);
        self.row_info(c, "Groups", &me.groups.join(", "));
        self.caption(c, "Password and details");
        self.card(c, row_h() * 3.0);
        if self.row_button(c, "Password", "Opens a terminal: you type the new password there", "Change…", false) {
            self.run_in_terminal("passwd");
        }
        if self.row_button(c, "Login shell", "Choose another shell for your terminal and console logins", "Change…", false) {
            self.run_in_terminal("chsh");
        }
        if self.row_button(c, "Full name", "Shown on the lock screen and in the login screen", "Change…", false) {
            self.run_in_terminal("chfn");
        }
        if !info.others.is_empty() {
            self.caption(c, "Other accounts");
            self.card(c, info.others.len() as f32 * (row_h() - 6.0));
            for a in &info.others {
                self.row_info(c, a.display(), Self::role(a));
            }
        }
        self.caption(c, "Add an account");
        self.card(c, row_h());
        if self.row_button(c, "New user", "Needs administrator rights: sudo asks for your password in the terminal", "Add…", false) {
            match &info.useradd {
                Some(p) => self.run_in_terminal(&format!("'{}'", p.to_string_lossy())),
                None => {
                    self.notify("Add an account", "Run:  sudo useradd -m -G wheel -s /bin/bash NAME  then  sudo passwd NAME");
                }
            }
        }
    }

    pub(super) fn page_security(&mut self, c: &mut Canvas) {
        let info = self.sec();
        self.caption(c, "Screen lock");
        self.card(c, row_h() * 3.0 - 6.0);
        if self.row_button(c, "Lock now", "Super+L. Your password unlocks it; nothing else does", "Lock", false) {
            self.lock_now();
        }
        let sub = if self.settings.autolock_min == 0 { "Off".to_string() } else { format!("After {} idle minute{}", self.settings.autolock_min, if self.settings.autolock_min == 1 { "" } else { "s" }) };
        self.row_info(c, "Automatic lock", &sub);
        self.row_info(c, "Password check", &format!("PAM ({})", glass_auth::pam::service()));
        self.caption(c, "Passwords");
        self.card(c, row_h());
        if self.row_button(c, "Passwords and Keys", "What programs saved in the keyring, and a password for it", "Open", false) {
            self.events.push(ShellEvent::Launch { argv: vec!["glass-keyring".into()] });
        }
        self.caption(c, "Signing in");
        self.card(c, row_h() * 5.0 - 24.0);
        self.row_info(c, "Login screen", &if info.login_manager.is_empty() { "None (text console)".to_string() } else { info.login_manager.to_uppercase() });
        self.row_info(c, "Nacre in the login menu", &match &info.glass_entry {
            Some(p) => format!("Yes ({})", p.to_string_lossy()),
            None => "Not registered".into(),
        });
        self.row_info(c, "Automatic login", &info.autologin);
        self.row_info(c, "Nacre login screen", &info.glass_greeter);
        let reg = info.glass_entry.is_none();
        if self.row_button(c, "Add Nacre to the login menu", if reg { "Needs administrator rights: sudo asks in the terminal" } else { "Already there" }, if reg { "Register…" } else { "Registered" }, false) && reg {
            match &info.install_session {
                Some(p) => self.run_in_terminal(&format!("'{}' --system --prefix \"$HOME/.local\"", p.to_string_lossy())),
                None => {
                    self.notify("Add Nacre to the login menu", "Run:  sudo tools/install-session.sh --system --prefix ~/.local  (from the Nacre source folder)");
                }
            }
        }
        self.caption(c, "This account");
        self.card(c, row_h() * 2.0 - 12.0);
        let role = info.me.as_ref().map(Self::role).unwrap_or("Unknown");
        self.row_info(c, "Account type", role);
        self.row_info(c, "Session", &format!("{} on {}", std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "Wayland".into()), if self.external_launch { "Nacre session" } else { "a nested window" }));
    }

    /// The avatar picture, loaded once (None when there is none).
    fn avatar_image(&mut self, path: Option<&std::path::Path>) -> Option<std::sync::Arc<Pixmap>> {
        let p = path?.to_path_buf();
        self.icon_cache.entry(format!("avatar:{}", p.to_string_lossy())).or_insert_with(|| crate::desktop::iconload::load(&p, 128).map(std::sync::Arc::new)).clone()
    }
}

// ---------------------------------------------------------------------- Settings search
/// One searchable setting: the page it lives on, its label and the other words that should find it.
#[derive(Clone, Debug)]
pub struct SearchEntry {
    pub page: usize,
    pub label: String,
    pub keys: String,
}

/// A screen's refresh rate in whole hertz.
pub(super) fn hz_of(d: &glass_ui::display::DisplayInfo) -> u32 {
    (d.refresh_mhz as f32 / 1000.0).round() as u32
}

/// Words people type that are not in the label: (word, the label it should find).
const SYNONYMS: [(&str, &str); 24] = [
    ("dark mode", "Mode"), ("theme", "Mode"), ("night mode", "Mode"), ("wifi", "Wi-Fi"), ("internet", "Wi-Fi"), ("network", "Wi-Fi"),
    ("sound", "Output volume"), ("audio", "Output volume"), ("mute", "Sound on"), ("brightness", "Screen brightness"),
    ("resolution", "Resolution"), ("hidpi", "Scale mode"), ("zoom", "Scale mode"), ("blur", "Frost"), ("transparency", "Tint"),
    ("screen lock", "Lock when idle"), ("autolock", "Lock when idle"), ("sleep", "Lock when idle"), ("password", "Password"),
    ("clock", "24-hour clock"), ("animation", "Reduce motion"), ("font", "Text size"), ("dock", "Position"), ("panel", "Position"),
];

fn matches_query(q: &str, entry: &SearchEntry) -> Option<u32> {
    let hay = format!("{} {} {}", entry.label, page_title(entry.page), entry.keys).to_lowercase();
    let label = entry.label.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() || !words.iter().all(|w| hay.contains(w)) {
        // a synonym can still make it match
        let ql = q.trim().to_lowercase();
        return SYNONYMS.iter().find(|(k, l)| ql.len() >= 3 && k.contains(ql.as_str()) && entry.label == *l).map(|_| 40);
    }
    let first = words[0];
    Some(if label == q.trim() { 0 } else if label.starts_with(first) { 5 } else if label.contains(first) { 10 } else if entry.keys.to_lowercase().contains(first) { 20 } else { 30 })
}

impl Desktop {
    /// Collect every setting's label by drawing each page once, off-screen (so the index can never go stale).
    fn build_search_index(&mut self) -> Vec<SearchEntry> {
        let saved = (std::mem::take(&mut self.srects), std::mem::take(&mut self.sp), self.set_content_h, self.settings.clone(), self.settings_dirty, self.sec_info.clone());
        let (smx, smy, sclk) = (self.ui.mx, self.ui.my, self.ui.clicked);
        let ids = std::mem::take(&mut self.ui.ids);
        self.ui.mx = -1000.0;
        self.ui.my = -1000.0;
        self.ui.clicked = false;
        let mut scratch = Canvas::new(32, 32);
        self.indexing = true;
        // every page can be found by its name and by what it says it holds
        let mut out: Vec<SearchEntry> = PAGES.iter().map(|d| SearchEntry { page: d.id, label: d.title.to_string(), keys: d.about.to_string() }).collect();
        for p in 0..N_PAGES {
            self.srects.clear();
            let view = Rect::new(0.0, 0.0, 640.0, 1.0e6);
            self.sp = Pane { view, x: 0.0, w: 560.0, y: 0.0, ry: 0.0, first: true, next_id: 0 };
            (PAGES[p].draw)(self, &mut scratch, 0);
            for (l, _) in self.srects.clone() {
                if l.starts_with("sidebar:") || l.starts_with("result:") || l.starts_with("nav:") || l == "back" {
                    continue;
                }
                let (label, opt) = match l.split_once(':') {
                    Some((a, b)) => (a.to_string(), b.to_string()),
                    None => (l.clone(), String::new()),
                };
                match out.iter_mut().find(|e| e.page == p && e.label == label) {
                    Some(e) => {
                        if !opt.is_empty() && !e.keys.contains(&opt) {
                            e.keys.push(' ');
                            e.keys.push_str(&opt);
                        }
                    }
                    None => out.push(SearchEntry { page: p, label, keys: opt }),
                }
            }
        }
        self.indexing = false;
        // restore everything the off-screen drawing touched
        self.srects = saved.0;
        self.sp = saved.1;
        self.set_content_h = saved.2;
        self.settings = saved.3;
        self.settings_dirty = saved.4;
        self.sec_info = saved.5;
        self.ui.ids = ids;
        self.ui.mx = smx;
        self.ui.my = smy;
        self.ui.clicked = sclk;
        out
    }

    /// Open Settings at a page, scrolled to a setting, which flashes.
    pub fn open_setting(&mut self, page: usize, label: &str) {
        self.open_settings_page(page);
        self.set_query.clear();
        self.set_search_focus = false;
        self.search_goto = Some((label.to_string(), page, false));
        self.search_flash = (label.to_string(), 0.0);
        self.set_scroll = 0.0;
    }

    /// Ranked results for a query.
    pub fn search_settings(&mut self, q: &str) -> Vec<SearchEntry> {
        if self.search_index.is_none() {
            self.search_index = Some(self.build_search_index());
        }
        let q = q.trim().to_lowercase();
        let mut hits: Vec<(u32, usize, SearchEntry)> = self.search_index.as_ref().unwrap().iter().enumerate().filter_map(|(i, e)| matches_query(&q, e).map(|s| (s, i, e.clone()))).collect();
        // page titles match too ("taskbar" lists the Desktop & Taskbar page itself first)
        hits.sort_by_key(|(s, i, _)| (*s, *i));
        hits.into_iter().map(|(_, _, e)| e).take(14).collect()
    }

    fn draw_search_box(&mut self, c: &mut Canvas, view: Rect, is_top: bool) {
        let t = self.tokens.clone();
        let r = Rect::new(view.right() - 24.0 - 230.0, view.y + 14.0, 230.0, 32.0);
        self.reg("search", r);
        let hov = self.ui.hover(r);
        if self.ui.clicked {
            self.set_search_focus = hov;
        }
        if is_top && self.set_search_focus {
            // Up and Down choose among the results
            if self.ui.nav_down {
                self.search_sel += 1;
            }
            if self.ui.nav_up {
                self.search_sel = self.search_sel.saturating_sub(1);
            }
        }
        let focused = self.set_search_focus;
        c.fill_rrect(r, 16.0, if t.opaque { t.opaque_field } else { t.wash(if focused { 26 } else { 16 }) });
        c.stroke_rrect(r.inset(0.5), 16.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else if t.opaque { t.opaque_edge } else { t.wash(34) });
        // magnifier
        let (mx, my) = (r.x + 17.0, r.y + 15.0);
        c.stroke_rrect(Rect::new(mx - 5.5, my - 5.5, 11.0, 11.0), 5.5, 1.6, t.text_dim);
        c.line(mx + 4.0, my + 4.0, mx + 8.0, my + 8.0, 1.8, t.text_dim);
        let was_empty = self.set_query.is_empty();
        let mut query = std::mem::take(&mut self.set_query);
        let area = Rect::new(r.x + 34.0, r.y, r.w - 64.0, r.h);
        let changed = self.line_box(c, "settings search", r, area, &mut query, is_top && focused, 100, Style::new(&t, 13.5, "Search settings"));
        self.set_query = query;
        if changed {
            if was_empty {
                self.search_index = None; // a fresh search sees the current labels
            }
            self.search_sel = 0;
        }
        if !self.set_query.is_empty() {
            // clear button
            let x = Rect::new(r.right() - 26.0, r.y + 6.0, 20.0, 20.0);
            let xh = x.contains(self.ui.mx, self.ui.my);
            c.fill_circle(x.x + 10.0, x.y + 10.0, 8.0, t.wash(if xh { 60 } else { 34 }));
            c.line(x.x + 6.5, x.y + 6.5, x.x + 13.5, x.y + 13.5, 1.5, t.text);
            c.line(x.x + 13.5, x.y + 6.5, x.x + 6.5, x.y + 13.5, 1.5, t.text);
            if xh && self.ui.clicked {
                self.set_query.clear();
                self.set_search_focus = true;
            }
        }
        if focused {
            self.settings_busy = true; // keep the caret blinking
        }
    }

    pub(super) fn page_search_results(&mut self, c: &mut Canvas, win: usize) {
        let t = self.tokens.clone();
        let q = self.set_query.clone();
        let hits = self.search_settings(&q);
        if hits.is_empty() {
            c.text(self.sp.x + 4.0, self.sp.y + 24.0, &format!("No settings match \"{}\"", q.trim()), 15.0, false, t.text_dim);
            self.sp.y += 60.0;
            return;
        }
        self.search_sel = self.search_sel.min(hits.len() - 1);
        let row_h = 52.0;
        let card = self.card(c, hits.len() as f32 * row_h);
        let mut go: Option<SearchEntry> = None;
        for (k, e) in hits.iter().enumerate() {
            let r = Rect::new(card.x + 6.0, card.y + k as f32 * row_h + 2.0, card.w - 12.0, row_h - 4.0);
            self.reg(&format!("result:{}", e.label), r);
            let hov = self.ui.hover(r);
            if hov || k == self.search_sel {
                c.fill_rrect(r, 10.0, t.wash(if k == self.search_sel { 30 } else { 20 }));
            }
            glyph_page_icon(c, Rect::new(r.x + 10.0, r.y + (r.h - 26.0) / 2.0, 26.0, 26.0), e.page);
            c.text(r.x + 48.0, r.y + 22.0, &e.label, 15.0, true, t.text);
            c.text(r.x + 48.0, r.y + 40.0, page_title(e.page), 12.0, false, t.text_dim);
            if hov && self.ui.clicked {
                go = Some(e.clone());
            }
        }
        if self.ui.activate && self.set_search_focus {
            go = hits.get(self.search_sel).cloned();
        }
        if let Some(e) = go {
            self.windows[win].page = e.page;
            self.set_query.clear();
            self.set_search_focus = false;
            self.search_goto = Some((e.label.clone(), e.page, false));
            self.search_flash = (e.label, 0.0);
            self.set_scroll = 0.0;
            self.ui.clicked = false;
            self.settings_busy = true;
        }
    }

    /// After a jump from the search results: scroll until the setting is on screen, then flash it.
    fn follow_search_jump(&mut self, c: &mut Canvas, view: Rect, page: usize) {
        let t = self.tokens.clone();
        let find = |s: &Desktop, label: &str| s.srects.iter().find(|(l, _)| l == label || l.strip_prefix(label).is_some_and(|r| r.starts_with(':'))).map(|(_, r)| *r);
        // the frame that starts the jump still shows the results list: wait one frame for the real page
        if let Some(g) = self.search_goto.as_mut() {
            if !g.2 {
                g.2 = true;
                self.settings_busy = true;
                return;
            }
        }
        if let Some((label, _, _)) = self.search_goto.clone().filter(|(_, p, _)| *p == page && self.set_query.trim().is_empty()) {
            self.settings_busy = true;
            match find(self, &label) {
                Some(r) => {
                    // centre it a third of the way down
                    self.set_scroll = (self.set_scroll + (r.y - (view.y + view.h / 3.0))).max(0.0);
                    self.search_goto = None;
                    self.search_flash.1 = 1.0;
                }
                None => {
                    let max = (self.set_content_h - view.h).max(0.0);
                    if self.set_scroll >= max {
                        self.search_goto = None; // not on this page after all
                    } else {
                        self.set_scroll = (self.set_scroll + view.h * 0.6).min(max);
                    }
                }
            }
        }
        if self.search_flash.1 > 0.0 && self.search_goto.is_none() {
            let label = self.search_flash.0.clone();
            if let Some(r) = find(self, &label) {
                let a = (self.search_flash.1 * 255.0) as u8;
                c.stroke_rrect(r.inset(-4.0), 12.0, 3.0, [t.accent[0], t.accent[1], t.accent[2], a]);
            }
            self.search_flash.1 = (self.search_flash.1 - 0.012).max(0.0);
            self.settings_busy = true;
        }
    }
}

// ---------------------------------------------------------------------- Lock Screen page
impl Desktop {
    pub(super) fn page_lockscreen(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        self.caption(c, "Preview");
        let card = self.card(c, 196.0);
        let pv = Rect::new(card.x + (card.w - 300.0) / 2.0, card.y + 14.0, 300.0, 168.0);
        self.draw_lock_preview(c, pv);
        let _ = &t;
        self.screen_pictures_ui(c);
        self.caption(c, "Look");
        let st = self.settings.clone();
        self.card(c, row_h() * 9.0);
        let ls = st.lock_style.min(2) as usize;
        if let Some(k) = self.row_segmented(c, "Layout", ["Big clock on top", "All in the middle", "Just the time"][ls], &["macOS", "Centered", "Minimal"], ls) {
            self.settings.lock_style = k as u8;
        }
        self.settings.lock_clock_scale = self.row_slider(c, "Clock size", &format!("{:.0}%", st.lock_clock_scale * 100.0), st.lock_clock_scale, 0.6, 1.5);
        let v = self.row_toggle(c, "Bold clock", "Heavier digits", self.settings.lock_clock_bold);
        self.settings.lock_clock_bold = v;
        let v = self.row_toggle(c, "Show the date", "", self.settings.lock_show_date);
        self.settings.lock_show_date = v;
        self.settings.lock_blur = self.row_slider(c, "Wallpaper blur", &format!("{:.0} px", st.lock_blur), st.lock_blur, 0.0, 40.0);
        self.settings.lock_dim = self.row_slider(c, "Wallpaper dimming", &format!("{:.0}%", st.lock_dim * 100.0), st.lock_dim, 0.0, 0.8);
        let v = self.row_toggle(c, "Show who is signed in", "Your picture and name", self.settings.lock_show_user);
        self.settings.lock_show_user = v;
        let v = self.row_toggle(c, "Sleep, Restart and Shut Down", "Buttons at the bottom of the lock screen", self.settings.lock_show_power);
        self.settings.lock_show_power = v;
        let v = self.row_toggle(c, "Battery and Wi-Fi", "In the top corner", self.settings.lock_show_status);
        self.settings.lock_show_status = v;
        self.caption(c, "Locking");
        self.card(c, row_h() * 5.0);
        let mins = [0u32, 1, 2, 5, 10, 15, 30, 60];
        let names: Vec<String> = mins.iter().map(|&m| match m { 0 => "Never".into(), 1 => "After 1 minute".into(), 60 => "After 1 hour".into(), m => format!("After {m} minutes") }).collect();
        let cur = mins.iter().position(|&m| m == self.settings.autolock_min).unwrap_or(0);
        if let Some(k) = self.row_dropdown(c, "Lock when idle", "Not during video or full-screen games", names, cur) {
            self.settings.autolock_min = mins[k];
        }
        let warns = [0u32, 5, 10, 20, 30];
        let names: Vec<String> = warns.iter().map(|&m| if m == 0 { "Off".into() } else { format!("{m} seconds before") }).collect();
        let wcur = warns.iter().position(|&m| m == self.settings.lock_warn_s).unwrap_or(2);
        if let Some(k) = self.row_dropdown(c, "Warn before locking", "The screen dims first", names, wcur) {
            self.settings.lock_warn_s = warns[k];
        }
        let graces = [0u32, 5, 15, 60, 300];
        let names: Vec<String> = ["Immediately", "After 5 seconds", "After 15 seconds", "After 1 minute", "After 5 minutes"].iter().map(|s| s.to_string()).collect();
        let gcur = graces.iter().position(|&m| m == self.settings.lock_grace_s).unwrap_or(0);
        if let Some(k) = self.row_dropdown(c, "Require the password", "Before that, any key unlocks", names, gcur) {
            self.settings.lock_grace_s = graces[k];
        }
        let v = self.row_toggle(c, "Lock before sleep", "The screen is locked when the computer goes to sleep", self.settings.lock_before_suspend);
        self.settings.lock_before_suspend = v;
        if self.row_button(c, "Try it", "Lock the screen now to see how it looks", "Lock", false) {
            self.lock_now();
        }
    }

    /// A schematic of the lock screen the settings describe.
    fn draw_lock_preview(&mut self, c: &mut Canvas, r: Rect) {
        let st = self.settings.clone();
        c.vgradient_rrect(r, 12.0, [58, 70, 140, 255], [120, 66, 130, 255]);
        c.push_clip_rounded(r, 12.0);
        // the blurred, dimmed wallpaper: stronger blur = softer, dim = darker
        c.fill_rrect(r, 0.0, [0, 0, 0, (st.lock_dim * 255.0) as u8]);
        let cx = r.x + r.w / 2.0;
        let k = st.lock_clock_scale;
        let white = |a: u8| [255, 255, 255, a];
        let (time_y, size) = match st.lock_style {
            0 => (r.y + 62.0 * k.min(1.2), 40.0 * k),
            1 => (r.y + 58.0, 28.0 * k),
            _ => (r.y + r.h * 0.5, 50.0 * k),
        };
        if st.lock_show_date {
            let dy = if st.lock_style == 0 { time_y - size * 0.95 } else { time_y + 12.0 };
            let dw = c.text_width("Wednesday, November 25", 9.0, false);
            c.text(cx - dw / 2.0, dy, "Wednesday, November 25", 9.0, false, white(210));
        }
        let tw = c.text_width("10:21", size, st.lock_clock_bold);
        c.text(cx - tw / 2.0, time_y, "10:21", size, st.lock_clock_bold, white(240));
        if st.lock_style != 2 {
            let (acy, by) = if st.lock_style == 0 { (r.bottom() - 62.0, r.bottom() - 34.0) } else { (r.y + 96.0, r.y + 122.0) };
            if st.lock_show_user {
                c.fill_circle(cx, acy, 11.0, [90, 190, 190, 255]);
            }
            c.fill_rrect(Rect::new(cx - 44.0, by, 88.0, 14.0), 7.0, white(60));
            c.stroke_rrect(Rect::new(cx - 44.0 + 0.5, by + 0.5, 87.0, 13.0), 6.5, 1.0, white(110));
        }
        if st.lock_show_power {
            for kx in -1..=1 {
                c.fill_circle(cx + kx as f32 * 24.0, r.bottom() - 12.0, 5.0, white(70));
            }
        }
        if st.lock_show_status {
            c.fill_rrect(Rect::new(r.right() - 34.0, r.y + 8.0, 22.0, 7.0), 2.0, white(190));
        }
        c.pop_clip();
        c.stroke_rrect(r.inset(0.5), 12.0, 1.0, [255, 255, 255, 60]);
    }
}

// ---------------------------------------------------------------------- Keyboard and Mouse & Touchpad pages
impl Desktop {
    /// Is the Settings window the one with the keyboard?
    fn settings_has_keyboard(&self) -> bool {
        self.top_index().is_some_and(|i| self.windows[i].app == AppKind::Settings)
    }

    /// A one-line text box inside a settings row.
    fn text_box(&mut self, c: &mut Canvas, id: &str, r: Rect, text: &mut String, placeholder: &str, focus: bool) {
        let t = self.tokens.clone();
        c.fill_rrect(r, 10.0, if t.opaque { t.opaque_field } else { t.wash(if focus { 26 } else { 16 }) });
        c.stroke_rrect(r.inset(0.5), 10.0, if focus { 2.0 } else { 1.0 }, if focus { t.accent } else if t.opaque { t.opaque_edge } else { t.wash(34) });
        let area = Rect::new(r.x + 12.0, r.y, r.w - 24.0, r.h);
        self.line_box(c, id, r, area, text, focus, 200, Style::new(&t, 14.0, placeholder));
    }

    pub(super) fn page_keyboard(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let all = glass_ui::input::available_layouts();
        let name_of = |code: &str| all.iter().find(|(k, _)| k == code).map(|(_, n)| n.clone()).unwrap_or_else(|| code.to_string());
        self.caption(c, "Layouts");
        let layouts = self.settings.kb_layouts.clone();
        self.card(c, row_h() * (layouts.len() as f32 + 1.0));
        let mut remove = None;
        let mut make_default = None;
        for (i, code) in layouts.iter().enumerate() {
            let r = self.row_begin(c, &name_of(code), if i == 0 { "Default" } else { "" }, row_h());
            let mut x = r.right() - 16.0;
            if layouts.len() > 1 {
                let b = Rect::new(x - 84.0, r.y + (r.h - 30.0) / 2.0, 84.0, 30.0);
                let id = self.nid();
                self.reg(&format!("layout remove:{code}"), b);
                if self.ui.button(c, &t, id, b, "Remove", false) {
                    remove = Some(i);
                }
                x -= 92.0;
            }
            if i > 0 {
                let b = Rect::new(x - 104.0, r.y + (r.h - 30.0) / 2.0, 104.0, 30.0);
                let id = self.nid();
                self.reg(&format!("layout default:{code}"), b);
                if self.ui.button(c, &t, id, b, "Make default", false) {
                    make_default = Some(i);
                }
            }
        }
        if let Some(i) = remove {
            self.settings.kb_layouts.remove(i);
        }
        if let Some(i) = make_default {
            let l = self.settings.kb_layouts.remove(i);
            self.settings.kb_layouts.insert(0, l);
            self.settings.kb_variant.clear();
        }
        if self.settings.kb_layouts.len() < 4 {
            self.card(c, row_h());
            let have = self.settings.kb_layouts.clone();
            let rest: Vec<(String, String)> = all.iter().filter(|(k, _)| !have.contains(k)).cloned().collect();
            let mut names: Vec<String> = vec!["Add…".into()];
            names.extend(rest.iter().map(|(k, n)| format!("{n} ({k})")));
            if let Some(i) = self.row_dropdown(c, "Add a layout", "Up to four; type to search", names, 0) {
                if i > 0 {
                    self.settings.kb_layouts.push(rest[i - 1].0.clone());
                }
            }
        } else {
            self.card(c, row_h());
            self.row_info(c, "Add a layout", "Four layouts is the most");
        }
        if self.settings.kb_layouts.len() > 1 {
            self.card(c, row_h());
            let sw = self.settings.kb_switch.min(3) as usize;
            if let Some(k) = self.row_dropdown(c, "Switch layouts", "The shortcut that changes layout", ["Alt+Shift", "Ctrl+Shift", "Super+Space", "Caps Lock"].iter().map(|s| s.to_string()).collect(), sw) {
                self.settings.kb_switch = k as u8;
            }
        }
        self.caption(c, "Keys");
        self.card(c, row_h() * 2.0);
        let caps = self.settings.kb_caps.min(3) as usize;
        if let Some(k) = self.row_dropdown(c, "Caps Lock key", "What the key does", ["Caps Lock", "Acts as Escape", "Acts as Ctrl", "Does nothing"].iter().map(|s| s.to_string()).collect(), caps) {
            self.settings.kb_caps = k as u8;
        }
        let cm = self.settings.kb_compose.min(2) as usize;
        if let Some(k) = self.row_dropdown(c, "Compose key", "For typing é, ñ, © and the like", ["Off", "Right Alt", "Menu key"].iter().map(|s| s.to_string()).collect(), cm) {
            self.settings.kb_compose = k as u8;
        }
        self.caption(c, "Key repeat");
        self.card(c, row_h() * 2.0);
        let d = self.settings.kb_repeat_delay as f32;
        self.settings.kb_repeat_delay = self.row_slider(c, "Delay until repeat", &format!("{d:.0} ms"), d, 150.0, 1000.0).round() as u32;
        let rt = self.settings.kb_repeat_rate as f32;
        self.settings.kb_repeat_rate = self.row_slider(c, "Repeat rate", &format!("{rt:.0} per second"), rt, 5.0, 60.0).round() as u32;
        self.caption(c, "Try it");
        let card = self.card(c, 66.0);
        let box_r = Rect::new(card.x + 12.0, card.y + 17.0, card.w - 24.0, 32.0);
        self.reg("layout test", box_r);
        if self.ui.clicked {
            self.kb_test_focus = self.ui.hover(box_r);
        }
        let mut words = std::mem::take(&mut self.kb_test);
        let focus = self.kb_test_focus && self.settings_has_keyboard();
        self.text_box(c, "layout test", box_r, &mut words, "Click here and type to try your layout and keys", focus);
        self.kb_test = words;
    }

    pub(super) fn page_mouse(&mut self, c: &mut Canvas) {
        self.cursor_section(c);
        self.caption(c, "Mouse");
        self.card(c, row_h() * 4.0);
        let v = self.settings.mouse_speed;
        self.settings.mouse_speed = self.row_slider(c, "Pointer speed", &format!("{:+.0}%", v * 100.0), v, -1.0, 1.0);
        let v = self.row_toggle(c, "Flat pointer response", "Moves exactly as far as the mouse does (no acceleration)", self.settings.mouse_flat);
        self.settings.mouse_flat = v;
        let v = self.row_toggle(c, "Natural scrolling", "Content follows your fingers (the wheel scrolls the other way)", self.settings.mouse_natural);
        self.settings.mouse_natural = v;
        let v = self.row_toggle(c, "Left-handed", "Swap the left and right buttons", self.settings.mouse_left);
        self.settings.mouse_left = v;
        self.caption(c, "Touchpad");
        self.card(c, row_h() * 6.0);
        let v = self.row_toggle(c, "Tap to click", "A light tap on the pad is a click", self.settings.tp_tap);
        self.settings.tp_tap = v;
        let v = self.row_toggle(c, "Touchpad natural scrolling", "Content follows your fingers", self.settings.tp_natural);
        self.settings.tp_natural = v;
        let sp = self.settings.tp_speed;
        self.settings.tp_speed = self.row_slider(c, "Touchpad speed", &format!("{:+.0}%", sp * 100.0), sp, -1.0, 1.0);
        let v = self.row_toggle(c, "Ignore the pad while typing", "Stops your palm from moving the pointer", self.settings.tp_dwt);
        self.settings.tp_dwt = v;
        let tf = self.settings.tp_two_finger as usize;
        if let Some(k) = self.row_segmented(c, "Scrolling", ["Along the right edge", "With two fingers"][tf], &["Edge", "Two fingers"], tf) {
            self.settings.tp_two_finger = k == 1;
        }
        let fc = self.settings.tp_finger_click as usize;
        if let Some(k) = self.row_segmented(c, "Clicking", ["Pad corners are buttons", "One, two or three fingers"][fc], &["Corners", "Fingers"], fc) {
            self.settings.tp_finger_click = k == 1;
        }
        self.caption(c, "About");
        self.card(c, row_h() - 6.0);
        self.row_info(c, "Applies to", if self.external_launch { "This session's mice and touchpads" } else { "The Nacre session (a nested window follows the host)" });
    }
}

// ---------------------------------------------------------------------- game controllers (on the Bluetooth page)
impl Desktop {
    pub(super) fn controllers_section(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        if self.clock_ms - self.controllers_at > 2500.0 {
            self.controllers_at = self.clock_ms;
            self.controllers = crate::controllers::list();
        }
        self.caption(c, "Game controllers");
        if self.controllers.is_empty() {
            self.tester = None;
            self.card(c, row_h() - 6.0);
            self.row_info(c, "Controllers", "None connected (plug in or pair one)");
            return;
        }
        let list = self.controllers.clone();
        self.card(c, list.len() as f32 * row_h());
        for ctl in &list {
            let sel = self.tester.as_ref().is_some_and(|tt| ctl.js.as_deref() == Some(tt.path.as_str()));
            let mut sub = ctl.connection.clone();
            if let Some(b) = ctl.battery {
                sub.push_str(&format!(" · battery {b}%"));
            }
            let r = self.row_begin(c, &ctl.name, &sub, row_h());
            let id = self.nid();
            let b = Rect::new(r.right() - 16.0 - 110.0, r.y + 12.0, 110.0, 30.0);
            self.reg(&format!("controller:{}", ctl.name), b);
            if self.ui.button(c, &t, id, b, if sel { "Stop test" } else { "Test" }, sel) {
                self.tester = if sel { None } else { ctl.js.as_deref().and_then(crate::controllers::Tester::open) };
            }
        }
        if let Some(tt) = self.tester.as_mut() {
            tt.poll();
            let pad = tt.pad.clone();
            self.settings_busy = true;
            self.caption(c, "Test");
            let card = self.card(c, 170.0);
            let stick = |c: &mut Canvas, cx: f32, cy: f32, ax: f32, ay: f32| {
                c.fill_circle(cx, cy, 44.0, t.wash(20));
                c.stroke_rrect(Rect::new(cx - 44.0 + 0.5, cy - 44.0 + 0.5, 87.0, 87.0), 43.5, 1.0, t.wash(60));
                c.fill_circle(cx + ax * 30.0, cy + ay * 30.0, 11.0, t.accent);
            };
            let get = |i: usize| pad.axes.get(i).copied().unwrap_or(0.0);
            stick(c, card.x + 80.0, card.y + 85.0, get(0), get(1));
            stick(c, card.right() - 80.0, card.y + 85.0, get(2), get(3));
            // buttons: a row of dots that light up while pressed
            let n = pad.buttons.len().clamp(12, 20);
            for i in 0..n {
                let (col, row) = (i % 8, i / 8);
                let (bx, by) = (card.x + card.w / 2.0 - 4.0 * 24.0 + 12.0 + col as f32 * 24.0, card.y + 62.0 + row as f32 * 26.0);
                let down = pad.buttons.get(i).copied().unwrap_or(false);
                c.fill_circle(bx, by, 9.0, if down { t.accent } else { t.wash(24) });
            }
            let hint = "Move the sticks and press buttons";
            let hw = c.text_width(hint, 12.0, false);
            c.text(card.x + (card.w - hw) / 2.0, card.bottom() - 14.0, hint, 12.0, false, t.text_dim);
        }
    }
}

// ---------------------------------------------------------------------- wallpaper library (Appearance page)
impl Desktop {
    fn wallpaper_library_ui(&mut self, c: &mut Canvas) {
        self.ensure_library();
        if self.library.is_empty() {
            return self.wallpaper_grid(c); // the built-in pictures only
        }
        let t = self.tokens.clone();
        let groups = glass_ui::library::groups(&self.library);
        let all = self.library.clone();
        // ---- group chips (as many rows as they need)
        let mut names: Vec<String> = vec!["All".into()];
        names.extend(groups.iter().cloned());
        if self.wp_group >= names.len() {
            self.wp_group = 0;
        }
        let widths: Vec<f32> = names.iter().map(|n| c.text_width(n, 12.5, true) + 26.0).collect();
        let mut places = vec![];
        let (mut x, mut row) = (12.0, 0);
        for bw in &widths {
            if x + bw > self.sp.w - 12.0 && x > 12.0 {
                (x, row) = (12.0, row + 1);
            }
            places.push((x, row));
            x += bw + 6.0;
        }
        let card = self.card(c, (row + 1) as f32 * 38.0 + 14.0);
        for (i, name) in names.iter().enumerate() {
            let (bw, (x, row)) = (widths[i], places[i]);
            let b = Rect::new(card.x + x, card.y + 10.0 + row as f32 * 38.0, bw, 32.0);
            let id = self.nid();
            self.reg(&format!("wp group:{name}"), b);
            if self.ui.button(c, &t, id, b, name, i == self.wp_group) {
                self.wp_group = i;
            }
        }
        let shown: Vec<&glass_ui::library::Entry> = all.iter().filter(|e| self.wp_group == 0 || e.group == names[self.wp_group]).collect();
        // ---- thumbnails
        let (cols, gap) = (6usize, 8.0f32);
        let tw = ((self.sp.w - 32.0 - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let th = (tw * 9.0 / 16.0).floor();
        let rows = shown.len().div_ceil(cols).max(1);
        let card = self.card(c, rows as f32 * (th + gap) + gap + 6.0);
        let mut budget = 3;
        let mut choose: Option<String> = None;
        for (i, e) in shown.iter().enumerate() {
            let (col, row) = (i % cols, i / cols);
            let r = Rect::new(card.x + 16.0 + col as f32 * (tw + gap), card.y + gap + row as f32 * (th + gap), tw, th);
            if !self.visible(r) {
                continue; // off screen: no thumbnail work
            }
            let id = self.nid();
            self.ui.ids.push(id);
            self.reg(&format!("wp:{}", e.id), r);
            if !self.wp_thumbs2.contains_key(&e.id) && budget > 0 {
                budget -= 1;
                let pm = glass_ui::library::thumbnail(&e.path, (tw * 2.0) as u32, (th * 2.0) as u32).map(std::sync::Arc::new);
                self.wp_thumbs2.insert(e.id.clone(), pm);
            }
            match self.wp_thumbs2.get(&e.id).cloned().flatten() {
                Some(pm) => c.draw_image_k(r.x, r.y, &pm, tw * c.scale() / pm.width() as f32, 6.0),
                None => c.fill_rrect(r, 6.0, t.wash(20)),
            }
            if e.kind == glass_ui::library::Kind::Animated {
                // a small play triangle marks videos and animated pictures
                c.fill_circle(r.x + 12.0, r.y + 12.0, 8.0, [0, 0, 0, 150]);
                c.fill_poly(&[(r.x + 9.5, r.y + 8.0), (r.x + 9.5, r.y + 16.0), (r.x + 16.0, r.y + 12.0)], [255, 255, 255, 240]);
            }
            let sel = self.settings.wallpaper == 3 && self.settings.wallpaper_id == e.id;
            let hov = self.ui.hover(r);
            if sel {
                c.stroke_rrect(r.inset(-1.5), 7.5, 2.5, t.accent);
            } else if hov {
                c.stroke_rrect(r.inset(-1.0), 7.0, 1.5, t.wash(140));
            }
            if self.ui.focus == Some(id) {
                c.stroke_rrect(r.inset(-3.0), 9.0, 2.0, t.text);
            }
            if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                choose = Some(e.id.clone());
            }
        }
        if let Some(id) = choose {
            self.select_wallpaper(&id);
        }
        // ---- what is chosen, and what can be done with it
        let cur = if self.settings.wallpaper == 3 { all.iter().find(|e| e.id == self.settings.wallpaper_id).cloned() } else { None };
        let rows = 2 + usize::from(cur.as_ref().is_some_and(|e| !e.builtin)) + if cur.as_ref().is_some_and(|e| e.kind == glass_ui::library::Kind::Animated) { 2 } else { 0 };
        self.card(c, row_h() * rows as f32 - if cur.is_none() { 0.0 } else { 0.0 });
        let fit = match &cur {
            Some(e) if self.settings.wallpaper_crops.contains_key(&e.id) => "Custom crop".to_string(),
            Some(_) => "Automatic: keeps the most interesting part on any screen shape".to_string(),
            None => "Choose a picture above".to_string(),
        };
        if self.row_button(c, "Crop wallpaper", &fit, "Crop…", false) {
            if let Some(e) = &cur {
                self.open_cropper(&e.id);
            }
        }
        if self.row_button(c, "Add a picture or video", "From your folders, or any path; animated GIFs and videos work too", "Add…", false) {
            self.open_add_picker();
        }
        if let Some(e) = &cur {
            if !e.builtin {
                let armed = self.wp_remove_armed.as_deref() == Some(&e.id);
                if self.row_button(c, "Remove from my wallpapers", "Deletes your copy (the original file is untouched)", if armed { "Sure?" } else { "Remove" }, armed) {
                    if armed {
                        self.wp_remove_armed = None;
                        self.remove_wallpaper(&e.id);
                    } else {
                        self.wp_remove_armed = Some(e.id.clone());
                    }
                }
            }
            if e.kind == glass_ui::library::Kind::Animated {
                let f = self.settings.wallpaper_fps as f32;
                let rates = [10u32, 15, 24, 30, 45, 60];
                let cur = rates.iter().position(|&r| r as f32 >= f).unwrap_or(2);
                if let Some(k) = self.row_dropdown(c, "Animation frame rate", "Lower uses less power", rates.iter().map(|r| format!("{r} frames per second")).collect(), cur) {
                    self.settings.wallpaper_fps = rates[k];
                }
                let v = self.row_toggle(c, "Pause the animation on battery", "It also pauses behind maximized windows, full-screen apps and the lock screen", self.settings.wallpaper_pause_battery);
                self.settings.wallpaper_pause_battery = v;
            }
        }
    }
}

// ---------------------------------------------------------------------- fonts (Appearance page)
impl Desktop {
    fn font_section(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        self.caption(c, "Font");
        let card = self.card(c, 52.0);
        let cur = self.current_font_theme();
        let mut x = card.x + 12.0;
        let mut pick = None;
        for (i, (name, _, _)) in glass_ui::fonts::THEMES.iter().enumerate() {
            let bw = c.text_width(name, 12.5, true) + 26.0;
            let b = Rect::new(x, card.y + 10.0, bw, 32.0);
            let id = self.nid();
            self.reg(&format!("font theme:{name}"), b);
            if self.ui.button(c, &t, id, b, name, cur == Some(i)) {
                pick = Some(i);
            }
            x += bw + 6.0;
        }
        if let Some(i) = pick {
            self.apply_font_theme(i);
        }
        let fam = self.settings.font_family.clone();
        let sub = if let Some(j) = &self.font_job {
            format!("Downloading {}…", j.name)
        } else if let Some(m) = &self.font_msg {
            m.clone()
        } else if fam.is_empty() {
            "Noto Sans (built in); pick a theme, or choose any installed or Google font".to_string()
        } else {
            format!("{fam}; text in other scripts falls back to Noto Sans")
        };
        self.card(c, row_h());
        if self.row_button(c, "Interface font", &sub, "Choose…", false) {
            self.open_font_picker();
        }
    }
}

// ---------------------------------------------------------------------- drop-down lists
/// Pointer and keys taken away from the controls underneath while a list is open.
pub(super) struct HeldInput {
    mx: f32,
    my: f32,
    input: glass_ui::dropdown::Input,
    edits: Vec<glass_ui::ui::TextEdit>,
}

impl Desktop {
    /// A row whose value is chosen from a drop-down list. Returns the new index when one is picked.
    pub(super) fn row_dropdown(&mut self, c: &mut Canvas, label: &str, sub: &str, options: Vec<String>, selected: usize) -> Option<usize> {
        let t = self.tokens.clone();
        let bw = self.control_width(c, sub, 220.0f32.min(self.sp.w * 0.55), 130.0);
        let r = self.row_beside(c, label, sub, row_h(), bw);
        let id = self.nid();
        self.ui.ids.push(id);
        let b = Rect::new(r.right() - 16.0 - bw, r.y + (r.h - 30.0) / 2.0, bw, 30.0);
        self.reg(label, b);
        let hov = self.ui.hover(b);
        let focus = self.ui.focus == Some(id);
        let text = options.get(selected).cloned().unwrap_or_else(|| "Choose…".into());
        glass_ui::dropdown::button(c, &t, b, &text, hov, focus);
        if let Some((key, d)) = self.dropdown.as_mut() {
            if key == label {
                d.anchor = b;
                d.options = options.clone();
                self.dropdown_seen = true;
            }
        } else if (hov && self.ui.clicked) || (focus && self.ui.activate) {
            self.dropdown = Some((label.to_string(), glass_ui::dropdown::Dropdown::new(options, selected, b)));
            self.dropdown_seen = true;
            self.ui.clicked = false;
            self.ui.activate = false;
        }
        if self.dropdown_pick.as_ref().is_some_and(|(k, _)| k == label) {
            return self.dropdown_pick.take().map(|(_, i)| i);
        }
        None
    }
    /// A dialog is in front (cropper, add a picture, fonts, screen share, password prompt): what lies underneath must not
    /// hover or take clicks and keys. Returns what to hand back to the dialog.
    pub(super) fn hold_input_for_dialog(&mut self) -> Option<(f32, f32, bool, bool)> {
        if self.crop_ui.is_none() && self.add_ui.is_none() && self.shortcut_dialog.is_none() && self.font_ui.is_none() && self.share_ask.is_none() && self.polkit_dialog.is_none() && self.bt_ui.prompts.is_empty() && self.drives.prompts.is_empty() {
            return None;
        }
        let u = &mut self.ui;
        let held = (u.mx, u.my, u.clicked, u.activate);
        (u.mx, u.my, u.clicked, u.activate, u.nav_up, u.nav_down, u.tab) = (-1000.0, -1000.0, false, false, false, false, false);
        Some(held)
    }
    pub(super) fn restore_dialog_input(&mut self, held: Option<(f32, f32, bool, bool)>) {
        if let Some((x, y, clicked, activate)) = held {
            (self.ui.mx, self.ui.my, self.ui.clicked, self.ui.activate) = (x, y, clicked, activate);
        }
    }
    pub(super) fn hold_input_for_dropdown(&mut self) -> Option<HeldInput> {
        self.dropdown_seen = false;
        self.dropdown.as_ref()?;
        let u = &mut self.ui;
        let held = HeldInput {
            mx: u.mx,
            my: u.my,
            input: glass_ui::dropdown::Input { mx: u.mx, my: u.my, clicked: u.clicked, wheel: std::mem::take(&mut self.dropdown_wheel), up: u.nav_up, down: u.nav_down, enter: u.activate, escape: false, backspace: u.backspace },
            edits: std::mem::take(&mut u.edits),
        };
        u.typed.clear();
        (u.mx, u.my, u.clicked, u.activate, u.backspace, u.nav_up, u.nav_down, u.tab) = (-1000.0, -1000.0, false, false, false, false, false, false);
        Some(held)
    }
    pub(super) fn finish_dropdown(&mut self, c: &mut Canvas, held: Option<HeldInput>) {
        if let Some(h) = &held {
            self.ui.mx = h.mx;
            self.ui.my = h.my;
        }
        if self.dropdown.is_some() && !self.dropdown_seen {
            self.dropdown = None; // its row is gone (page changed, window closed)
        }
        let Some((key, d)) = self.dropdown.as_mut() else { return };
        let input = match &held {
            Some(h) => {
                let mut input = h.input;
                for e in &h.edits {
                    match e {
                        glass_ui::ui::TextEdit::Type(s) => d.type_text(s),
                        glass_ui::ui::TextEdit::Key(k, m) => d.key(*k, *m),
                    }
                }
                // already applied, in order
                input.backspace = false;
                input
            }
            // opened this frame: the click that opened it is not a click in it
            None => glass_ui::dropdown::Input { mx: self.ui.mx, my: self.ui.my, ..Default::default() },
        };
        let t = self.tokens.clone();
        // its own layer, on top: without one the GPU renderer never shows the list
        c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), 1.0);
        let out = d.draw(c, &t, self.w, self.h, input);
        c.end_layer();
        let key = key.clone();
        for (k, r) in d.rows.clone() {
            let label = format!("option:{}", d.options[k]);
            self.srects.retain(|(l, _)| *l != label);
            self.srects.push((label, r));
        }
        match out {
            glass_ui::dropdown::Outcome::Open => {}
            glass_ui::dropdown::Outcome::Pick(i) => {
                self.dropdown_pick = Some((key, i));
                self.dropdown = None;
                self.settings_busy = true; // one more frame so the row takes the choice
            }
            glass_ui::dropdown::Outcome::Close => self.dropdown = None,
        }
        self.ui.clicked = false;
    }
}
