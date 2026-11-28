//! Tray icons on the taskbar (or top panel), the overflow for the ones that do not fit or are idle, tooltips and the
//! icons' menus. A child module of `desktop`.
use super::*;
use crate::tray::{Click, Entry, Item, Msg, Status};

/// Space one icon takes along the bar.
const CELL: f32 = 26.0;
/// Icons shown on the bar; the rest wait behind the chevron.
const INLINE: usize = 6;
const MENU_W: f32 = 260.0;
const ROW: f32 = 32.0;
const SEP: f32 = 9.0;
const OVER_COLS: usize = 5;
const OVER_CELL: f32 = 42.0;

/// What is on one place of the tray.
#[derive(Clone, Debug, PartialEq)]
pub enum Slot {
    Item(String),
    /// Shows the icons that are not on the bar.
    Chevron,
}

#[derive(Clone, Debug)]
pub struct OpenMenu {
    pub key: String,
    pub serial: u64,
    /// The icon it belongs to (the menu opens beside it).
    pub anchor: Rect,
    /// None while the program has not answered.
    pub entries: Option<Vec<Entry>>,
    /// Submenus that are unfolded.
    pub unfolded: Vec<i32>,
    pub scroll: f32,
}

#[derive(Default)]
pub struct TrayUi {
    pub items: Vec<Item>,
    pub menu: Option<OpenMenu>,
    pub overflow: bool,
    /// (what the pointer rests on, for how long)
    hover: Option<(Slot, f32)>,
    serial: u64,
}

/// A visible row of a menu: the entry and how deep it is nested.
fn rows<'a>(entries: &'a [Entry], unfolded: &[i32], depth: usize, out: &mut Vec<(usize, &'a Entry)>) {
    let mut separator = true; // none at the start
    for e in entries {
        if e.separator && separator {
            continue;
        }
        separator = e.separator;
        out.push((depth, e));
        if e.submenu && unfolded.contains(&e.id) {
            rows(&e.children, unfolded, depth + 1, out);
        }
    }
    if separator && out.last().is_some_and(|(_, e)| e.separator) {
        out.pop();
    }
}

impl Desktop {
    pub fn attach_tray(&mut self, t: crate::tray::Tray) {
        self.tray = Some(t);
    }
    /// News from the tray service. Returns true when something visible changed.
    pub(super) fn poll_tray(&mut self) -> bool {
        let Some(t) = self.tray.as_mut() else { return false };
        if !t.changed() {
            return false;
        }
        self.tray_ui.items = t.items();
        let menu = t.menu();
        let items = &self.tray_ui.items;
        if self.tray_ui.menu.as_ref().is_some_and(|m| !items.iter().any(|i| i.key == m.key)) {
            self.tray_ui.menu = None;
        }
        if let Some(new) = menu {
            match self.tray_ui.menu.as_mut() {
                Some(m) if m.key == new.key && (m.serial == new.serial || new.serial == u64::MAX) => m.entries = Some(new.entries),
                // a click on an icon without an action asks for its menu
                None if new.serial == u64::MAX && !new.entries.is_empty() => {
                    let anchor = self.tray_anchor(&new.key);
                    self.tray_ui.menu = Some(OpenMenu { key: new.key, serial: new.serial, anchor, entries: Some(new.entries), unfolded: vec![], scroll: 0.0 });
                }
                _ => {}
            }
        }
        if self.tray_hidden().is_empty() {
            self.tray_ui.overflow = false;
        }
        true
    }
    pub fn tray_popup_open(&self) -> bool {
        self.tray_ui.menu.is_some() || self.tray_ui.overflow
    }
    /// Close the menu and the overflow. True if something was open.
    pub fn close_tray_popups(&mut self) -> bool {
        let was = self.tray_popup_open();
        if self.tray_ui.menu.take().is_some() {
            if let Some(t) = &self.tray {
                t.send(Msg::CloseMenu);
            }
        }
        self.tray_ui.overflow = false;
        was
    }

    // ------------------------------------------------------------------ geometry
    fn tray_shown(&self) -> Vec<&Item> {
        self.tray_ui.items.iter().filter(|i| i.status != Status::Passive).take(INLINE).collect()
    }
    /// The icons behind the chevron.
    pub fn tray_hidden(&self) -> Vec<Item> {
        let shown: Vec<&str> = self.tray_shown().iter().map(|i| i.key.as_str()).collect();
        self.tray_ui.items.iter().filter(|i| !shown.contains(&i.key.as_str())).cloned().collect()
    }
    pub fn tray_slots(&self) -> Vec<Slot> {
        if self.kiosk || !self.settings.bar_tray {
            return vec![];
        }
        let shown = self.tray_shown();
        let mut v: Vec<Slot> = vec![];
        if shown.len() < self.tray_ui.items.len() {
            v.push(Slot::Chevron);
        }
        v.extend(shown.iter().map(|i| Slot::Item(i.key.clone())));
        v
    }
    /// How much room the icons take along the bar.
    pub(super) fn tray_icons_len(&self) -> f32 {
        match self.tray_slots().len() {
            0 => 0.0,
            n => n as f32 * CELL + 8.0,
        }
    }
    pub fn tray_slot_rect(&self, k: usize) -> Rect {
        let tr = self.tray_rect();
        if !self.has_panel() && self.bar_vertical() {
            Rect::new(tr.x + (tr.w - CELL) / 2.0, tr.y + 6.0 + k as f32 * CELL, CELL, CELL)
        } else {
            Rect::new(tr.x + 6.0 + k as f32 * CELL, tr.y + (tr.h - CELL) / 2.0, CELL, CELL)
        }
    }
    fn tray_slot_at(&self, x: f32, y: f32) -> Option<(Slot, Rect)> {
        self.tray_slots().into_iter().enumerate().map(|(k, s)| (s, self.tray_slot_rect(k))).find(|(_, r)| r.contains(x, y))
    }
    fn tray_anchor(&self, key: &str) -> Rect {
        let slots = self.tray_slots();
        let k = slots.iter().position(|s| *s == Slot::Item(key.into())).or_else(|| slots.iter().position(|s| *s == Slot::Chevron)).unwrap_or(0);
        self.tray_slot_rect(k)
    }
    /// A box of this size beside the anchor, on the side facing into the screen.
    fn tray_popup_rect(&self, anchor: Rect, w: f32, h: f32) -> Rect {
        let s = self.screen_of(anchor);
        let g = 14.0;
        let (mut x, mut y) = if self.has_panel() {
            (anchor.x + anchor.w / 2.0 - w / 2.0, self.panel_rect().bottom() + 8.0)
        } else {
            match self.bar_pos() {
                1 => (anchor.right() + g, anchor.y + anchor.h / 2.0 - h / 2.0),
                3 => (anchor.x - w - g, anchor.y + anchor.h / 2.0 - h / 2.0),
                2 => (anchor.x + anchor.w / 2.0 - w / 2.0, anchor.bottom() + g),
                _ => (anchor.x + anchor.w / 2.0 - w / 2.0, anchor.y - h - g),
            }
        };
        x = x.clamp(s.x + 8.0, (s.right() - w - 8.0).max(s.x + 8.0));
        y = y.clamp(s.y + 8.0, (s.bottom() - h - 8.0).max(s.y + 8.0));
        Rect::new(x, y, w, h)
    }
    pub fn tray_overflow_rect(&self) -> Rect {
        let n = self.tray_hidden().len().max(1);
        let cols = n.min(OVER_COLS);
        let anchor = self.tray_slots().iter().position(|s| *s == Slot::Chevron).map(|k| self.tray_slot_rect(k)).unwrap_or_else(|| self.tray_rect());
        self.tray_popup_rect(anchor, cols as f32 * OVER_CELL + 16.0, n.div_ceil(OVER_COLS) as f32 * OVER_CELL + 16.0)
    }
    pub fn tray_overflow_cell(&self, k: usize) -> Rect {
        let r = self.tray_overflow_rect();
        Rect::new(r.x + 8.0 + (k % OVER_COLS) as f32 * OVER_CELL, r.y + 8.0 + (k / OVER_COLS) as f32 * OVER_CELL, OVER_CELL, OVER_CELL)
    }
    fn menu_content_h(m: &OpenMenu) -> f32 {
        let mut v = vec![];
        rows(m.entries.as_deref().unwrap_or_default(), &m.unfolded, 0, &mut v);
        if v.is_empty() { ROW + 12.0 } else { v.iter().map(|(_, e)| if e.separator { SEP } else { ROW }).sum::<f32>() + 12.0 }
    }
    pub fn tray_menu_rect(&self) -> Option<Rect> {
        let m = self.tray_ui.menu.as_ref()?;
        let max = self.screen_of(m.anchor).h - 90.0;
        Some(self.tray_popup_rect(m.anchor, MENU_W, Self::menu_content_h(m).min(max.max(80.0))))
    }
    /// The menu's rows as drawn: where, how deep, and the entry.
    pub fn tray_menu_rows(&self) -> Vec<(Rect, usize, Entry)> {
        let (Some(m), Some(r)) = (self.tray_ui.menu.as_ref(), self.tray_menu_rect()) else { return vec![] };
        let mut v = vec![];
        rows(m.entries.as_deref().unwrap_or_default(), &m.unfolded, 0, &mut v);
        let mut y = r.y + 6.0 - m.scroll;
        v.into_iter()
            .map(|(depth, e)| {
                let h = if e.separator { SEP } else { ROW };
                let row = Rect::new(r.x + 6.0, y, r.w - 12.0, h);
                y += h;
                (row, depth, Entry { children: vec![], ..e.clone() })
            })
            .collect()
    }

    // ------------------------------------------------------------------ input
    fn open_tray_menu(&mut self, key: &str, anchor: Rect) {
        self.close_tray_popups();
        self.qs_open = false;
        self.calendar_open = false;
        self.power_open = false;
        self.launcher_open = false;
        self.tray_ui.serial += 1;
        let serial = self.tray_ui.serial;
        self.tray_ui.menu = Some(OpenMenu { key: key.into(), serial, anchor, entries: None, unfolded: vec![], scroll: 0.0 });
        if let Some(t) = &self.tray {
            t.send(Msg::OpenMenu { key: key.into(), serial });
        }
    }
    fn tray_activate(&mut self, key: &str, anchor: Rect, click: Click) {
        let Some(item) = self.tray_ui.items.iter().find(|i| i.key == key).cloned() else { return };
        // the usual rules: the left button acts (or opens the menu of a menu-only icon), the right one opens the menu
        let wants_menu = match click {
            Click::Primary => item.item_is_menu && item.has_menu,
            Click::Context => item.has_menu,
            Click::Middle => false,
        };
        if wants_menu {
            return self.open_tray_menu(key, anchor);
        }
        self.close_tray_popups();
        let (x, y) = ((anchor.x + anchor.w / 2.0) as i32, (anchor.y + anchor.h / 2.0) as i32);
        if let Some(t) = &self.tray {
            t.send(Msg::Click { key: key.into(), click, x, y });
        }
    }
    /// The left or right button over the tray, its overflow or a menu. True when it was used.
    pub(super) fn tray_pointer(&mut self, click: Click) -> bool {
        let (mx, my) = (self.ui.mx, self.ui.my);
        if let Some(r) = self.tray_menu_rect() {
            if r.contains(mx, my) {
                let hit = self.tray_menu_rows().into_iter().find(|(row, _, e)| row.contains(mx, my) && !e.separator);
                if let Some((_, _, e)) = hit.filter(|(_, _, e)| e.enabled && click != Click::Middle) {
                    let m = self.tray_ui.menu.as_mut().expect("open");
                    let key = m.key.clone();
                    if e.submenu {
                        match m.unfolded.iter().position(|&i| i == e.id) {
                            Some(k) => {
                                m.unfolded.remove(k);
                            }
                            None => {
                                m.unfolded.push(e.id);
                                if let Some(t) = &self.tray {
                                    t.send(Msg::OpenSubmenu { key, id: e.id });
                                }
                            }
                        }
                    } else {
                        if let Some(t) = &self.tray {
                            t.send(Msg::Choose { key, id: e.id });
                        }
                        self.close_tray_popups();
                    }
                }
                return true;
            }
        }
        if self.tray_ui.overflow && self.tray_overflow_rect().contains(mx, my) {
            let hidden = self.tray_hidden();
            if let Some(k) = (0..hidden.len()).find(|&k| self.tray_overflow_cell(k).contains(mx, my)) {
                let anchor = self.tray_overflow_cell(k);
                self.tray_activate(&hidden[k].key, anchor, click);
            }
            return true;
        }
        if let Some((slot, r)) = self.tray_slot_at(mx, my).filter(|_| self.bar_contains(mx, my)) {
            self.ctx = None;
            match slot {
                Slot::Chevron => {
                    let open = !self.tray_ui.overflow;
                    self.close_tray_popups();
                    self.tray_ui.overflow = open && click != Click::Middle;
                    if open {
                        self.qs_open = false;
                        self.calendar_open = false;
                        self.power_open = false;
                        self.launcher_open = false;
                    }
                }
                Slot::Item(key) => {
                    // pressing the icon whose menu is open closes it
                    if self.tray_ui.menu.as_ref().is_some_and(|m| m.key == key) {
                        self.close_tray_popups();
                    } else {
                        self.tray_activate(&key, r, click);
                    }
                }
            }
            return true;
        }
        // a press anywhere else closes what was open (and does nothing more)
        self.close_tray_popups()
    }
    /// The middle button (tray icons: the program's second action).
    pub fn pointer_button_middle(&mut self, down: bool) {
        if down && !self.input_captured() && !self.kiosk {
            self.tray_pointer(Click::Middle);
        }
    }
    /// Is the pointer over something of the tray's (so the wheel and buttons belong to the shell)?
    pub(super) fn tray_wheel(&mut self, lines: f32) -> bool {
        let (mx, my) = (self.ui.mx, self.ui.my);
        if let Some(r) = self.tray_menu_rect() {
            if r.contains(mx, my) {
                if let Some(m) = self.tray_ui.menu.as_mut() {
                    let max = (Self::menu_content_h(m) - r.h).max(0.0);
                    m.scroll = (m.scroll + lines * ROW).clamp(0.0, max);
                }
                return true;
            }
        }
        if let Some((Slot::Item(key), _)) = self.tray_slot_at(mx, my).filter(|_| self.bar_contains(mx, my)) {
            // one wheel notch is 120, up is positive
            if let Some(t) = &self.tray {
                t.send(Msg::Scroll { key, delta: (-lines * 120.0) as i32, horizontal: false });
            }
            return true;
        }
        false
    }

    // ------------------------------------------------------------------ drawing
    fn draw_tray_icon(&self, c: &mut Canvas, r: Rect, item: &Item) {
        let t = &self.tokens;
        match &item.icon {
            Some(i) => {
                let pm = if i.symbolic { std::sync::Arc::new(glass_ui::icons::colorize(&i.pm, [t.text[0], t.text[1], t.text[2]])) } else { i.pm.clone() };
                let side = r.w.min(r.h);
                let k = side * c.scale() / pm.width().max(pm.height()) as f32;
                let (w, h) = (pm.width() as f32 * k / c.scale(), pm.height() as f32 * k / c.scale());
                c.draw_image_k(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, &pm, k, 0.0);
            }
            None => {
                // no picture: the first letter of its name
                c.fill_rrect(r, 5.0, t.wash(50));
                let letter: String = item.label().chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "•".into());
                let w = c.text_width(&letter, 12.0, true);
                c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &letter, 12.0, true, t.text);
            }
        }
        if item.status == Status::NeedsAttention {
            c.fill_circle(r.right() - 2.0, r.y + 2.0, 4.0, t.danger);
        }
    }
    /// The icons on the bar (inside the bar's layer).
    pub(super) fn draw_tray_icons(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        for (k, slot) in self.tray_slots().into_iter().enumerate() {
            let r = self.tray_slot_rect(k);
            let open = match &slot {
                Slot::Chevron => self.tray_ui.overflow,
                Slot::Item(key) => self.tray_ui.menu.as_ref().is_some_and(|m| &m.key == key),
            };
            if open || r.contains(self.ui.mx, self.ui.my) {
                c.fill_rrect(r, 7.0, t.wash(if open { 52 } else { 30 }));
            }
            match slot {
                Slot::Chevron => {
                    // points where the icons will appear
                    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                    let down = self.has_panel() || self.bar_pos() == 2;
                    let pts = match (down, self.bar_pos()) {
                        (true, _) => [(cx - 4.5, cy - 2.0), (cx, cy + 3.0), (cx + 4.5, cy - 2.0)],
                        (false, 1) => [(cx - 2.0, cy - 4.5), (cx + 3.0, cy), (cx - 2.0, cy + 4.5)],
                        (false, 3) => [(cx + 2.0, cy - 4.5), (cx - 3.0, cy), (cx + 2.0, cy + 4.5)],
                        _ => [(cx - 4.5, cy + 2.0), (cx, cy - 3.0), (cx + 4.5, cy + 2.0)],
                    };
                    c.polyline(&pts, 1.8, t.text);
                }
                Slot::Item(key) => {
                    if let Some(item) = self.tray_ui.items.iter().find(|i| i.key == key) {
                        self.draw_tray_icon(c, r.inset(4.0), item);
                    }
                }
            }
        }
    }
    /// The overflow, the menu and the tooltip. Returns true while the tooltip is still appearing.
    pub(super) fn draw_tray_popups(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let t = self.tokens.clone();
        let (mx, my) = (self.ui.mx, self.ui.my);
        // another panel took over
        if self.tray_popup_open() && (self.qs_open || self.power_open || self.calendar_open || self.launcher_open) {
            self.close_tray_popups();
        }
        if self.tray_ui.overflow {
            let r = self.tray_overflow_rect();
            c.begin_layer(Rect::new(r.x - 20.0, r.y - 20.0, r.w + 40.0, r.h + 40.0), 1.0);
            c.soft_shadow(r, 14.0, 16.0, 0.6);
            c.glass(r, 14.0, &t);
            for (k, item) in self.tray_hidden().iter().enumerate() {
                let cell = self.tray_overflow_cell(k);
                if cell.contains(mx, my) {
                    c.fill_rrect(cell.inset(2.0), 9.0, t.wash(40));
                }
                self.draw_tray_icon(c, cell.inset(10.0), item);
            }
            c.end_layer();
        }
        if let Some(r) = self.tray_menu_rect() {
            let rows = self.tray_menu_rows();
            let m = self.tray_ui.menu.as_ref().expect("open");
            let (waiting, unfolded) = (m.entries.is_none(), m.unfolded.clone());
            c.begin_layer(Rect::new(r.x - 20.0, r.y - 20.0, r.w + 40.0, r.h + 40.0), 1.0);
            c.soft_shadow(r, 14.0, 18.0, 0.7);
            c.glass(r, 14.0, &t);
            c.fill_rrect(r, 14.0, if t.dark { [t.opaque_card[0], t.opaque_card[1], t.opaque_card[2], 150] } else { [250, 250, 253, 170] });
            c.push_clip(r.inset(1.0));
            if rows.is_empty() {
                c.text(r.x + 18.0, r.y + 27.0, if waiting { "…" } else { "Nothing to show" }, 13.0, false, t.text_dim);
            }
            for (row, depth, e) in rows {
                if e.separator {
                    c.fill_rrect(Rect::new(row.x + 8.0, row.y + SEP / 2.0, row.w - 16.0, 1.0), 0.0, t.wash(40));
                    continue;
                }
                let hot = e.enabled && row.contains(mx, my) && r.contains(mx, my);
                if hot {
                    c.fill_rrect(row, 8.0, [t.accent[0], t.accent[1], t.accent[2], 225]);
                }
                let col = if hot { [255, 255, 255, 255] } else if e.enabled { t.text } else { t.wash(100) };
                let x = row.x + 10.0 + depth as f32 * 14.0;
                let mid = row.y + row.h / 2.0;
                if let Some(on) = e.checked {
                    if e.radio {
                        c.stroke_rrect(Rect::new(x, mid - 6.0, 12.0, 12.0), 6.0, 1.3, col);
                        if on {
                            c.fill_circle(x + 6.0, mid, 3.2, col);
                        }
                    } else if on {
                        c.polyline(&[(x + 1.0, mid), (x + 5.0, mid + 4.0), (x + 12.0, mid - 5.0)], 1.8, col);
                    }
                }
                let label = c.ellipsize(&e.label, 13.5, false, row.right() - x - 40.0);
                c.text(x + 20.0, mid + 4.8, &label, 13.5, false, col);
                if e.submenu {
                    let cx = row.right() - 14.0;
                    let pts = if unfolded.contains(&e.id) { [(cx - 4.0, mid - 2.0), (cx, mid + 2.5), (cx + 4.0, mid - 2.0)] } else { [(cx - 2.0, mid - 4.0), (cx + 2.5, mid), (cx - 2.0, mid + 4.0)] };
                    c.polyline(&pts, 1.6, col);
                }
            }
            c.pop_clip();
            c.end_layer();
        }
        // tooltip
        let hovered = if self.tray_ui.menu.is_some() || self.input_captured() {
            None
        } else if self.tray_ui.overflow {
            let hidden = self.tray_hidden();
            (0..hidden.len()).find(|&k| self.tray_overflow_cell(k).contains(mx, my)).map(|k| (Slot::Item(hidden[k].key.clone()), self.tray_overflow_cell(k)))
        } else {
            self.tray_slot_at(mx, my).filter(|_| self.bar_contains(mx, my) && !self.qs_open && !self.power_open && !self.calendar_open && !self.launcher_open)
        };
        let Some((slot, r)) = hovered else {
            self.tray_ui.hover = None;
            return false;
        };
        let ms = match &self.tray_ui.hover {
            Some((s, ms)) if *s == slot => ms + dt,
            _ => dt,
        };
        self.tray_ui.hover = Some((slot.clone(), ms));
        if ms >= 450.0 {
            let text = match &slot {
                Slot::Chevron => "More icons".to_string(),
                Slot::Item(key) => self.tray_ui.items.iter().find(|i| &i.key == key).map(|i| i.label().to_string()).unwrap_or_default(),
            };
            let text = c.ellipsize(&text, 13.0, true, 280.0);
            let w = c.text_width(&text, 13.0, true) + 28.0;
            let b = self.tray_popup_rect(r, w, 30.0);
            c.begin_layer(Rect::new(b.x - 20.0, b.y - 20.0, b.w + 40.0, b.h + 40.0), ((ms - 450.0) / 120.0).min(1.0));
            c.soft_shadow(b, 10.0, 10.0, 0.5);
            c.glass(b, 10.0, &t);
            c.text(b.x + 14.0, b.y + 20.0, &text, 13.0, true, t.text);
            c.end_layer();
        }
        ms < 700.0
    }
}
