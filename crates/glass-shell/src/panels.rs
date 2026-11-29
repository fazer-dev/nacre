//! System panels: top-bar status cluster, Quick Settings, and the Network / Sound / Bluetooth / Power settings pages.
//! A child module of `desktop` so it can use the desktop's private state.
use super::*;
use crate::services::{Cmd, PowerAction};

/// How long a first click on a power action waits for its confirming second click.
const CONFIRM_MS: f32 = 5000.0;

impl Desktop {
    // ------------------------------------------------------------------ plumbing
    pub fn attach_services(&mut self, s: crate::services::Services) {
        self.services = Some(s);
    }
    pub(super) fn svc(&self, c: Cmd) {
        if let Some(s) = &self.services {
            s.send(c);
        }
    }
    /// Pull the latest service snapshot and the clock. Returns true when something visible changed
    /// (so a compositor that skips idle frames knows to redraw).
    pub fn poll_services(&mut self) -> bool {
        let mut changed = self.poll_notifyd();
        changed |= self.poll_tray();
        changed |= self.poll_polkit();
        changed |= self.poll_screencast();
        changed |= self.poll_tasks();
        changed |= self.poll_browse();
        // an idle desktop is not redrawn; once a second it is, for clocks, widgets and timers (the idle lock)
        if self.heartbeat.elapsed().as_millis() >= 1000 {
            self.heartbeat = std::time::Instant::now();
            changed = true;
        }
        if let Some(s) = &self.services {
            let st = s.state();
            if st != self.sys {
                self.sys = st;
                changed = true;
            }
        }
        changed |= self.poll_bluetooth();
        changed |= self.poll_media();
        let (t, d) = crate::desktop::clock_strings(self.settings.clock_24h, self.settings.clock_show_date);
        let clock = format!("{t} {d}");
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
        self.qs_audio = false;
        self.calendar_open = false;
        self.power_open = false;
        self.launcher_open = false;
        self.power_pending = None;
    }
    fn qs_base_h(&self) -> f32 {
        let rows = [self.sys.wifi_present, self.sys.bt_present].iter().filter(|b| **b).count() as f32 * 54.0
            + [self.sys.volume.is_some(), self.sys.brightness.is_some()].iter().filter(|b| **b).count() as f32 * 58.0
            + if self.sys.battery.is_some() { 24.0 } else { 0.0 };
        18.0 + rows + 80.0 + 24.0 + 70.0
    }
    pub fn qs_rect(&self) -> Rect {
        // the power menu overlays the info area above the buttons; the panel never changes size
        self.qs_anchor(350.0, self.qs_base_h())
    }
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
            if !self.sys.sinks.is_empty() || !self.sys.sources.is_empty() {
                l.vol_more = Some(Rect::new(right - 44.0 - 96.0, y - 3.0, 86.0, 28.0));
            }
            l.vol_slider = Some(Rect::new(x + 8.0, y + 34.0, r.w - 56.0, 10.0));
            l.vol_y = y;
            y += 58.0;
        }
        if self.sys.brightness.is_some() {
            l.bright = Some(Rect::new(x + 8.0, y + 34.0, r.w - 56.0, 10.0));
            l.bright_y = y;
            y += 58.0;
        }
        l.dark = Rect::new(right - 44.0, y, 44.0, 26.0);
        l.dark_y = y;
        y += 40.0;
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
            l.power_items[k] = Rect::new(x + k as f32 * (pw + 8.0), by - 46.0, pw, 38.0);
        }
        l
    }

    pub(super) fn draw_quick_settings(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let r = self.qs_rect();
        c.soft_shadow(r, 20.0, 22.0, 0.7);
        c.glass(r, t.rad(20.0), &t);
        self.ui.ids.clear();
        if self.qs_audio {
            return self.draw_audio_view(c);
        }
        let l = self.qs_layout();
        let x = r.x + 20.0;
        let s = self.sys.clone();
        if let (Some(tg), Some(row)) = (l.wifi, l.wifi_row) {
            if self.ui.hover(row) && self.ui.clicked && !tg.contains(self.ui.mx, self.ui.my) {
                self.open_settings_page(P_NETWORK);
                return;
            }
            c.text(x, tg.y + 11.0, "Wi-Fi", 15.0, true, t.text);
            c.text(x, tg.y + 30.0, &s.busy.clone().unwrap_or_else(|| s.wifi_status()), 12.0, false, t.text_dim);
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
                self.bt_request(Cmd::BtPower(v));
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
            if let Some(more) = l.vol_more {
                if self.ui.button(c, &t, 9013, more, "Devices ›", false) {
                    self.qs_audio = true;
                    return;
                }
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
        c.text(x, l.dark_y + 18.0, "Dark mode", 15.0, true, t.text);
        let dk = self.ui.toggle(c, &t, 9007, l.dark, self.tokens.dark);
        if dk != self.tokens.dark {
            self.settings.theme = if dk { 1 } else { 0 };
            self.settings_dirty = true;
        }
        c.text(x, l.dnd_y + 18.0, "Do not disturb", 15.0, true, t.text);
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
            self.qs_open = false;
            self.lock_now();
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
                    self.run_power(*a);
                } else {
                    self.power_armed = Some(*a);
                    self.power_pending = Some((*a, self.clock_ms));
                }
            }
        }
    }

    pub(super) fn volume_changed(&mut self, new: u8, shown: u8) {
        if new != shown {
            self.pending_volume = Some((new, self.clock_ms));
            if self.clock_ms - self.last_vol_sent > 80.0 || new == 0 || new == 100 {
                self.last_vol_sent = self.clock_ms;
                self.svc(Cmd::SetVolume(new));
            }
        }
    }
    /// Make sure where a volume slider ended up was sent, also when what held it has closed since; then let the real
    /// state take over.
    pub(super) fn settle_volume(&mut self) {
        if let Some((p, t0)) = self.pending_volume {
            if self.clock_ms - t0 > 250.0 {
                self.svc(Cmd::SetVolume(p));
                self.pending_volume = None;
            }
        }
    }

    // ------------------------------------------------------------------ Settings pages
}

#[derive(Clone, Debug, Default)]
pub struct QsLayout {
    pub wifi: Option<Rect>,
    pub wifi_row: Option<Rect>,
    pub bt: Option<Rect>,
    pub bt_row: Option<Rect>,
    pub vol_mute: Option<Rect>,
    pub vol_slider: Option<Rect>,
    /// Opens the choice of output and microphone.
    pub vol_more: Option<Rect>,
    pub bright: Option<Rect>,
    pub dnd: Rect,
    pub dark: Rect,
    pub settings: Rect,
    pub lock: Rect,
    pub power: Rect,
    pub power_items: [Rect; 3],
    vol_y: f32,
    bright_y: f32,
    dnd_y: f32,
    dark_y: f32,
    info_y: f32,
}
