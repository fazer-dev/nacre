//! The taskbar: one floating glass bar (replaces the old top bar + dock) on any screen edge.
//! Left/top: launcher, pinned and built-in apps, running windows. Right/bottom end: tray (Wi-Fi, sound, battery),
//! clock + date, show-desktop. A child module of `desktop` so it can use the desktop's private state.
use super::*;

pub fn bar_margin() -> f32 {
    7.0 * glass_ui::tokens::density()
}
fn pad() -> f32 {
    8.0 * glass_ui::tokens::density()
}

pub(super) fn signal_bars(c: &mut Canvas, x: f32, y: f32, signal: u8, col: [u8; 4], dim: [u8; 4]) {
    let lit = match signal {
        0..=20 => 1,
        21..=45 => 2,
        46..=70 => 3,
        _ => 4,
    };
    for k in 0..4 {
        let h = 4.0 + k as f32 * 3.0;
        c.fill_rrect(Rect::new(x + k as f32 * 5.0, y + 13.0 - h, 3.5, h), 1.0, if k < lit { col } else { dim });
    }
}
pub(super) fn speaker(c: &mut Canvas, x: f32, y: f32, muted: bool, level: u8, col: [u8; 4]) {
    c.fill_rrect(Rect::new(x, y + 4.0, 4.0, 6.0), 1.0, col);
    c.line(x + 4.0, y + 4.0, x + 9.0, y, 2.2, col);
    c.line(x + 4.0, y + 10.0, x + 9.0, y + 14.0, 2.2, col);
    c.line(x + 9.0, y, x + 9.0, y + 14.0, 2.2, col);
    if muted {
        c.line(x + 12.0, y + 3.0, x + 19.0, y + 11.0, 1.8, col);
        c.line(x + 19.0, y + 3.0, x + 12.0, y + 11.0, 1.8, col);
    } else {
        c.line(x + 13.0, y + 4.0, x + 13.0, y + 10.0, 1.8, col);
        if level > 40 {
            c.line(x + 17.0, y + 2.0, x + 17.0, y + 12.0, 1.8, col);
        }
    }
}
pub(super) fn battery_icon(c: &mut Canvas, x: f32, y: f32, pct: u8, charging: bool, col: [u8; 4]) {
    c.stroke_rrect(Rect::new(x + 0.5, y + 0.5, 20.0, 11.0), 3.0, 1.4, col);
    c.fill_rrect(Rect::new(x + 21.5, y + 3.5, 2.0, 5.0), 1.0, col);
    let w = 16.0 * pct as f32 / 100.0;
    let fill = if charging { [90, 220, 140, 255] } else if pct <= 15 { [255, 95, 96, 255] } else { col };
    c.fill_rrect(Rect::new(x + 2.5, y + 2.5, w.max(1.5), 7.0), 1.5, fill);
}

/// Time and date strings for the tray, honouring the 12/24-hour setting.
pub fn clock_strings(h24: bool, show_date: bool) -> (String, String) {
    let now = chrono::Local::now();
    let time = if h24 { now.format("%H:%M").to_string() } else { now.format("%-I:%M %p").to_string() };
    (time, if show_date { now.format("%a, %b %-d").to_string() } else { String::new() })
}
/// Clock text used to detect "something changed" (redraw once a minute).
pub fn clock_text() -> String {
    let (t, d) = clock_strings(false, true);
    format!("{t} {d}")
}

impl Desktop {
    // ------------------------------------------------------------------ geometry
    /// 0 bottom, 1 left, 2 top, 3 right.
    pub fn bar_pos(&self) -> usize {
        self.settings.dock_pos.min(3)
    }
    pub fn bar_vertical(&self) -> bool {
        matches!(self.bar_pos(), 1 | 3)
    }
    /// Kept for older call sites: the bar is on the left edge.
    pub fn dock_left(&self) -> bool {
        self.bar_pos() == 1
    }
    pub fn icon_size(&self) -> f32 {
        self.settings.dock_icon.clamp(28.0, 64.0)
    }
    fn bar_thickness(&self) -> f32 {
        self.icon_size() + 2.0 * pad()
    }
    fn gap_icons(&self) -> f32 {
        self.settings.icon_gap.clamp(0.0, 20.0) * glass_ui::tokens::density()
    }
    /// Does this style have a thin panel along the top edge (menu bar / top bar) that carries the clock and status?
    pub fn has_panel(&self) -> bool {
        matches!(self.settings.bar_style, 2..=4)
    }
    pub fn panel_h(&self) -> f32 {
        if self.has_panel() { self.settings.panel_height.clamp(22.0, 44.0) * glass_ui::tokens::density() } else { 0.0 }
    }
    /// The top panel (zero-height rect when the style has none; slid away over a fullscreen window).
    pub fn panel_rect(&self) -> Rect {
        let h = self.panel_h();
        let p = self.primary();
        let mut r = Rect::new(p.x, p.y, p.w, h);
        if self.fullscreen_on(p).is_some() {
            r.y = p.y - h - 40.0;
        }
        r
    }
    /// Is the point on the bar or the panel (they take the pointer; windows and apps underneath do not)?
    pub fn bar_contains(&self, x: f32, y: f32) -> bool {
        self.dock_rect().contains(x, y) || (self.has_panel() && self.panel_rect().contains(x, y))
    }
    fn floating(&self) -> bool {
        self.settings.bar_floating
    }
    /// Gap between a floating bar and the screen edge (none when it is attached).
    fn edge_gap(&self) -> f32 {
        if self.floating() { bar_margin() } else { 0.0 }
    }
    /// Corner radius the bar is drawn with (attached bars are square).
    pub fn bar_radius_eff(&self) -> f32 {
        if self.floating() { self.tokens.radius_bar } else { 0.0 }
    }
    /// Space the bar (and the top panel) reserve on each screen edge: (left, top, right, bottom).
    pub fn insets(&self) -> (f32, f32, f32, f32) {
        let mut v = (0.0, self.panel_h(), 0.0, 0.0);
        if self.settings.dock_autohide {
            return v;
        }
        let t = self.bar_thickness() + if self.floating() { 2.0 * bar_margin() } else { 0.0 };
        match self.bar_pos() {
            1 => v.0 = t,
            2 => v.1 += t,
            3 => v.2 = t,
            _ => v.3 = t,
        }
        v
    }
    pub fn top_inset(&self) -> f32 {
        self.insets().1
    }
    /// A window's rectangle moved (and if need be shrunk) so that no part of it lies under the taskbar or panel of
    /// `screen`. A bar that hides takes no room.
    pub fn clear_of_bar(&self, mut r: Rect, screen: Rect) -> Rect {
        let b = self.work_bounds_in(screen);
        if b.x > screen.x + 0.5 {
            r.x = r.x.max(b.x);
        }
        if b.right() < screen.right() - 0.5 {
            r.w = r.w.min(b.w);
            r.x = r.x.min(b.right() - r.w);
        }
        if b.bottom() < screen.bottom() - 0.5 {
            r.h = r.h.min(b.h);
            r.y = r.y.min(b.bottom() - r.h);
        }
        r.y = r.y.max(b.y);
        r
    }
    /// The largest a window with its top left corner where `r` has it may become without reaching under the bar.
    pub(super) fn room_for(&self, r: Rect, screen: Rect) -> (f32, f32) {
        let b = self.work_bounds_in(screen);
        let w = if b.right() < screen.right() - 0.5 { b.right() - r.x } else { f32::MAX };
        let h = if b.bottom() < screen.bottom() - 0.5 { b.bottom() - r.y } else { f32::MAX };
        (w, h)
    }
    /// [`Desktop::clear_of_bar`] applied to window `i`.
    pub(super) fn keep_window_clear(&mut self, i: usize, screen: Rect) {
        if self.windows[i].fs_restore.is_some() {
            return;
        }
        let r = self.windows[i].rect;
        let clear = self.clear_of_bar(r, screen);
        if clear != r {
            self.windows[i].rect = clear;
            if (clear.w, clear.h) != (r.w, r.h) {
                self.notify_resized(i);
            }
        }
    }
    /// Screen area not covered by the bar.
    pub fn work_bounds(&self) -> Rect {
        self.work_bounds_in(self.primary())
    }
    /// Length of everything inside the bar along its edge, when it is shrunk to fit.
    fn fit_len(&self) -> f32 {
        let n = self.dock_slots().len().max(1) as f32;
        let icons = n * self.icon_size() + (n - 1.0) * self.gap_icons() + 2.0 * pad();
        if self.has_panel() { icons } else { icons + self.gap_icons() + self.tray_len() + 16.0 }
    }
    /// The bar itself.
    pub fn dock_rect(&self) -> Rect {
        let t = self.bar_thickness();
        let m = self.edge_gap();
        let ph = self.panel_h();
        let vertical = self.bar_vertical();
        // along the edge: the span available, then the bar's share of it
        let p = self.primary();
        let (start, avail) = if vertical { (p.y + ph + m, (p.h - ph - 2.0 * m).max(1.0)) } else { (p.x + m, (p.w - 2.0 * m).max(1.0)) };
        let len = if self.settings.bar_fit { self.fit_len().min(avail) } else { (avail * self.settings.bar_length.clamp(0.3, 1.0)).min(avail) };
        let off = match self.settings.bar_align {
            0 => 0.0,
            2 => avail - len,
            _ => (avail - len) / 2.0,
        };
        let a = start + off;
        let mut r = match self.bar_pos() {
            1 => Rect::new(p.x + m, a, t, len),
            2 => Rect::new(a, p.y + ph + m, len, t),
            3 => Rect::new(p.right() - m - t, a, t, len),
            _ => Rect::new(a, p.bottom() - m - t, len, t),
        };
        if self.fullscreen_on(p).is_some() {
            // a fullscreen window owns the whole screen: the bar is out of reach (off every screen)
            r.y = self.h + 40.0 + r.h;
            return r;
        }
        if self.settings.dock_autohide {
            // slide off the screen edge as the reveal spring goes 1 -> 0
            let hide = (1.0 - self.dock_reveal.x.clamp(0.0, 1.0)) * (t + m + 6.0 + ph);
            match self.bar_pos() {
                1 => r.x -= hide,
                2 => r.y -= hide,
                3 => r.x += hide,
                _ => r.y += hide,
            }
        }
        r
    }
    /// True when the taskbar is fully tucked away (auto-hide).
    pub fn dock_hidden(&self) -> bool {
        self.settings.dock_autohide && self.dock_reveal.x < 0.02 && self.dock_reveal.target < 0.5
    }
    /// Auto-hide: reveal when the pointer touches the bar's screen edge or is over the bar; hide shortly after it leaves.
    pub(super) fn update_autohide(&mut self, dt: f32, instant: bool) -> bool {
        if !self.settings.dock_autohide {
            self.dock_reveal = Spring::new(1.0, SPRING_SMOOTH);
            return false;
        }
        let (mx, my) = (self.ui.mx, self.ui.my);
        let edge = 3.0;
        let p = self.primary();
        let at_edge = p.contains(mx, my) && match self.bar_pos() {
            1 => mx <= p.x + edge,
            2 => my <= p.y + edge + self.panel_h(),
            3 => mx >= p.right() - edge - 1.0,
            _ => my >= p.bottom() - edge - 1.0,
        };
        let busy = self.qs_open || self.power_open || self.launcher_open || self.ctx.is_some() || self.calendar_open || self.tray_popup_open() || self.bt_ui.popup;
        let over = self.dock_reveal.x > 0.05 && self.dock_rect().inset(-8.0).contains(mx, my);
        if at_edge || over || busy {
            self.dock_hide_ms = 0.0;
            self.dock_reveal.target = 1.0;
        } else {
            self.dock_hide_ms += dt;
            if self.dock_hide_ms > 450.0 {
                self.dock_reveal.target = 0.0;
            }
        }
        self.dock_reveal.step(dt, instant);
        self.dock_reveal.animating()
    }
    pub fn dock_slots(&self) -> Vec<DockSlot> {
        let mut v = vec![];
        if self.settings.bar_launcher {
            v.push(DockSlot::Launcher);
        }
        // the user's pins in their order: built-in and installed applications alike
        for key in &self.settings.dock_pins {
            if let Some(a) = bar_items::builtin_of(key) {
                v.push(DockSlot::App(a));
            } else if let Some(i) = self.installed.iter().position(|a| &a.id == key) {
                v.push(DockSlot::Pinned(i));
            }
        }
        let pinned = self.pinned_indices();
        // every other external window gets its own slot (minimized ones included)
        v.extend(
            self.windows
                .iter()
                .filter(|w| !w.closing)
                .filter(|w| match w.app {
                    AppKind::External(id) => !pinned.iter().any(|&i| self.app_matches(i, id)),
                    kind => !self.is_pinned(bar_items::builtin_key(kind)),
                })
                .map(|w| DockSlot::Window(w.id)),
        );
        v
    }
    /// Distance from the bar's start to the first icon: `pad()`, or centred along the bar when that option is on
    /// (never past the status area, never before `pad()`).
    fn first_origin(&self) -> f32 {
        if !self.settings.dock_center {
            return pad();
        }
        let n = self.dock_slots().len().max(1) as f32;
        let content = n * self.icon_size() + (n - 1.0) * self.gap_icons();
        let d = self.dock_rect();
        let len = if self.bar_vertical() { d.h } else { d.w };
        let tray_start = if self.has_panel() {
            len
        } else {
            let tr = self.tray_rect();
            if self.bar_vertical() { tr.y - d.y } else { tr.x - d.x }
        };
        let centred = (len - content) / 2.0;
        centred.min(tray_start - self.gap_icons() - content).max(pad())
    }
    fn slot_origin(&self, i: usize) -> f32 {
        self.first_origin() + i as f32 * (self.icon_size() + self.gap_icons())
    }
    pub fn dock_item(&self, i: usize) -> Rect {
        let (d, s) = (self.dock_rect(), self.icon_size());
        let o = self.slot_origin(i);
        if self.bar_vertical() {
            Rect::new(d.x + pad(), d.y + o, s, s)
        } else {
            Rect::new(d.x + o, d.y + pad(), s, s)
        }
    }
    /// Is the status area laid out top to bottom? Only on a side bar without a top panel.
    fn tray_vertical(&self) -> bool {
        !self.has_panel() && self.bar_vertical()
    }
    /// Length of the Wi-Fi / sound / battery cluster.
    fn status_len(&self) -> f32 {
        if !self.settings.bar_status {
            return 0.0;
        }
        let mut n = 12.0;
        for (on, w) in [(self.sys.wifi_present, 30.0), (self.sys.volume.is_some(), 30.0), (self.sys.battery.is_some(), 54.0)] {
            if on {
                n += w;
            }
        }
        n
    }
    /// Width of the clock in the top panel (one line: date and time).
    fn panel_clock_len(&self) -> f32 {
        if !self.settings.bar_clock {
            return 0.0;
        }
        if self.settings.clock_show_date { 176.0 } else { 90.0 }
    }
    /// Room the power button takes along the bar (none when it is switched off).
    fn power_len(&self) -> f32 {
        match (self.settings.bar_power, self.has_panel(), self.tray_vertical()) {
            (false, ..) => 0.0,
            (true, true, _) => 34.0,
            (true, false, true) => 32.0,
            (true, false, false) => 36.0,
        }
    }
    /// The power button: at the end of the status area, after the clock.
    pub fn power_rect(&self) -> Rect {
        let n = self.power_len();
        if n == 0.0 {
            return Rect::new(-100.0, -100.0, 0.0, 0.0);
        }
        let tr = self.tray_rect();
        if self.tray_vertical() { Rect::new(tr.x, tr.bottom() - n, tr.w, n) } else { Rect::new(tr.right() - n, tr.y, n, tr.h) }
    }
    /// Length of the tray along the bar.
    fn tray_len(&self) -> f32 {
        let icons = self.tray_icons_len() + self.bt_len();
        if self.tray_vertical() {
            let mut n = if self.settings.bar_clock { 70.0 + 8.0 } else { 8.0 }; // clock
            for on in [self.sys.wifi_present, self.sys.volume.is_some(), self.sys.battery.is_some()] {
                if on && self.settings.bar_status {
                    n += 26.0;
                }
            }
            icons + n + 16.0 + self.power_len()
        } else {
            let clock = match (self.settings.bar_clock, self.settings.clock_show_date) {
                (false, _) => 0.0,
                (true, true) => 96.0,
                (true, false) => 70.0,
            };
            icons + self.status_len() + 6.0 + clock + 14.0 + self.power_len()
        }
    }
    /// The status area (Wi-Fi, sound, battery, clock). Clicking it opens Quick Settings.
    pub fn tray_rect(&self) -> Rect {
        if self.has_panel() {
            let p = self.panel_rect();
            // macOS keeps the clock beside the status icons on the right; GNOME / Ubuntu put it in the middle
            let w = self.tray_icons_len() + self.bt_len() + self.power_len() + if self.settings.bar_style == 2 { self.status_len() + self.panel_clock_len() } else { self.status_len() };
            return Rect::new(p.right() - 8.0 - w, p.y, w, p.h);
        }
        let d = self.dock_rect();
        let n = self.tray_len();
        let sd = if self.settings.bar_show_desktop { 16.0 } else { 0.0 }; // show-desktop sliver
        if self.tray_vertical() {
            Rect::new(d.x + 4.0, d.bottom() - sd - n - 4.0, d.w - 8.0, n)
        } else {
            Rect::new(d.right() - sd - n - 4.0, d.y + 4.0, n, d.h - 8.0)
        }
    }
    /// The clock: opens the calendar.
    pub fn clock_rect(&self) -> Rect {
        let mut tr = self.tray_rect();
        // the power button comes after it
        if self.tray_vertical() {
            tr.h -= self.power_len();
        } else {
            tr.w -= self.power_len();
        }
        if !self.settings.bar_clock {
            // nowhere, but still marking where the status area ends
            return if self.tray_vertical() { Rect::new(tr.x, tr.bottom(), 0.0, 0.0) } else { Rect::new(tr.right(), tr.y, 0.0, 0.0) };
        }
        if self.has_panel() {
            let p = self.panel_rect();
            let w = self.panel_clock_len();
            return if self.settings.bar_style == 2 { Rect::new(tr.right() - w, tr.y, w, tr.h) } else { Rect::new(p.x + (p.w - w) / 2.0, p.y, w, p.h) };
        }
        if self.tray_vertical() {
            let h = 62.0;
            Rect::new(tr.x, tr.bottom() - h, tr.w, h)
        } else {
            let w = (if self.settings.clock_show_date { 96.0 } else { 70.0 }) + 20.0;
            Rect::new(tr.right() - w, tr.y, w, tr.h)
        }
    }
    /// The thin "show desktop" button at the far end of the bar (the panel styles have none).
    pub fn show_desktop_rect(&self) -> Rect {
        if self.has_panel() || !self.settings.bar_show_desktop {
            return Rect::new(-100.0, -100.0, 0.0, 0.0);
        }
        let d = self.dock_rect();
        if self.tray_vertical() {
            Rect::new(d.x + 10.0, d.bottom() - 20.0, d.w - 20.0, 14.0)
        } else {
            Rect::new(d.right() - 20.0, d.y + 10.0, 14.0, d.h - 20.0)
        }
    }
    /// The Wi-Fi / sound / battery cluster: clicking it opens Quick Settings (the clock beside it opens the calendar).
    pub fn qs_button_rect(&self) -> Rect {
        if !self.settings.bar_status {
            return Rect::new(-100.0, -100.0, 0.0, 0.0);
        }
        // other programs' icons come first in the status area
        let (tr, ck, icons) = (self.tray_rect(), self.clock_rect(), self.tray_icons_len() + self.bt_len());
        if self.has_panel() {
            let end = if self.settings.bar_style == 2 { ck.x } else { tr.right() - self.power_len() };
            return Rect::new(tr.x + icons, tr.y, (end - tr.x - icons).max(0.0), tr.h);
        }
        if self.tray_vertical() { Rect::new(tr.x, tr.y + icons, tr.w, (ck.y - tr.y - icons).max(0.0)) } else { Rect::new(tr.x + icons, tr.y, (ck.x - tr.x - icons).max(0.0), tr.h) }
    }
    /// The interactive part at the left of the panel: the Nacre menu (macOS) or "Activities" (GNOME / Ubuntu).
    pub fn panel_left_rect(&self) -> Rect {
        let p = self.panel_rect();
        if self.settings.bar_style == 2 { Rect::new(p.x + 6.0, p.y + 2.0, 34.0, p.h - 4.0) } else { Rect::new(p.x + 6.0, p.y + 2.0, 96.0, p.h - 4.0) }
    }
    /// Where Quick Settings opens: next to the tray, on the side facing the screen's inside.
    pub fn qs_anchor(&self, w: f32, h: f32) -> Rect {
        let g = 10.0;
        if self.has_panel() {
            let p = self.panel_rect();
            let s = self.primary();
            return Rect::new((s.right() - bar_margin() - w).max(s.x + bar_margin()), p.bottom() + g, w, h);
        }
        let d = self.dock_rect();
        let s = self.primary();
        let (x, y) = ((s.right() - bar_margin() - w).max(s.x + bar_margin()), (s.bottom() - bar_margin() - h).max(s.y + bar_margin()));
        match self.bar_pos() {
            1 => Rect::new(d.right() + g, y, w, h),
            2 => Rect::new(x, d.bottom() + g, w, h),
            3 => Rect::new(d.x - g - w, y, w, h),
            _ => Rect::new(x, d.y - g - h, w, h),
        }
    }

    // ------------------------------------------------------------------ show desktop
    /// Minimize everything, or bring back what the last press minimized.
    pub fn toggle_show_desktop(&mut self) {
        if self.desktop_shown.is_empty() {
            for w in self.windows.iter_mut().filter(|w| !w.closing && !w.minimized) {
                w.minimized = true;
                self.desktop_shown.push(w.id);
            }
        } else {
            let ids = std::mem::take(&mut self.desktop_shown);
            for w in self.windows.iter_mut().filter(|w| ids.contains(&w.id)) {
                w.minimized = false;
            }
        }
        self.ui.focus = None;
    }

    // ------------------------------------------------------------------ drawing
    pub(super) fn draw_taskbar(&mut self, c: &mut Canvas, dt: f32, instant: bool) {
        let t = self.tokens.clone();
        let d = self.dock_rect();
        let pad = 40.0;
        c.begin_layer(Rect::new(d.x - pad, d.y - pad, d.w + 2.0 * pad, d.h + 2.0 * pad), 1.0);
        let rad = self.bar_radius_eff();
        if self.floating() {
            c.soft_shadow(d, rad, 20.0, 0.6);
        }
        c.glass(d, rad, &t);
        let slots = self.dock_slots();
        self.dock_hover.resize(slots.len(), Spring::new(0.0, SPRING_HOVER));
        let top_win = self.windows.iter().rev().find(|w| !w.closing && !w.minimized).map(|w| (w.id, w.app));
        let vertical = self.bar_vertical();
        let pos = self.bar_pos();
        let s_icon = self.icon_size();
        let mut separator_after: Option<usize> = None;
        for (i, slot) in slots.iter().enumerate() {
            let base = self.dock_item(i);
            c.cursor_area(base, "pointer");
            let hov = !self.launcher_open && !self.qs_open && !self.power_open && base.contains(self.ui.mx, self.ui.my);
            self.dock_hover[i].target = if hov { 1.0 } else { 0.0 };
            self.dock_hover[i].step(dt, instant);
            use glass_ui::anim::hover as fx;
            let k = self.dock_hover[i].x;
            let mut sc = if self.settings.anim_hover == fx::MAGNIFY { 1.0 + self.settings.bar_magnify * k } else { 1.0 };
            if self.settings.anim_press && hov && self.ui.down {
                sc *= 0.88; // the icon dips under the finger
            }
            let (cx, cy) = (base.x + base.w / 2.0, base.y + base.h / 2.0);
            // magnify away from the bar's outer edge (toward the screen's inside)
            let (w2, h2) = (base.w * sc, base.h * sc);
            let r = match pos {
                1 => Rect::new(base.x, cy - h2 / 2.0, w2, h2),
                2 => Rect::new(cx - w2 / 2.0, base.y, w2, h2),
                3 => Rect::new(base.right() - w2, cy - h2 / 2.0, w2, h2),
                _ => Rect::new(cx - w2 / 2.0, base.bottom() - h2, w2, h2),
            };
            // lift: away from the edge the bar sits on
            let r = if self.settings.anim_hover == fx::LIFT {
                let d = 7.0 * k;
                match pos { 1 => Rect::new(r.x + d, r.y, r.w, r.h), 2 => Rect::new(r.x, r.y + d, r.w, r.h), 3 => Rect::new(r.x - d, r.y, r.w, r.h), _ => Rect::new(r.x, r.y - d, r.w, r.h) }
            } else {
                r
            };
            if self.settings.anim_hover == fx::GLOW && k > 0.02 {
                for (grow, a) in [(9.0, 30.0), (5.0, 55.0), (2.0, 80.0)] {
                    c.fill_rrect(r.inset(-grow), r.w * 0.4, [t.accent[0], t.accent[1], t.accent[2], (a * k.min(1.0)) as u8]);
                }
            }
            let (icon, wins): (Icon, Vec<usize>) = match slot {
                DockSlot::Launcher => (Icon::Launcher, vec![]),
                DockSlot::App(a) => (APPS[*a].icon, (0..self.windows.len()).filter(|&k| self.windows[k].app == APPS[*a].kind && !self.windows[k].closing).collect()),
                DockSlot::Pinned(p) => (self.installed.get(*p).and_then(|a| glass_ui::icons::for_app(&a.id)).unwrap_or(Icon::Generic), self.windows_of(*p)),
                DockSlot::Window(id) => (self.windows.iter().position(|w| w.id == *id).map(|k| self.window_icon(k)).unwrap_or(Icon::Generic), self.windows.iter().position(|w| w.id == *id).into_iter().collect()),
            };
            if matches!(slot, DockSlot::Window(_)) && separator_after.is_none() {
                separator_after = Some(i);
            }
            let themed = match slot {
                DockSlot::Pinned(p) => self.installed_icon(*p),
                DockSlot::Window(id) => self.windows.iter().position(|w| w.id == *id).and_then(|wi| self.installed_idx_of_window(wi)).and_then(|i| self.installed_icon(i)),
                _ => None,
            };
            match themed {
                Some(pm) => glass_ui::icons::themed_icon(c, r, &pm),
                None if icon == Icon::Launcher && self.settings.launcher_logo => glass_ui::brand::mark(c, r),
                None if matches!(slot, DockSlot::Window(_)) && wins.first().is_some_and(|&k| matches!(self.windows[k].app, AppKind::External(id) if self.externals.get(&id).is_some_and(|e| e.app_id == "glass-installer"))) => glass_ui::brand::mark(c, r),
                None => app_icon(c, r, icon),
            }
            let all_minimized = !wins.is_empty() && wins.iter().all(|&k| self.windows[k].minimized);
            if all_minimized {
                c.fill_rrect(r, r.w * 0.26, [10, 14, 28, 110]); // minimized apps look parked
            }
            if self.dock_focus == Some(i) {
                c.stroke_rrect(base.inset(-4.0), t.radius_control + 6.0, 2.5, t.accent);
            }
            if !wins.is_empty() {
                let active = wins.iter().any(|&k| Some((self.windows[k].id, self.windows[k].app)) == top_win);
                let col = if active { t.accent } else { t.wash(190) };
                match self.settings.bar_indicator {
                    2 => {}
                    1 => {
                        // a dot, like macOS
                        let (px, py) = match pos {
                            1 => (d.x + 4.5, cy),
                            2 => (cx, d.y + 4.5),
                            3 => (d.right() - 4.5, cy),
                            _ => (cx, d.bottom() - 4.5),
                        };
                        c.fill_circle(px, py, if active { 2.6 } else { 2.0 }, col);
                    }
                    _ => {
                        let (len, th) = if active { (14.0, 3.5) } else { (5.0, 3.5) };
                        let ind = match pos {
                            1 => Rect::new(d.x + 3.0, cy - len / 2.0, th, len),
                            2 => Rect::new(cx - len / 2.0, d.y + 3.0, len, th),
                            3 => Rect::new(d.right() - 3.0 - th, cy - len / 2.0, th, len),
                            _ => Rect::new(cx - len / 2.0, d.bottom() - 3.0 - th, len, th),
                        };
                        c.fill_rrect(ind, 2.0, col);
                    }
                }
            }
        }
        // hairline between apps and open windows
        if let Some(i) = separator_after {
            let b = self.dock_item(i);
            if vertical {
                c.fill_rrect(Rect::new(d.x + 14.0, b.y - self.gap_icons() / 2.0 - 0.5, d.w - 28.0, 1.0), 0.0, t.wash(50));
            } else {
                c.fill_rrect(Rect::new(b.x - self.gap_icons() / 2.0 - 0.5, d.y + 14.0, 1.0, d.h - 28.0), 0.0, t.wash(50));
            }
        }
        let _ = s_icon;
        if !self.has_panel() {
            self.draw_tray(c);
        }
        c.end_layer();
        if let Some(key) = self.dragged_pin() {
            let s = self.icon_size() * 1.12;
            let (mx, my) = (self.ui.mx, self.ui.my);
            let r = Rect::new(mx - s / 2.0, my - s / 2.0, s, s);
            c.begin_layer(r.inset(-90.0), 1.0);
            let themed = self.installed.iter().position(|a| a.id == key).and_then(|i| self.installed_icon(i));
            match themed {
                Some(pm) => glass_ui::icons::themed_icon(c, r, &pm),
                None => app_icon(c, r, bar_items::builtin_of(&key).map(|a| APPS[a].icon).or_else(|| glass_ui::icons::for_app(&key)).unwrap_or(Icon::Generic)),
            }
            if self.drag_would_unpin() {
                let label = "Release to unpin";
                let w = c.text_width(label, 12.5, true) + 22.0;
                let pill = Rect::new((mx - w / 2.0).clamp(4.0, self.w - w - 4.0), r.y - 32.0, w, 24.0);
                c.glass(pill, 12.0, &t);
                c.text(pill.x + 11.0, pill.y + 16.5, label, 12.5, true, t.text);
            }
            c.end_layer();
        }
    }

    /// The top panel: a thin glass strip with the Nacre menu / Activities on the left, the clock and the status icons.
    pub(super) fn draw_panel(&mut self, c: &mut Canvas) {
        if !self.has_panel() {
            return;
        }
        let t = self.tokens.clone();
        let p = self.panel_rect();
        c.begin_layer(Rect::new(p.x, p.y, p.w, p.h + 20.0), 1.0);
        c.soft_shadow(p, 0.0, 10.0, 0.35);
        c.glass(p, 0.0, &t);
        let cy = p.y + p.h / 2.0;
        // left: the Nacre menu (macOS) or Activities (GNOME / Ubuntu)
        let left = self.panel_left_rect();
        c.cursor_area(left, "pointer");
        let hov = left.contains(self.ui.mx, self.ui.my);
        if self.settings.bar_style == 2 {
            if hov || self.launcher_open {
                c.fill_rrect(left, 7.0, t.wash(if self.launcher_open { 46 } else { 26 }));
            }
            // a small glass drop as the logo
            c.fill_circle(left.x + 17.0, cy, 6.5, t.accent);
            c.stroke_rrect(Rect::new(left.x + 10.5, cy - 6.5, 13.0, 13.0), 6.5, 1.2, [255, 255, 255, 140]);
            // the active app's name in bold, like a menu bar
            let name = match self.top_index() {
                Some(i) => self.window_title(i),
                None => "Desktop".to_string(),
            };
            let name = c.ellipsize(&name, 14.0, true, 260.0);
            c.text(left.right() + 8.0, cy + 5.0, &name, 14.0, true, t.text);
        } else {
            if hov || self.overview {
                c.fill_rrect(left, 7.0, t.wash(if self.overview { 46 } else { 26 }));
            }
            let w = c.text_width("Activities", 14.0, true);
            c.text(left.x + (left.w - w) / 2.0, cy + 5.0, "Activities", 14.0, true, t.text);
        }
        // right: status, clock
        let (qb, ck) = (self.qs_button_rect(), self.clock_rect());
        self.qs_button = qb;
        if self.qs_open || qb.contains(self.ui.mx, self.ui.my) {
            c.fill_rrect(qb.inset(2.0), 7.0, t.wash(if self.qs_open { 46 } else { 26 }));
        }
        if self.calendar_open || ck.contains(self.ui.mx, self.ui.my) {
            c.fill_rrect(ck.inset(2.0), 7.0, t.wash(if self.calendar_open { 46 } else { 26 }));
        }
        let col = t.text;
        let mut x = qb.x + 12.0;
        if self.sys.wifi_present && self.settings.bar_status {
            let sig = self.sys.wifi_list.iter().find(|n| n.active).map(|n| n.signal).unwrap_or(0);
            let on = self.sys.wifi_on && self.sys.wifi_active.is_some();
            signal_bars(c, x, cy - 7.0, if on { sig } else { 0 }, col, t.wash(80));
            x += 30.0;
        }
        if let Some((v, m)) = self.sys.volume.filter(|_| self.settings.bar_status) {
            speaker(c, x, cy - 7.0, m || v == 0, v, col);
            x += 30.0;
        }
        if let Some((pct, ch)) = self.sys.battery.filter(|_| self.settings.bar_status) {
            battery_icon(c, x, cy - 6.0, pct, ch, col);
        }
        let now = chrono::Local::now();
        let time = if self.settings.clock_24h { now.format("%H:%M").to_string() } else { now.format("%-I:%M %p").to_string() };
        let line = if self.settings.clock_show_date { format!("{}  {}", now.format("%a %b %-d"), time) } else { time };
        let lw = c.text_width(&line, 14.0, true);
        if self.settings.bar_clock {
            c.text(ck.x + (ck.w - lw) / 2.0, cy + 5.0, &line, 14.0, true, col);
        }
        self.draw_tray_icons(c);
        self.draw_bt_icon(c);
        self.draw_power_button(c, 7.0);
        c.end_layer();
    }

    fn draw_tray(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let tr = self.tray_rect();
        let (qb, ck) = (self.qs_button_rect(), self.clock_rect());
        self.qs_button = qb;
        if self.qs_open || qb.contains(self.ui.mx, self.ui.my) {
            c.fill_rrect(qb, 14.0, t.wash(if self.qs_open { 46 } else { 26 }));
        }
        if self.calendar_open || ck.contains(self.ui.mx, self.ui.my) {
            c.fill_rrect(ck, 14.0, t.wash(if self.calendar_open { 46 } else { 26 }));
        }
        self.draw_tray_icons(c);
        self.draw_bt_icon(c);
        self.draw_power_button(c, 12.0);
        let (time, date) = clock_strings(self.settings.clock_24h, self.settings.clock_show_date);
        let col = t.text;
        if self.tray_vertical() {
            let cx = tr.x + tr.w / 2.0;
            let mut y = qb.y + 8.0;
            if self.sys.wifi_present && self.settings.bar_status {
                let sig = self.sys.wifi_list.iter().find(|n| n.active).map(|n| n.signal).unwrap_or(0);
                let on = self.sys.wifi_on && self.sys.wifi_active.is_some();
                signal_bars(c, cx - 9.0, y, if on { sig } else { 0 }, col, t.wash(80));
                y += 26.0;
            }
            if let Some((v, m)) = self.sys.volume.filter(|_| self.settings.bar_status) {
                speaker(c, cx - 10.0, y, m || v == 0, v, col);
                y += 26.0;
            }
            if let Some((p, ch)) = self.sys.battery.filter(|_| self.settings.bar_status) {
                battery_icon(c, cx - 12.0, y, p, ch, col);
                y += 26.0;
            }
            if !self.settings.bar_clock {
                return self.draw_show_desktop(c);
            }
            // compact clock: "3:45" over "PM"
            let (hm, ap) = match time.rsplit_once(' ') {
                Some((a, b)) => (a.to_string(), b.to_string()),
                None => (time.clone(), String::new()),
            };
            let w = c.text_width(&hm, 13.0, true);
            c.text(cx - w / 2.0, y + 16.0, &hm, 13.0, true, col);
            if !ap.is_empty() {
                let w = c.text_width(&ap, 11.0, false);
                c.text(cx - w / 2.0, y + 32.0, &ap, 11.0, false, t.text_dim);
            }
        } else {
            let mut x = qb.x + 12.0;
            let cy = tr.y + tr.h / 2.0;
            if self.sys.wifi_present && self.settings.bar_status {
                let sig = self.sys.wifi_list.iter().find(|n| n.active).map(|n| n.signal).unwrap_or(0);
                let on = self.sys.wifi_on && self.sys.wifi_active.is_some();
                signal_bars(c, x, cy - 7.0, if on { sig } else { 0 }, col, t.wash(80));
                x += 30.0;
            }
            if let Some((v, m)) = self.sys.volume.filter(|_| self.settings.bar_status) {
                speaker(c, x, cy - 7.0, m || v == 0, v, col);
                x += 30.0;
            }
            if let Some((p, ch)) = self.sys.battery.filter(|_| self.settings.bar_status) {
                battery_icon(c, x, cy - 6.0, p, ch, col);
                x += 54.0;
            }
            let tw = c.text_width(&time, 14.0, true);
            if !self.settings.bar_clock {
            } else if date.is_empty() {
                c.text(x + 6.0, cy + 5.0, &time, 14.0, true, col);
            } else {
                c.text(x + (90.0 - tw).max(0.0), cy - 2.0, &time, 14.0, true, col);
                let dw = c.text_width(&date, 11.0, false);
                c.text(x + (90.0 - dw).max(0.0), cy + 13.0, &date, 11.0, false, t.text_dim);
            }
        }
        self.draw_show_desktop(c);
    }
    fn draw_show_desktop(&mut self, c: &mut Canvas) {
        if !self.settings.bar_show_desktop {
            return;
        }
        let t = self.tokens.clone();
        let sd = self.show_desktop_rect();
        c.cursor_area(sd, "pointer");
        let hov = sd.contains(self.ui.mx, self.ui.my);
        // a thin inset hairline (the whole rect is the click target)
        let line = if self.tray_vertical() { Rect::new(sd.x + 6.0, sd.y + sd.h / 2.0 - 1.0, sd.w - 12.0, 2.0) } else { Rect::new(sd.x + sd.w / 2.0 - 1.0, sd.y + 6.0, 2.0, sd.h - 12.0) };
        c.fill_rrect(line, 1.0, t.wash(if hov { 150 } else if self.desktop_shown.is_empty() { 60 } else { 120 }));
    }
}

#[cfg(test)]
mod clear_of_the_bar {
    use super::*;
    use glass_ui::canvas::Canvas;

    #[test]
    fn windows_never_go_under_a_taskbar_that_is_shown() {
        let dir = std::env::temp_dir().join(format!("nacre-clear-{}", std::process::id()));
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        let run = |d: &mut Desktop, c: &mut Canvas| {
            for _ in 0..4 {
                d.frame(60.0, c);
            }
        };
        for (style, pos, hide) in [(0, 0, false), (0, 1, false), (0, 2, false), (0, 3, false), (1, 0, false), (2, 0, false), (4, 0, false), (0, 0, true)] {
            let mut d = Desktop::new(1280, 800, Settings { reduced_motion: true, ..Default::default() });
            d.settings.apply_bar_style(style);
            d.settings.dock_pos = pos;
            d.settings.dock_autohide = hide;
            let mut c = Canvas::new(1280, 800);
            run(&mut d, &mut c);
            d.open_external_for_test("some.app", "Window");
            run(&mut d, &mut c);
            let screen = d.primary();
            let at = format!("style {style} side {pos} hide {hide}");
            let check = |d: &Desktop, when: &str| {
                let r = d.windows.last().unwrap().rect;
                if !hide {
                    let bar = d.dock_rect();
                    let b = d.work_bounds_in(screen);
                    let (l, t, rr, bb) = d.insets();
                    assert!((l == 0.0 || r.x >= b.x - 0.5) && (t == 0.0 || r.y >= b.y - 0.5) && (rr == 0.0 || r.right() <= b.right() + 0.5) && (bb == 0.0 || r.bottom() <= b.bottom() + 0.5), "{at} {when}: window {r:?} bar {bar:?} room {b:?}");
                }
            };
            // carried by its title bar toward each edge
            for to in [(640.0, 799.0), (1.0, 400.0), (1279.0, 400.0), (640.0, 1.0), (1279.0, 799.0)] {
                let r = d.windows.last().unwrap().rect;
                let grab = (r.x + r.w / 2.0, r.y + 12.0);
                d.pointer_move(grab.0, grab.1);
                d.frame(600.0, &mut c);
                d.pointer_button(true);
                d.frame(16.0, &mut c);
                for k in 1..=5 {
                    let f = k as f32 / 5.0;
                    // stopping short of the edge's snap zones
                    let end = (to.0 + (640.0 - to.0) * 0.12, to.1 + (400.0 - to.1) * 0.12);
                    d.pointer_move(grab.0 + (end.0 - grab.0) * f, grab.1 + (end.1 - grab.1) * f);
                    d.frame(16.0, &mut c);
                    check(&d, "carried");
                }
                d.pointer_button(false);
                run(&mut d, &mut c);
                check(&d, "let go");
            }
            if hide {
                // a hidden bar takes no room: a window may reach the bottom edge and beyond
                for _ in 0..60 {
                    d.key_move_window(0.0, 24.0);
                }
                assert!(d.windows.last().unwrap().rect.bottom() > 800.0 - 40.0, "{at}");
                continue;
            }
            // keys move and resize it no further either
            for (dx, dy) in [(0.0, 24.0), (-24.0, 0.0), (24.0, 0.0), (0.0, -24.0)] {
                for _ in 0..70 {
                    d.key_move_window(dx, dy);
                }
                check(&d, "moved by keys");
            }
            d.key_move_window(0.0, 3000.0);
            for _ in 0..90 {
                d.key_resize_window(24.0, 24.0);
            }
            check(&d, "grown by keys");
            // restored from maximized after the bar moved to another side
            d.key_toggle_maximize();
            d.settings.dock_pos = (pos + 1) % 4;
            run(&mut d, &mut c);
            d.key_toggle_maximize();
            run(&mut d, &mut c);
            check(&d, "restored");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
