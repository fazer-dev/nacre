//! System panels: top-bar status cluster, Quick Settings, and the Network / Sound / Bluetooth / Power settings pages.
//! A child module of `desktop` so it can use the desktop's private state.
use super::*;
use crate::services::{BtDev, Cmd, PowerAction, WifiNet};

const ROW: f32 = 38.0;
/// How long a first click on a power action waits for its confirming second click.
const CONFIRM_MS: f32 = 5000.0;

fn signal_bars(c: &mut Canvas, x: f32, y: f32, signal: u8, col: [u8; 4], dim: [u8; 4]) {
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
fn speaker(c: &mut Canvas, x: f32, y: f32, muted: bool, level: u8, col: [u8; 4]) {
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
fn battery_icon(c: &mut Canvas, x: f32, y: f32, pct: u8, charging: bool, col: [u8; 4]) {
    c.stroke_rrect(Rect::new(x + 0.5, y + 0.5, 20.0, 11.0), 3.0, 1.4, col);
    c.fill_rrect(Rect::new(x + 21.5, y + 3.5, 2.0, 5.0), 1.0, col);
    let w = 16.0 * pct as f32 / 100.0;
    let fill = if charging { [90, 220, 140, 255] } else if pct <= 15 { [255, 95, 96, 255] } else { col };
    c.fill_rrect(Rect::new(x + 2.5, y + 2.5, w.max(1.5), 7.0), 1.5, fill);
}

fn list_row(ui: &mut Ui, c: &mut Canvas, t: &Tokens, id: u32, r: Rect, selected: bool) -> bool {
    ui.ids.push(id);
    let hov = ui.hover(r);
    if selected {
        c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], 64]);
        c.stroke_rrect(r.inset(0.5), 8.0, 1.0, [t.accent[0], t.accent[1], t.accent[2], 170]);
    } else if hov {
        c.fill_rrect(r, 8.0, [255, 255, 255, 24]);
    }
    if ui.focus == Some(id) {
        c.stroke_rrect(r.inset(-1.0), 9.0, 2.0, t.text);
    }
    (hov && ui.clicked) || (ui.focus == Some(id) && ui.activate)
}

impl Desktop {
    // ------------------------------------------------------------------ plumbing
    pub fn attach_services(&mut self, s: crate::services::Services) {
        self.services = Some(s);
    }
    fn svc(&self, c: Cmd) {
        if let Some(s) = &self.services {
            s.send(c);
        }
    }
    /// Pull the latest service snapshot and the clock. Returns true when something visible changed
    /// (so a compositor that skips idle frames knows to redraw).
    pub fn poll_services(&mut self) -> bool {
        let mut changed = false;
        if let Some(s) = &self.services {
            let st = s.state();
            if st != self.sys {
                self.sys = st;
                changed = true;
            }
        }
        let clock = clock_text();
        if clock != self.clock_text {
            self.clock_text = clock;
            changed = true;
        }
        changed
    }
    /// Open (or raise) Settings on a given page.
    pub fn open_settings_page(&mut self, page: usize) {
        self.qs_open = false;
        self.open_app(AppKind::Settings);
        if let Some(w) = self.windows.iter_mut().rev().find(|w| w.app == AppKind::Settings && !w.closing) {
            w.page = page;
        }
    }
    pub fn toggle_quick_settings(&mut self) {
        self.qs_open = !self.qs_open;
        self.launcher_open = false;
        self.power_pending = None;
    }
    fn qs_base_h(&self) -> f32 {
        let rows = [self.sys.wifi_present, self.sys.bt_present].iter().filter(|b| **b).count() as f32 * 54.0
            + [self.sys.volume.is_some(), self.sys.brightness.is_some()].iter().filter(|b| **b).count() as f32 * 58.0
            + if self.sys.battery.is_some() { 24.0 } else { 0.0 };
        18.0 + rows + 40.0 + 24.0 + 70.0
    }
    pub fn qs_rect(&self) -> Rect {
        // the power menu grows the panel downward; the buttons above it never move
        Rect::new((self.w - 360.0).max(0.0), TOPBAR_H + 6.0, 350.0, self.qs_base_h() + if self.power_menu { 50.0 } else { 0.0 })
    }

    // ------------------------------------------------------------------ top bar
    pub(super) fn draw_status_cluster(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let mut x = self.w - 14.0;
        let clk = self.clock_text.clone();
        let wd = c.text_width(&clk, 13.0, true);
        x -= wd;
        c.text(x, 22.0, &clk, 13.0, true, t.text);
        let right = self.w - 8.0;
        x -= 16.0;
        if let Some((pct, charging)) = self.sys.battery {
            x -= 24.0;
            battery_icon(c, x, 11.0, pct, charging, t.text);
            let s = format!("{pct}%");
            let w = c.text_width(&s, 12.0, false);
            x -= w + 6.0;
            c.text(x, 21.0, &s, 12.0, false, t.text_dim);
            x -= 14.0;
        }
        if let Some((v, muted)) = self.sys.volume {
            x -= 20.0;
            speaker(c, x, 10.0, muted || v == 0, v, t.text);
            x -= 14.0;
        }
        if self.sys.wifi_present {
            x -= 20.0;
            let sig = self.sys.wifi_list.iter().find(|n| n.active).map(|n| n.signal).unwrap_or(0);
            let on = self.sys.wifi_on && self.sys.wifi_active.is_some();
            signal_bars(c, x, 9.0, if on { sig } else { 0 }, t.text, [255, 255, 255, if on { 60 } else { 90 }]);
            x -= 12.0;
        }
        self.qs_button = Rect::new(x, 0.0, right - x, TOPBAR_H);
        if self.qs_open || self.qs_button.contains(self.ui.mx, self.ui.my) {
            c.fill_rrect(Rect::new(x - 4.0, 4.0, right - x + 8.0, TOPBAR_H - 8.0), 8.0, [255, 255, 255, if self.qs_open { 42 } else { 24 }]);
        }
    }

    // ------------------------------------------------------------------ Quick Settings
    /// Where each control of the Quick Settings panel is (depends on which services exist). Used by drawing and tests.
    pub fn qs_layout(&self) -> QsLayout {
        let r = self.qs_rect();
        let (x, right) = (r.x + 20.0, r.right() - 20.0);
        let mut y = r.y + 18.0;
        let mut l = QsLayout::default();
        if self.sys.wifi_present {
            l.wifi = Some(Rect::new(right - 44.0, y, 44.0, 26.0));
            l.wifi_row = Some(Rect::new(x - 8.0, y - 6.0, r.w - 24.0, 46.0));
            y += 54.0;
        }
        if self.sys.bt_present {
            l.bt = Some(Rect::new(right - 44.0, y, 44.0, 26.0));
            l.bt_row = Some(Rect::new(x - 8.0, y - 6.0, r.w - 24.0, 46.0));
            y += 54.0;
        }
        if self.sys.volume.is_some() {
            l.vol_mute = Some(Rect::new(right - 44.0, y - 2.0, 44.0, 26.0));
            l.vol_slider = Some(Rect::new(x + 8.0, y + 34.0, r.w - 56.0, 10.0));
            l.vol_y = y;
            y += 58.0;
        }
        if self.sys.brightness.is_some() {
            l.bright = Some(Rect::new(x + 8.0, y + 34.0, r.w - 56.0, 10.0));
            l.bright_y = y;
            y += 58.0;
        }
        l.dnd = Rect::new(right - 44.0, y, 44.0, 26.0);
        l.dnd_y = y;
        y += 40.0;
        l.info_y = y;
        let by = r.y + self.qs_base_h() - 58.0;
        let bw = (r.w - 40.0 - 16.0) / 3.0;
        l.settings = Rect::new(x, by, bw, 34.0);
        l.lock = Rect::new(x + bw + 8.0, by, bw, 34.0);
        l.power = Rect::new(x + 2.0 * (bw + 8.0), by, bw, 34.0);
        let pw = (r.w - 40.0 - 16.0) / 3.0;
        for k in 0..3 {
            l.power_items[k] = Rect::new(x + k as f32 * (pw + 8.0), by + 44.0, pw, 38.0);
        }
        l
    }

    pub(super) fn draw_quick_settings(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let r = self.qs_rect();
        c.soft_shadow(r, 20.0, 22.0, 0.7);
        c.glass(r, 20.0, &t);
        self.ui.ids.clear();
        let l = self.qs_layout();
        let x = r.x + 20.0;
        let s = self.sys.clone();
        if let (Some(tg), Some(row)) = (l.wifi, l.wifi_row) {
            if self.ui.hover(row) && self.ui.clicked && !tg.contains(self.ui.mx, self.ui.my) {
                self.open_settings_page(P_NETWORK);
                return;
            }
            c.text(x, tg.y + 12.0, "Wi-Fi", 15.0, true, t.text);
            c.text(x, tg.y + 32.0, &s.busy.clone().unwrap_or_else(|| s.wifi_status()), 12.0, false, t.text_dim);
            let v = self.ui.toggle(c, &t, 9001, tg, s.wifi_on);
            if v != s.wifi_on {
                self.svc(Cmd::WifiPower(v));
            }
        }
        if let (Some(tg), Some(row)) = (l.bt, l.bt_row) {
            if self.ui.hover(row) && self.ui.clicked && !tg.contains(self.ui.mx, self.ui.my) {
                self.open_settings_page(P_BLUETOOTH);
                return;
            }
            let n = s.bt_devs.iter().filter(|d| d.connected).count();
            c.text(x, tg.y + 12.0, "Bluetooth", 15.0, true, t.text);
            c.text(x, tg.y + 32.0, &if !s.bt_on { "Off".to_string() } else if n > 0 { format!("{n} connected") } else { "On".to_string() }, 12.0, false, t.text_dim);
            let v = self.ui.toggle(c, &t, 9002, tg, s.bt_on);
            if v != s.bt_on {
                self.svc(Cmd::BtPower(v));
            }
        }
        if let (Some((v, muted)), Some(mute), Some(sl)) = (s.volume, l.vol_mute, l.vol_slider) {
            c.text(x, l.vol_y + 12.0, "Volume", 15.0, true, t.text);
            let shown = self.pending_volume.map(|(p, _)| p).unwrap_or(v);
            c.text(x + 70.0, l.vol_y + 12.0, &format!("{shown}%"), 13.0, false, t.text_dim);
            let m = self.ui.toggle(c, &t, 9003, mute, !muted);
            if m == muted {
                self.svc(Cmd::SetMute(!m));
            }
            let nv = self.ui.slider(c, &t, 9004, sl, shown as f32, 0.0, 100.0);
            self.volume_changed(nv.round() as u8, shown);
        }
        if let (Some((cur, max)), Some(sl)) = (s.brightness, l.bright) {
            c.text(x, l.bright_y + 12.0, "Brightness", 15.0, true, t.text);
            let nv = self.ui.slider(c, &t, 9005, sl, cur as f32, 0.0, max as f32);
            if (nv - cur as f32).abs() >= 1.0 {
                self.svc(Cmd::SetBrightness(nv.round() as u32));
            }
        }
        c.text(x, l.dnd_y + 14.0, "Do not disturb", 15.0, true, t.text);
        let dnd = self.ui.toggle(c, &t, 9006, l.dnd, self.settings.dnd);
        if dnd != self.settings.dnd {
            self.settings.dnd = dnd;
            self.settings_dirty = true;
        }
        let mut iy = l.info_y;
        if let Some((pct, ch)) = s.battery {
            c.text(x, iy + 10.0, &format!("Battery {pct}%{}", if ch { " · charging" } else { "" }), 13.0, false, t.text_dim);
            iy += 24.0;
        }
        if let Some(e) = &s.error {
            let mut e = e.clone();
            e.truncate(48);
            c.text(x, iy + 10.0, &e, 12.0, false, t.danger);
        }
        if self.ui.button(c, &t, 9010, l.settings, "Settings", false) {
            self.open_settings_page(P_NETWORK);
            return;
        }
        if self.ui.button(c, &t, 9011, l.lock, "Lock", false) {
            self.svc(Cmd::Power(PowerAction::Lock));
            self.qs_open = false;
        }
        let power_label = if self.power_menu { "Cancel" } else { "Power" };
        if self.ui.button(c, &t, 9012, l.power, power_label, false) {
            self.power_menu = !self.power_menu;
            self.power_armed = None;
            self.power_pending = None;
        }
        if self.power_menu {
            self.draw_power_menu(c, l.power_items, 9020);
        }
        if self.ui.tab {
            let ids = self.ui.ids.clone();
            if !ids.is_empty() {
                let pos = self.ui.focus.and_then(|f| ids.iter().position(|&i| i == f));
                self.ui.focus = Some(ids[pos.map(|p| (p + 1) % ids.len()).unwrap_or(0)]);
            }
        }
    }

    /// Sleep / Restart / Shut down: the first click arms the action ("Really restart?"), the second confirms.
    fn draw_power_menu(&mut self, c: &mut Canvas, rects: [Rect; 3], base: u32) {
        let t = self.tokens.clone();
        if let Some((_, t0)) = self.power_pending {
            if self.clock_ms - t0 > CONFIRM_MS {
                self.power_pending = None;
                self.power_armed = None;
            }
        }
        let items = [(PowerAction::Suspend, "Sleep"), (PowerAction::Reboot, "Restart"), (PowerAction::PowerOff, "Shut down")];
        for (k, (a, name)) in items.iter().enumerate() {
            let armed = self.power_armed == Some(*a);
            let label = if armed { "Sure?".to_string() } else { name.to_string() };
            if self.ui.button(c, &t, base + k as u32, rects[k], &label, armed) {
                if armed {
                    self.power_armed = None;
                    self.power_menu = false;
                    self.power_pending = None;
                    self.qs_open = false;
                    self.svc(Cmd::Power(*a));
                } else {
                    self.power_armed = Some(*a);
                    self.power_pending = Some((*a, self.clock_ms));
                }
            }
        }
    }

    fn volume_changed(&mut self, new: u8, shown: u8) {
        if new != shown {
            self.pending_volume = Some((new, self.clock_ms));
            if self.clock_ms - self.last_vol_sent > 80.0 || new == 0 || new == 100 {
                self.last_vol_sent = self.clock_ms;
                self.svc(Cmd::SetVolume(new));
            }
        } else if let Some((p, t0)) = self.pending_volume {
            // make sure the final value was sent, then let the real state take over
            if self.clock_ms - t0 > 250.0 {
                self.svc(Cmd::SetVolume(p));
                self.pending_volume = None;
            }
        }
    }

    // ------------------------------------------------------------------ Settings pages
    pub(super) fn settings_network(&mut self, c: &mut Canvas, i: usize, pc: Rect, base: u32) {
        let t = self.tokens.clone();
        let s = self.sys.clone();
        let x = pc.x + 24.0;
        let right = pc.right() - 24.0;
        c.text(x, pc.y + 34.0, "Network", 20.0, true, t.text);
        if !s.wifi_present {
            c.text(x, pc.y + 76.0, "No Wi-Fi adapter found.", 14.0, false, t.text_dim);
            c.text(x, pc.y + 98.0, "Wired connections are managed by NetworkManager.", 12.0, false, t.text_dim);
            return;
        }
        c.text(x, pc.y + 66.0, "Wi-Fi", 15.0, true, t.text);
        c.text(x, pc.y + 84.0, &s.busy.clone().unwrap_or_else(|| s.wifi_status()), 12.0, false, t.text_dim);
        let v = self.ui.toggle(c, &t, base + 40, Rect::new(right - 44.0, pc.y + 60.0, 44.0, 26.0), s.wifi_on);
        if v != s.wifi_on {
            self.svc(Cmd::WifiPower(v));
        }
        if !s.wifi_on {
            return;
        }
        let list_top = pc.y + 104.0;
        let rows = 5usize;
        let n = s.wifi_list.len();
        let is_top = self.top_index() == Some(i);
        let sel_idx = self.net_sel.as_ref().and_then(|ss| s.wifi_list.iter().position(|w| &w.ssid == ss));
        // keyboard selection (when the password box is not focused)
        if is_top && self.ui.focus.is_none() && !self.net_input && n > 0 {
            let cur = sel_idx.unwrap_or(0);
            if self.ui.nav_down {
                self.net_sel = s.wifi_list.get((cur + 1).min(n - 1)).map(|w| w.ssid.clone());
            } else if self.ui.nav_up {
                self.net_sel = s.wifi_list.get(cur.saturating_sub(1)).map(|w| w.ssid.clone());
            }
        }
        let sel_idx = self.net_sel.as_ref().and_then(|ss| s.wifi_list.iter().position(|w| &w.ssid == ss));
        if let Some(si) = sel_idx {
            if si < self.net_scroll {
                self.net_scroll = si;
            } else if si >= self.net_scroll + rows {
                self.net_scroll = si + 1 - rows;
            }
        }
        self.net_scroll = self.net_scroll.min(n.saturating_sub(rows));
        for k in 0..rows.min(n.saturating_sub(self.net_scroll)) {
            let idx = self.net_scroll + k;
            let net: &WifiNet = &s.wifi_list[idx];
            let r = Rect::new(x - 8.0, list_top + k as f32 * ROW, right - x + 16.0, ROW - 4.0);
            if list_row(&mut self.ui, c, &t, base + 50 + k as u32, r, Some(idx) == sel_idx) {
                self.net_sel = Some(net.ssid.clone());
                self.net_input = false;
                self.net_password.clear();
            }
            signal_bars(c, r.x + 12.0, r.y + 8.0, net.signal, t.text, [255, 255, 255, 60]);
            c.text(r.x + 44.0, r.y + 21.0, &net.ssid, 14.0, net.active, t.text);
            let mut rx = r.right() - 12.0;
            if net.secured {
                rx -= 14.0;
                c.stroke_rrect(Rect::new(rx, r.y + 14.0, 11.0, 9.0), 2.0, 1.5, t.text_dim);
                c.stroke_rrect(Rect::new(rx + 2.0, r.y + 8.0, 7.0, 8.0), 3.0, 1.4, t.text_dim);
                rx -= 8.0;
            }
            if net.active {
                let w = c.text_width("Connected", 12.0, false);
                c.text(rx - w, r.y + 21.0, "Connected", 12.0, false, t.accent);
            }
        }
        if n == 0 {
            c.text(x, list_top + 24.0, "No networks found. Try Scan.", 13.0, false, t.text_dim);
        }
        if n > rows {
            c.text(right - 70.0, pc.y + 84.0, &format!("{} networks", n), 12.0, false, t.text_dim);
        }
        // actions for the selected network
        let ay = list_top + rows as f32 * ROW + 6.0;
        if let Some(si) = sel_idx {
            let net = s.wifi_list[si].clone();
            let needs_pw = net.secured && !net.active;
            if needs_pw {
                let f = Rect::new(x, ay, 250.0, 34.0);
                self.ui.ids.push(base + 60);
                c.fill_rrect(f, 10.0, [255, 255, 255, 30]);
                c.stroke_rrect(f.inset(0.5), 10.0, 1.0, if self.net_input { t.accent } else { [255, 255, 255, 50] });
                if self.ui.hover(f) && self.ui.clicked {
                    self.net_input = true;
                    self.ui.focus = None;
                }
                if self.net_input && is_top {
                    for ch in self.ui.typed.clone().chars().filter(|ch| !ch.is_control()) {
                        self.net_password.push(ch);
                    }
                    if self.ui.backspace {
                        self.net_password.pop();
                    }
                }
                if self.net_password.is_empty() && !self.net_input {
                    c.text(f.x + 12.0, f.y + 22.0, "Password", 14.0, false, t.text_dim);
                } else {
                    let dots = "•".repeat(self.net_password.chars().count().min(24));
                    let w = c.text(f.x + 12.0, f.y + 23.0, &dots, 14.0, false, t.text);
                    if self.net_input {
                        c.fill_rrect(Rect::new(f.x + 14.0 + w, f.y + 8.0, 2.0, 18.0), 1.0, t.accent);
                    }
                }
            }
            let bx = if needs_pw { x + 262.0 } else { x };
            let label = if net.active { "Disconnect" } else { "Connect" };
            let submit = (self.net_input && self.ui.activate && is_top) || self.ui.button(c, &t, base + 61, Rect::new(bx, ay, 110.0, 34.0), label, !net.active);
            if submit {
                if net.active {
                    self.svc(Cmd::WifiDisconnect);
                } else {
                    let pw = if needs_pw && !self.net_password.is_empty() { Some(std::mem::take(&mut self.net_password)) } else { None };
                    self.svc(Cmd::WifiConnect { ssid: net.ssid.clone(), password: pw });
                    self.net_input = false;
                }
            }
        }
        if self.ui.button(c, &t, base + 62, Rect::new(right - 90.0, ay, 90.0, 34.0), "Scan", false) {
            self.svc(Cmd::Scan);
        }
        if let Some(e) = &s.error {
            c.text(x, ay + 56.0, e, 12.0, false, t.danger);
        }
    }

    pub(super) fn settings_sound(&mut self, c: &mut Canvas, pc: Rect, base: u32) {
        let t = self.tokens.clone();
        let s = self.sys.clone();
        let x = pc.x + 24.0;
        let right = pc.right() - 24.0;
        c.text(x, pc.y + 34.0, "Sound", 20.0, true, t.text);
        let Some((v, muted)) = s.volume else {
            c.text(x, pc.y + 76.0, "No sound service found (PulseAudio / PipeWire).", 14.0, false, t.text_dim);
            return;
        };
        let shown = self.pending_volume.map(|(p, _)| p).unwrap_or(v);
        c.text(x, pc.y + 76.0, "Output volume", 15.0, false, t.text);
        c.text(x, pc.y + 94.0, &format!("{shown}%{}", if muted { " · muted" } else { "" }), 12.0, false, t.text_dim);
        let nv = self.ui.slider(c, &t, base + 41, Rect::new(right - 220.0, pc.y + 80.0, 220.0, 12.0), shown as f32, 0.0, 100.0);
        self.volume_changed(nv.round() as u8, shown);
        c.text(x, pc.y + 134.0, "Sound on", 15.0, false, t.text);
        let on = self.ui.toggle(c, &t, base + 42, Rect::new(right - 44.0, pc.y + 122.0, 44.0, 26.0), !muted);
        if on == muted {
            self.svc(Cmd::SetMute(!on));
        }
        c.text(x, pc.y + 180.0, "Output device", 15.0, true, t.text);
        for (k, sink) in s.sinks.iter().take(5).enumerate() {
            let r = Rect::new(x - 8.0, pc.y + 192.0 + k as f32 * ROW, right - x + 16.0, ROW - 4.0);
            if list_row(&mut self.ui, c, &t, base + 70 + k as u32, r, sink.default) {
                self.svc(Cmd::SetSink(sink.name.clone()));
            }
            let mut d = sink.desc.clone();
            while c.text_width(&d, 14.0, false) > r.w - 80.0 && d.pop().is_some() {}
            c.text(r.x + 14.0, r.y + 21.0, &d, 14.0, sink.default, t.text);
            if sink.default {
                let w = c.text_width("In use", 12.0, false);
                c.text(r.right() - w - 12.0, r.y + 21.0, "In use", 12.0, false, t.accent);
            }
        }
    }

    pub(super) fn settings_bluetooth(&mut self, c: &mut Canvas, pc: Rect, base: u32) {
        let t = self.tokens.clone();
        let s = self.sys.clone();
        let x = pc.x + 24.0;
        let right = pc.right() - 24.0;
        c.text(x, pc.y + 34.0, "Bluetooth", 20.0, true, t.text);
        if !s.bt_present {
            c.text(x, pc.y + 76.0, "No Bluetooth adapter found.", 14.0, false, t.text_dim);
            return;
        }
        c.text(x, pc.y + 76.0, "Bluetooth", 15.0, false, t.text);
        c.text(x, pc.y + 94.0, if s.bt_on { "On" } else { "Off" }, 12.0, false, t.text_dim);
        let v = self.ui.toggle(c, &t, base + 43, Rect::new(right - 44.0, pc.y + 70.0, 44.0, 26.0), s.bt_on);
        if v != s.bt_on {
            self.svc(Cmd::BtPower(v));
        }
        if !s.bt_on {
            return;
        }
        c.text(x, pc.y + 134.0, "Devices", 15.0, true, t.text);
        if s.bt_devs.is_empty() {
            c.text(x, pc.y + 164.0, "No known devices. Pair new devices with bluetoothctl for now.", 12.0, false, t.text_dim);
        }
        for (k, d) in s.bt_devs.iter().take(6).enumerate() {
            let d: &BtDev = d;
            let r = Rect::new(x - 8.0, pc.y + 148.0 + k as f32 * ROW, right - x + 16.0, ROW - 4.0);
            c.text(r.x + 14.0, r.y + 21.0, &d.name, 14.0, d.connected, t.text);
            c.text(r.x + 250.0, r.y + 21.0, if d.connected { "Connected" } else if d.paired { "Paired" } else { "Not paired" }, 12.0, false, if d.connected { t.accent } else { t.text_dim });
            let b = Rect::new(r.right() - 104.0, r.y + 2.0, 100.0, 30.0);
            if self.ui.button(c, &t, base + 80 + k as u32, b, if d.connected { "Disconnect" } else { "Connect" }, false) {
                self.svc(Cmd::BtConnect { addr: d.addr.clone(), connect: !d.connected });
            }
        }
        if let Some(e) = &s.error {
            c.text(x, pc.y + 148.0 + 6.0 * ROW + 6.0, e, 12.0, false, t.danger);
        }
    }

    pub(super) fn settings_power(&mut self, c: &mut Canvas, pc: Rect, base: u32) {
        let t = self.tokens.clone();
        let s = self.sys.clone();
        let x = pc.x + 24.0;
        let right = pc.right() - 24.0;
        c.text(x, pc.y + 34.0, "Power", 20.0, true, t.text);
        c.text(x, pc.y + 76.0, "Battery", 15.0, false, t.text);
        match s.battery {
            Some((p, ch)) => c.text(x, pc.y + 94.0, &format!("{p}%{}", if ch { " · charging" } else { "" }), 12.0, false, t.text_dim),
            None => c.text(x, pc.y + 94.0, "No battery (desktop computer)", 12.0, false, t.text_dim),
        };
        c.text(x, pc.y + 130.0, "Screen brightness", 15.0, false, t.text);
        match s.brightness {
            Some((cur, max)) => {
                c.text(x, pc.y + 148.0, &format!("{:.0}%", cur as f32 * 100.0 / max as f32), 12.0, false, t.text_dim);
                let nv = self.ui.slider(c, &t, base + 44, Rect::new(right - 220.0, pc.y + 134.0, 220.0, 12.0), cur as f32, 0.0, max as f32);
                if (nv - cur as f32).abs() >= 1.0 {
                    self.svc(Cmd::SetBrightness(nv.round() as u32));
                }
            }
            None => {
                c.text(x, pc.y + 148.0, "No built-in backlight. Use your monitor's own buttons.", 12.0, false, t.text_dim);
            }
        }
        c.text(x, pc.y + 196.0, "Session", 15.0, true, t.text);
        let by = pc.y + 212.0;
        if self.ui.button(c, &t, base + 90, Rect::new(x, by, 110.0, 34.0), "Lock", false) {
            self.svc(Cmd::Power(PowerAction::Lock));
        }
        self.draw_power_buttons(c, Rect::new(x + 122.0, by, 3.0 * 110.0 + 16.0, 34.0), base + 91);
        c.text(x, by + 60.0, "Sleep, Restart and Shut down ask you to click twice.", 12.0, false, t.text_dim);
        if let Some(e) = &s.error {
            c.text(x, by + 84.0, e, 12.0, false, t.danger);
        }
    }
    fn draw_power_buttons(&mut self, c: &mut Canvas, r: Rect, base: u32) {
        let t = self.tokens.clone();
        if let Some((_, t0)) = self.power_pending {
            if self.clock_ms - t0 > CONFIRM_MS {
                self.power_pending = None;
                self.power_armed = None;
            }
        }
        let items = [(PowerAction::Suspend, "Sleep"), (PowerAction::Reboot, "Restart"), (PowerAction::PowerOff, "Shut down")];
        let bw = (r.w - 16.0) / 3.0;
        for (k, (a, name)) in items.iter().enumerate() {
            let armed = self.power_armed == Some(*a);
            let label = if armed { "Sure?".to_string() } else { name.to_string() };
            if self.ui.button(c, &t, base + k as u32, Rect::new(r.x + k as f32 * (bw + 8.0), r.y, bw, r.h), &label, armed) {
                if armed {
                    self.power_armed = None;
                    self.power_pending = None;
                    self.svc(Cmd::Power(*a));
                } else {
                    self.power_armed = Some(*a);
                    self.power_pending = Some((*a, self.clock_ms));
                }
            }
        }
    }
}

pub fn clock_text() -> String {
    chrono::Local::now().format("%a %H:%M").to_string()
}

#[derive(Clone, Debug, Default)]
pub struct QsLayout {
    pub wifi: Option<Rect>,
    pub wifi_row: Option<Rect>,
    pub bt: Option<Rect>,
    pub bt_row: Option<Rect>,
    pub vol_mute: Option<Rect>,
    pub vol_slider: Option<Rect>,
    pub bright: Option<Rect>,
    pub dnd: Rect,
    pub settings: Rect,
    pub lock: Rect,
    pub power: Rect,
    pub power_items: [Rect; 3],
    vol_y: f32,
    bright_y: f32,
    dnd_y: f32,
    info_y: f32,
}

/// Network page geometry (shared by drawing and tests). `pc` is the page rect.
pub fn net_toggle(pc: Rect) -> Rect {
    Rect::new(pc.right() - 24.0 - 44.0, pc.y + 60.0, 44.0, 26.0)
}
pub fn net_row(pc: Rect, k: usize) -> Rect {
    Rect::new(pc.x + 16.0, pc.y + 104.0 + k as f32 * ROW, pc.w - 32.0 + 16.0 - 16.0, ROW - 4.0)
}
pub const NET_ROWS: usize = 5;
pub fn net_actions_y(pc: Rect) -> f32 {
    pc.y + 104.0 + NET_ROWS as f32 * ROW + 6.0
}
pub fn net_password_field(pc: Rect) -> Rect {
    Rect::new(pc.x + 24.0, net_actions_y(pc), 250.0, 34.0)
}
pub fn net_connect_button(pc: Rect, needs_password: bool) -> Rect {
    Rect::new(if needs_password { pc.x + 24.0 + 262.0 } else { pc.x + 24.0 }, net_actions_y(pc), 110.0, 34.0)
}
pub fn net_scan_button(pc: Rect) -> Rect {
    Rect::new(pc.right() - 24.0 - 90.0, net_actions_y(pc), 90.0, 34.0)
}
pub fn sound_slider(pc: Rect) -> Rect {
    Rect::new(pc.right() - 24.0 - 220.0, pc.y + 80.0, 220.0, 12.0)
}
pub fn sound_sink_row(pc: Rect, k: usize) -> Rect {
    Rect::new(pc.x + 16.0, pc.y + 192.0 + k as f32 * ROW, pc.w - 32.0, ROW - 4.0)
}
pub fn bt_toggle(pc: Rect) -> Rect {
    Rect::new(pc.right() - 24.0 - 44.0, pc.y + 70.0, 44.0, 26.0)
}
pub fn bt_connect_button(pc: Rect, k: usize) -> Rect {
    let r = Rect::new(pc.x + 16.0, pc.y + 148.0 + k as f32 * ROW, pc.w - 32.0, ROW - 4.0);
    Rect::new(r.right() - 104.0, r.y + 2.0, 100.0, 30.0)
}
pub fn power_buttons(pc: Rect) -> [Rect; 4] {
    let by = pc.y + 212.0;
    let x = pc.x + 24.0;
    let bw = (3.0 * 110.0 + 16.0 - 16.0) / 3.0;
    [Rect::new(x, by, 110.0, 34.0), Rect::new(x + 122.0, by, bw, 34.0), Rect::new(x + 122.0 + (bw + 8.0), by, bw, 34.0), Rect::new(x + 122.0 + 2.0 * (bw + 8.0), by, bw, 34.0)]
}
