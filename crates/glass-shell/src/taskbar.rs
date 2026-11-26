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
        let mut r = Rect::new(0.0, 0.0, self.w, h);
        if self.fullscreen_top().is_some() {
            r.y = -h - 40.0;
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
    /// Screen area not covered by the bar.
    pub fn work_bounds(&self) -> Rect {
        let (l, t, r, b) = self.insets();
        Rect::new(l, t, (self.w - l - r).max(1.0), (self.h - t - b).max(1.0))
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
        let (start, avail) = if vertical { (ph + m, (self.h - ph - 2.0 * m).max(1.0)) } else { (m, (self.w - 2.0 * m).max(1.0)) };
        let len = if self.settings.bar_fit { self.fit_len().min(avail) } else { (avail * self.settings.bar_length.clamp(0.3, 1.0)).min(avail) };
        let off = match self.settings.bar_align {
            0 => 0.0,
            2 => avail - len,
            _ => (avail - len) / 2.0,
        };
        let a = start + off;
        let mut r = match self.bar_pos() {
            1 => Rect::new(m, a, t, len),
            2 => Rect::new(a, ph + m, len, t),
            3 => Rect::new(self.w - m - t, a, t, len),
            _ => Rect::new(a, self.h - m - t, len, t),
        };
        if self.fullscreen_top().is_some() {
            // a fullscreen window owns the whole screen: the bar is out of reach
            match self.bar_pos() {
                1 => r.x = -r.w - 40.0,
                2 => r.y = -r.h - 40.0,
                3 => r.x = self.w + 40.0,
                _ => r.y = self.h + 40.0,
            }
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
        let at_edge = match self.bar_pos() {
            1 => mx <= edge,
            2 => my <= edge + self.panel_h(),
            3 => mx >= self.w - edge - 1.0,
            _ => my >= self.h - edge - 1.0,
        };
        let busy = self.qs_open || self.launcher_open || self.ctx.is_some() || self.calendar_open;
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
        let mut v = vec![DockSlot::Launcher];
        v.extend((0..APPS.len()).filter(|&i| APPS[i].pinned).map(DockSlot::App));
        let pinned = self.pinned_indices();
        v.extend(pinned.iter().map(|&i| DockSlot::Pinned(i)));
        // every other external window gets its own slot (minimized ones included)
        v.extend(
            self.windows
                .iter()
                .filter(|w| !w.closing)
                .filter(|w| match w.app {
                    AppKind::External(id) => !pinned.iter().any(|&i| self.app_matches(i, id)),
                    kind => !def(kind).pinned,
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
        let mut n = 12.0;
        for (on, w) in [(self.sys.wifi_present, 30.0), (self.sys.volume.is_some(), 30.0), (self.sys.battery.is_some(), 54.0)] {
            if on {
                n += w;
            }
        }
        n
    }
    /// Space the graphics reading takes in the status area (none when off or there is no adapter).
    fn gpu_len(&self) -> f32 {
        if !self.settings.bar_gpu || self.gpu.is_none() {
            0.0
        } else if self.has_panel() {
            70.0
        } else if self.tray_vertical() {
            32.0
        } else {
            44.0
        }
    }
    /// The graphics reading: clicking it opens the Task Manager's graphics page.
    pub fn gpu_rect(&self) -> Rect {
        let g = self.gpu_len();
        if g == 0.0 {
            return Rect::new(-100.0, -100.0, 0.0, 0.0);
        }
        let tr = self.tray_rect();
        if self.has_panel() {
            Rect::new(tr.x, tr.y + 2.0, g, tr.h - 4.0)
        } else if self.tray_vertical() {
            Rect::new(tr.x, tr.y, tr.w, g)
        } else {
            Rect::new(tr.x, tr.y, g, tr.h)
        }
    }
    /// Width of the clock in the top panel (one line: date and time).
    fn panel_clock_len(&self) -> f32 {
        if self.settings.clock_show_date { 176.0 } else { 90.0 }
    }
    /// Length of the tray along the bar.
    fn tray_len(&self) -> f32 {
        if self.tray_vertical() {
            let mut n = 70.0 + 8.0; // clock
            for on in [self.sys.wifi_present, self.sys.volume.is_some(), self.sys.battery.is_some()] {
                if on {
                    n += 26.0;
                }
            }
            n + 16.0 + self.gpu_len()
        } else {
            self.gpu_len() + self.status_len() + 6.0 + if self.settings.clock_show_date { 96.0 } else { 70.0 } + 14.0
        }
    }
    /// The status area (Wi-Fi, sound, battery, clock). Clicking it opens Quick Settings.
    pub fn tray_rect(&self) -> Rect {
        if self.has_panel() {
            let p = self.panel_rect();
            // macOS keeps the clock beside the status icons on the right; GNOME / Ubuntu put it in the middle
            let w = self.gpu_len() + if self.settings.bar_style == 2 { self.status_len() + self.panel_clock_len() } else { self.status_len() };
            return Rect::new(p.right() - 8.0 - w, p.y, w, p.h);
        }
        let d = self.dock_rect();
        let n = self.tray_len();
        let sd = 16.0; // show-desktop sliver
        if self.tray_vertical() {
            Rect::new(d.x + 4.0, d.bottom() - sd - n - 4.0, d.w - 8.0, n)
        } else {
            Rect::new(d.right() - sd - n - 4.0, d.y + 4.0, n, d.h - 8.0)
        }
    }
    /// The clock: opens the calendar.
    pub fn clock_rect(&self) -> Rect {
        let tr = self.tray_rect();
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
        if self.has_panel() {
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
        let (tr, ck, g) = (self.tray_rect(), self.clock_rect(), self.gpu_len());
        if self.has_panel() {
            return if self.settings.bar_style == 2 { Rect::new(tr.x + g, tr.y, (ck.x - tr.x - g).max(0.0), tr.h) } else { Rect::new(tr.x + g, tr.y, (tr.w - g).max(0.0), tr.h) };
        }
        if self.tray_vertical() { Rect::new(tr.x, tr.y + g, tr.w, (ck.y - tr.y - g).max(0.0)) } else { Rect::new(tr.x + g, tr.y, (ck.x - tr.x - g).max(0.0), tr.h) }
    }
    /// The interactive part at the left of the panel: the Glass menu (macOS) or "Activities" (GNOME / Ubuntu).
    pub fn panel_left_rect(&self) -> Rect {
        let p = self.panel_rect();
        if self.settings.bar_style == 2 { Rect::new(p.x + 6.0, p.y + 2.0, 34.0, p.h - 4.0) } else { Rect::new(p.x + 6.0, p.y + 2.0, 96.0, p.h - 4.0) }
    }
    /// Where Quick Settings opens: next to the tray, on the side facing the screen's inside.
    pub fn qs_anchor(&self, w: f32, h: f32) -> Rect {
        let g = 10.0;
        if self.has_panel() {
            let p = self.panel_rect();
            return Rect::new((self.w - bar_margin() - w).max(bar_margin()), p.bottom() + g, w, h);
        }
        let d = self.dock_rect();
        match self.bar_pos() {
            1 => Rect::new(d.right() + g, (self.h - bar_margin() - h).max(bar_margin()), w, h),
            2 => Rect::new((self.w - bar_margin() - w).max(bar_margin()), d.bottom() + g, w, h),
            3 => Rect::new(d.x - g - w, (self.h - bar_margin() - h).max(bar_margin()), w, h),
            _ => Rect::new((self.w - bar_margin() - w).max(bar_margin()), d.y - g - h, w, h),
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
            let hov = !self.launcher_open && !self.qs_open && base.contains(self.ui.mx, self.ui.my);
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
    }

    /// The top panel: a thin glass strip with the Glass menu / Activities on the left, the clock and the status icons.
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
        // left: the Glass menu (macOS) or Activities (GNOME / Ubuntu)
        let left = self.panel_left_rect();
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
        self.draw_gpu(c);
        let mut x = qb.x + 12.0;
        if self.sys.wifi_present {
            let sig = self.sys.wifi_list.iter().find(|n| n.active).map(|n| n.signal).unwrap_or(0);
            let on = self.sys.wifi_on && self.sys.wifi_active.is_some();
            signal_bars(c, x, cy - 7.0, if on { sig } else { 0 }, col, t.wash(80));
            x += 30.0;
        }
        if let Some((v, m)) = self.sys.volume {
            speaker(c, x, cy - 7.0, m || v == 0, v, col);
            x += 30.0;
        }
        if let Some((pct, ch)) = self.sys.battery {
            battery_icon(c, x, cy - 6.0, pct, ch, col);
        }
        let now = chrono::Local::now();
        let time = if self.settings.clock_24h { now.format("%H:%M").to_string() } else { now.format("%-I:%M %p").to_string() };
        let line = if self.settings.clock_show_date { format!("{}  {}", now.format("%a %b %-d"), time) } else { time };
        let lw = c.text_width(&line, 14.0, true);
        c.text(ck.x + (ck.w - lw) / 2.0, cy + 5.0, &line, 14.0, true, col);
        c.end_layer();
    }

    /// "GPU 41%": one line in the top panel, two in the bar.
    fn draw_gpu(&mut self, c: &mut Canvas) {
        let r = self.gpu_rect();
        let Some(g) = self.gpu.clone().filter(|_| r.w > 0.0) else { return };
        let t = self.tokens.clone();
        if r.contains(self.ui.mx, self.ui.my) {
            c.fill_rrect(r, if self.has_panel() { 7.0 } else { 14.0 }, t.wash(26));
        }
        let value = g.usage.map(|u| format!("{u:.0}%")).unwrap_or_else(|| "—".into());
        // a nearly saturated adapter stands out
        let col = if g.usage.is_some_and(|u| u >= 90.0) { [255, 120, 100, 255] } else { t.text };
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        if self.has_panel() {
            let (lw, vw) = (c.text_width("GPU", 11.0, false), c.text_width(&value, 14.0, true));
            let x = cx - (lw + 5.0 + vw) / 2.0;
            c.text(x, cy + 4.5, "GPU", 11.0, false, t.text_dim);
            c.text(x + lw + 5.0, cy + 5.0, &value, 14.0, true, col);
        } else {
            let vw = c.text_width(&value, 13.0, true);
            c.text(cx - vw / 2.0, cy - 1.0, &value, 13.0, true, col);
            let lw = c.text_width("GPU", 10.0, false);
            c.text(cx - lw / 2.0, cy + 12.0, "GPU", 10.0, false, t.text_dim);
        }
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
        self.draw_gpu(c);
        let (time, date) = clock_strings(self.settings.clock_24h, self.settings.clock_show_date);
        let col = t.text;
        if self.tray_vertical() {
            let cx = tr.x + tr.w / 2.0;
            let mut y = qb.y + 8.0;
            if self.sys.wifi_present {
                let sig = self.sys.wifi_list.iter().find(|n| n.active).map(|n| n.signal).unwrap_or(0);
                let on = self.sys.wifi_on && self.sys.wifi_active.is_some();
                signal_bars(c, cx - 9.0, y, if on { sig } else { 0 }, col, t.wash(80));
                y += 26.0;
            }
            if let Some((v, m)) = self.sys.volume {
                speaker(c, cx - 10.0, y, m || v == 0, v, col);
                y += 26.0;
            }
            if let Some((p, ch)) = self.sys.battery {
                battery_icon(c, cx - 12.0, y, p, ch, col);
                y += 26.0;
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
            if self.sys.wifi_present {
                let sig = self.sys.wifi_list.iter().find(|n| n.active).map(|n| n.signal).unwrap_or(0);
                let on = self.sys.wifi_on && self.sys.wifi_active.is_some();
                signal_bars(c, x, cy - 7.0, if on { sig } else { 0 }, col, t.wash(80));
                x += 30.0;
            }
            if let Some((v, m)) = self.sys.volume {
                speaker(c, x, cy - 7.0, m || v == 0, v, col);
                x += 30.0;
            }
            if let Some((p, ch)) = self.sys.battery {
                battery_icon(c, x, cy - 6.0, p, ch, col);
                x += 54.0;
            }
            let tw = c.text_width(&time, 14.0, true);
            if date.is_empty() {
                c.text(x + 6.0, cy + 5.0, &time, 14.0, true, col);
            } else {
                c.text(x + (90.0 - tw).max(0.0), cy - 2.0, &time, 14.0, true, col);
                let dw = c.text_width(&date, 11.0, false);
                c.text(x + (90.0 - dw).max(0.0), cy + 13.0, &date, 11.0, false, t.text_dim);
            }
        }
        // show desktop
        let sd = self.show_desktop_rect();
        let hov = sd.contains(self.ui.mx, self.ui.my);
        // a thin inset hairline (the whole rect is the click target)
        let line = if self.tray_vertical() { Rect::new(sd.x + 6.0, sd.y + sd.h / 2.0 - 1.0, sd.w - 12.0, 2.0) } else { Rect::new(sd.x + sd.w / 2.0 - 1.0, sd.y + 6.0, 2.0, sd.h - 12.0) };
        c.fill_rrect(line, 1.0, t.wash(if hov { 150 } else if self.desktop_shown.is_empty() { 60 } else { 120 }));
    }
}
