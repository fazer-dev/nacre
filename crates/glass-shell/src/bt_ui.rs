//! Bluetooth in the shell: the taskbar icon and its pop-up, pairing questions, and the parts of the Settings page that
//! need BlueZ itself (finding new devices, visibility). A child module of `desktop`.
use super::*;
use glass_ui::edit::Key;
use glass_ui::caret::Style;
use crate::bluez::{Adapter, Answer, Bluetooth, Cmd as Bt, Device, Prompt, Question};
use super::settings_ui::row_h;
use crate::services::{BtDev, Cmd};
use std::collections::HashMap;

/// Space the icon takes in the status area.
pub(super) const BT_CELL: f32 = 26.0;
const POPUP_W: f32 = 330.0;
const POPUP_ROW: f32 = 48.0;
const POPUP_DEVICES: usize = 6;

#[derive(Default)]
pub struct BtUi {
    /// A snapshot of BlueZ (empty when the desktop is not connected to it).
    pub adapters: Vec<Adapter>,
    pub devices: Vec<Device>,
    pub busy: HashMap<String, &'static str>,
    pub error: Option<String>,
    pub prompts: Vec<Prompt>,
    pub popup: bool,
    /// Looking for new devices (the Settings page is showing them).
    pub adding: bool,
    /// What is typed into a PIN or passkey question.
    pub input: String,
    received_seen: usize,
    /// Buttons drawn last frame, by name.
    rects: Vec<(String, Rect)>,
}

/// The Bluetooth sign, centred at (x, y).
pub(super) fn glyph(c: &mut Canvas, x: f32, y: f32, col: [u8; 4]) {
    c.polyline(&[(x - 4.5, y - 4.0), (x + 4.5, y + 4.0), (x, y + 8.0), (x, y - 8.0), (x + 4.5, y - 4.0), (x - 4.5, y + 4.0)], 1.6, col);
}

impl Desktop {
    pub fn attach_bluetooth(&mut self, b: Bluetooth) {
        self.bt = Some(b);
    }
    /// News from BlueZ. Returns true when something visible changed.
    pub(super) fn poll_bluetooth(&mut self) -> bool {
        // searching ends when its page is no longer looked at
        if self.bt_ui.adding && !self.windows.iter().any(|w| w.app == AppKind::Settings && !w.closing && !w.minimized && w.page == P_BLUETOOTH) {
            self.bt_ui.adding = false;
            self.bt_send(Bt::Discover(false));
        }
        let Some(b) = self.bt.as_mut() else { return false };
        if !b.changed() {
            self.apply_bluetooth();
            return false;
        }
        let mut news = vec![];
        {
            let s = b.state.lock().unwrap_or_else(|e| e.into_inner());
            let ui = &mut self.bt_ui;
            if ui.prompts.first().map(|p| p.id) != s.prompts.first().map(|p| p.id) {
                ui.input.clear();
            }
            (ui.adapters, ui.devices, ui.busy, ui.error, ui.prompts) = (s.adapters.clone(), s.devices.clone(), s.busy.clone(), s.error.clone(), s.prompts.clone());
            news.extend(s.received.iter().skip(ui.received_seen).cloned());
            ui.received_seen = s.received.len();
        }
        for p in news {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.notify("File received over Bluetooth", &format!("{name} is in {}", p.parent().map(|d| d.display().to_string()).unwrap_or_default()));
        }
        if !self.bt_ui.prompts.is_empty() {
            // a question takes the screen
            self.launcher_open = false;
            self.qs_open = false;
            self.calendar_open = false;
            self.power_open = false;
            self.bt_ui.popup = false;
            self.close_tray_popups();
            self.ctx = None;
            self.drag = None;
        }
        self.apply_bluetooth();
        true
    }
    /// BlueZ's answer wins over what the polling service read.
    pub(super) fn apply_bluetooth(&mut self) {
        if self.bt.is_none() {
            return;
        }
        self.sys.bt_present = !self.bt_ui.adapters.is_empty();
        self.sys.bt_on = self.bt_ui.adapters.iter().any(|a| a.powered);
        self.sys.bt_devs = self.bt_ui.devices.iter().filter(|d| d.paired).map(|d| BtDev { addr: d.address.clone(), name: d.name.clone(), paired: true, connected: d.connected, trusted: d.trusted, icon: d.icon.clone(), battery: d.battery }).collect();
    }
    fn bt_send(&self, c: Bt) {
        if let Some(b) = &self.bt {
            b.send(c);
        }
    }
    fn bt_path(&self, addr: &str) -> Option<String> {
        self.bt_ui.devices.iter().find(|d| d.address == addr).map(|d| d.path.clone())
    }
    /// A Bluetooth request: to BlueZ when connected to it, else to the command-line service.
    pub(super) fn bt_request(&mut self, c: Cmd) {
        if self.bt.is_none() {
            return self.svc(c);
        }
        let out = match c {
            Cmd::BtPower(on) => Some(Bt::Power(on)),
            Cmd::BtConnect { addr, connect } => self.bt_path(&addr).map(|p| Bt::Connect(p, connect)),
            Cmd::BtTrust { addr, trust } => self.bt_path(&addr).map(|p| Bt::Trust(p, trust)),
            Cmd::BtForget { addr } => self.bt_path(&addr).map(Bt::Remove),
            other => return self.svc(other),
        };
        if let Some(o) = out {
            self.bt_send(o);
        }
    }
    fn bt_busy_for(&self, addr: &str) -> Option<&'static str> {
        self.bt_path(addr).and_then(|p| self.bt_ui.busy.get(&p).copied())
    }
    /// The label of a device's connect button.
    pub(super) fn bt_button_label(&self, d: &BtDev) -> &'static str {
        self.bt_busy_for(&d.addr).unwrap_or(if d.connected { "Disconnect" } else { "Connect" })
    }

    // ------------------------------------------------------------------ the taskbar icon and pop-up
    /// Space the icon needs along the bar.
    pub(super) fn bt_len(&self) -> f32 {
        if self.sys.bt_present && !self.kiosk && self.settings.bar_status { BT_CELL + 8.0 } else { 0.0 }
    }
    pub fn bt_icon_rect(&self) -> Rect {
        if self.bt_len() == 0.0 {
            return Rect::new(-100.0, -100.0, 0.0, 0.0);
        }
        let tr = self.tray_rect();
        let lead = self.tray_icons_len();
        if !self.has_panel() && self.bar_vertical() {
            Rect::new(tr.x + (tr.w - BT_CELL) / 2.0, tr.y + lead + 4.0, BT_CELL, BT_CELL)
        } else {
            Rect::new(tr.x + lead + 6.0, tr.y + (tr.h - BT_CELL) / 2.0, BT_CELL, BT_CELL)
        }
    }
    pub(super) fn draw_bt_icon(&mut self, c: &mut Canvas) {
        let r = self.bt_icon_rect();
        if r.w == 0.0 {
            return;
        }
        let t = self.tokens.clone();
        if self.bt_ui.popup || r.contains(self.ui.mx, self.ui.my) {
            c.fill_rrect(r, 7.0, t.wash(if self.bt_ui.popup { 52 } else { 30 }));
        }
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        glyph(c, cx, cy, if self.sys.bt_on { t.text } else { t.wash(100) });
        if !self.sys.bt_on {
            c.line(cx - 8.0, cy - 8.0, cx + 8.0, cy + 8.0, 1.6, t.wash(150));
        } else if self.sys.bt_devs.iter().any(|d| d.connected) {
            c.fill_circle(cx + 8.0, cy + 6.0, 3.0, t.accent);
        }
    }
    fn bt_popup_devices(&self) -> Vec<BtDev> {
        if !self.sys.bt_on {
            return vec![];
        }
        let mut v: Vec<BtDev> = self.sys.bt_devs.iter().filter(|d| d.paired).cloned().collect();
        v.sort_by_key(|d| !d.connected);
        v.truncate(POPUP_DEVICES);
        v
    }
    pub fn bt_popup_rect(&self) -> Rect {
        let n = self.bt_popup_devices().len();
        let h = 62.0 + if self.sys.bt_on { n.max(1) as f32 * POPUP_ROW + 54.0 } else { 40.0 };
        self.qs_anchor(POPUP_W, h)
    }
    pub fn bt_rect(&self, label: &str) -> Option<Rect> {
        self.bt_ui.rects.iter().find(|(l, _)| l == label).map(|(_, r)| *r)
    }
    fn bt_reg(&mut self, label: &str, r: Rect) {
        self.bt_ui.rects.retain(|(l, _)| l != label);
        self.bt_ui.rects.push((label.to_string(), r));
    }
    /// A press while the pop-up matters: on the icon (open/close) or outside it (close). True when used up.
    pub(super) fn bt_click(&mut self) -> bool {
        let (mx, my) = (self.ui.mx, self.ui.my);
        if self.bt_icon_rect().contains(mx, my) && self.bar_contains(mx, my) {
            let open = !self.bt_ui.popup;
            self.close_tray_popups();
            self.qs_open = false;
            self.calendar_open = false;
            self.power_open = false;
            self.launcher_open = false;
            self.ctx = None;
            self.bt_ui.popup = open;
            return true;
        }
        if self.bt_ui.popup && !self.bt_popup_rect().contains(mx, my) {
            self.bt_ui.popup = false;
            return true;
        }
        false
    }
    pub(super) fn draw_bt_popup(&mut self, c: &mut Canvas) {
        if self.bt_ui.popup && (self.qs_open || self.power_open || self.calendar_open || self.launcher_open || !self.sys.bt_present || self.tray_popup_open()) {
            self.bt_ui.popup = false;
        }
        if !self.bt_ui.popup {
            return;
        }
        let t = self.tokens.clone();
        let r = self.bt_popup_rect();
        let devices = self.bt_popup_devices();
        c.begin_layer(Rect::new(r.x - 24.0, r.y - 24.0, r.w + 48.0, r.h + 48.0), 1.0);
        c.soft_shadow(r, 20.0, 22.0, 0.7);
        c.glass(r, t.rad(20.0), &t);
        glyph(c, r.x + 28.0, r.y + 32.0, t.text);
        c.text(r.x + 46.0, r.y + 38.0, "Bluetooth", 17.0, true, t.text);
        let tg = Rect::new(r.right() - 18.0 - 44.0, r.y + 19.0, 44.0, 26.0);
        self.bt_reg("popup power", tg);
        let on = self.sys.bt_on;
        let v = self.ui.toggle(c, &t, 9800, tg, on);
        if v != on {
            self.bt_request(Cmd::BtPower(v));
        }
        let mut y = r.y + 62.0;
        if !on {
            c.text(r.x + 20.0, y + 16.0, "Off", 13.0, false, t.text_dim);
        } else {
            if devices.is_empty() {
                c.text(r.x + 20.0, y + 28.0, "No paired devices", 13.0, false, t.text_dim);
                y += POPUP_ROW;
            }
            for (k, d) in devices.iter().enumerate() {
                let name = c.ellipsize(&d.name, 14.0, d.connected, r.w - 160.0);
                c.text(r.x + 20.0, y + 21.0, &name, 14.0, d.connected, t.text);
                let mut sub = if d.connected { "Connected".to_string() } else { d.kind().to_string() };
                if let Some(b) = d.battery.filter(|_| d.connected) {
                    sub.push_str(&format!(" · battery {b}%"));
                }
                c.text(r.x + 20.0, y + 38.0, &sub, 11.5, false, t.text_dim);
                let label = self.bt_button_label(d);
                let b = Rect::new(r.right() - 18.0 - 112.0, y + 9.0, 112.0, 30.0);
                self.bt_reg(&format!("popup:{}", d.name), b);
                if self.ui.button(c, &t, 9810 + k as u32, b, label, false) && self.bt_busy_for(&d.addr).is_none() {
                    self.bt_request(Cmd::BtConnect { addr: d.addr.clone(), connect: !d.connected });
                }
                y += POPUP_ROW;
            }
            let add = Rect::new(r.x + 18.0, y + 10.0, (r.w - 46.0) / 2.0, 32.0);
            let settings = Rect::new(add.right() + 10.0, add.y, add.w, add.h);
            self.bt_reg("popup add", add);
            self.bt_reg("popup settings", settings);
            if self.ui.button(c, &t, 9801, add, "Add a device", true) {
                self.bt_ui.popup = false;
                self.open_settings_page(P_BLUETOOTH);
                self.bt_search(true);
            }
            if self.ui.button(c, &t, 9802, settings, "Settings", false) {
                self.bt_ui.popup = false;
                self.open_settings_page(P_BLUETOOTH);
            }
        }
        c.end_layer();
    }

    // ------------------------------------------------------------------ the Settings page
    pub fn bt_search(&mut self, on: bool) {
        if self.bt.is_some() {
            self.bt_ui.adding = on;
            self.bt_send(Bt::Discover(on));
        }
    }
    /// Visibility and adding devices (with BlueZ), above the list of known devices.
    pub(super) fn bluetooth_discovery_section(&mut self, c: &mut Canvas) {
        if self.bt.is_none() {
            return;
        }
        let adapter = self.bt_ui.adapters.iter().find(|a| a.powered).cloned().unwrap_or_default();
        self.card(c, 2.0 * row_h());
        let sub = if adapter.discoverable { format!("Other devices see this computer as “{}”", adapter.name) } else { "Hidden from other devices".to_string() };
        let v = self.row_toggle(c, "Visible to other devices", &sub, adapter.discoverable);
        if v != adapter.discoverable {
            self.bt_send(Bt::Discoverable(v));
        }
        let adding = self.bt_ui.adding;
        if self.row_button(c, "Add a device", if adding { "Searching… put the device in pairing mode" } else { "Headphones, controllers, keyboards, phones" }, if adding { "Stop" } else { "Search" }, !adding) {
            self.bt_search(!adding);
        }
        if !adding {
            return;
        }
        // new devices, those with names first (nameless ones are mostly beacons)
        let found: Vec<Device> = self.bt_ui.devices.iter().filter(|d| !d.paired && d.named && !d.blocked).take(20).cloned().collect();
        self.caption(c, "Available devices");
        self.card(c, found.len().max(1) as f32 * row_h());
        if found.is_empty() {
            self.row_info(c, "Nothing yet", "Devices appear here as they are found");
        }
        for d in found {
            let kind = BtDev { addr: String::new(), name: String::new(), paired: false, connected: false, trusted: false, icon: d.icon.clone(), battery: None }.kind();
            let signal = match d.rssi {
                Some(r) if r > -60 => " · very close",
                Some(r) if r > -75 => " · nearby",
                Some(_) => " · weak signal",
                None => "",
            };
            let busy = self.bt_ui.busy.get(&d.path).copied();
            if self.row_button(c, &d.name, &format!("{kind}{signal} · {}", d.address), if busy.is_some() { "Cancel" } else { "Pair" }, busy.is_none()) {
                self.bt_send(if busy.is_some() { Bt::CancelPair(d.path.clone()) } else { Bt::Pair(d.path.clone()) });
            }
        }
    }
    pub(super) fn bt_error(&self) -> Option<String> {
        self.bt_ui.error.clone()
    }
    /// "Send files" for a device that accepts them (shown in its details).
    pub(super) fn bluetooth_device_extras(&mut self, c: &mut Canvas, d: &BtDev) -> bool {
        if !self.bt_ui.devices.iter().any(|x| x.address == d.addr && x.receives_files) {
            return false;
        }
        if self.row_button(c, "Send files", "In Files, right-click a file and choose Send with Bluetooth", "Open Files", false) {
            self.events.push(ShellEvent::Launch { argv: vec!["glass-files".into()] });
        }
        true
    }
    pub(super) fn bluetooth_detail_rows(&self, d: &BtDev) -> usize {
        4 + usize::from(self.bt_ui.devices.iter().any(|x| x.address == d.addr && x.receives_files))
    }

    // ------------------------------------------------------------------ questions
    pub fn bt_prompt(&self) -> Option<&Prompt> {
        self.bt_ui.prompts.first()
    }
    pub fn bt_answer(&mut self, answer: Answer) {
        if self.bt_ui.prompts.is_empty() {
            return;
        }
        let p = self.bt_ui.prompts.remove(0);
        // closing a "type this code" notice with No also gives up pairing
        if matches!(p.question, Question::Show { .. }) && answer == Answer::No {
            if let Some(path) = self.bt_ui.devices.iter().find(|d| d.name == p.device).map(|d| d.path.clone()) {
                self.bt_send(Bt::CancelPair(path));
            }
        }
        self.bt_send(Bt::Answer(p.id, answer));
        self.bt_ui.input.clear();
    }
    pub(super) fn bt_key_text(&mut self, s: &str) {
        let Some(q) = self.bt_ui.prompts.first().map(|p| p.question.clone()) else { return };
        let (max, typed): (usize, String) = match q {
            Question::Pin => (16, s.chars().filter(char::is_ascii_alphanumeric).collect()),
            Question::Passkey => (6, s.chars().filter(char::is_ascii_digit).collect()),
            _ => return,
        };
        let mut input = std::mem::take(&mut self.bt_ui.input);
        self.caret("bluetooth code").insert(&mut input, &typed, max);
        self.bt_ui.input = input;
    }
    pub(super) fn bt_key_backspace(&mut self) {
        self.bt_edit(Key::Backspace, Default::default());
    }
    pub(super) fn bt_edit(&mut self, key: Key, m: glass_ui::edit::Mods) {
        let Some(q) = self.bt_ui.prompts.first().map(|p| p.question.clone()) else { return };
        if !matches!(q, Question::Pin | Question::Passkey) {
            return;
        }
        let mut input = std::mem::take(&mut self.bt_ui.input);
        let o = self.caret("bluetooth code").key(&mut input, key, m, 16, false);
        self.bt_ui.input = input;
        self.clipboard_of(o);
    }
    pub(super) fn bt_key_enter(&mut self) {
        match self.bt_ui.prompts.first().map(|p| p.question.clone()) {
            Some(Question::Pin | Question::Passkey) if !self.bt_ui.input.is_empty() => {
                let t = self.bt_ui.input.clone();
                self.bt_answer(Answer::Text(t));
            }
            // a number to compare may be confirmed from the keyboard; letting something in is a deliberate click
            Some(Question::Confirm { .. }) => self.bt_answer(Answer::Yes),
            Some(Question::Show { .. }) => self.bt_answer(Answer::Yes),
            _ => {}
        }
    }
    pub(super) fn draw_bt_prompt(&mut self, c: &mut Canvas) {
        let Some(p) = self.bt_ui.prompts.first().cloned() else { return };
        let t = self.tokens.clone();
        let screen = self.primary();
        c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), 1.0);
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 120]);
        let (w, h) = (440.0, 250.0);
        let r = Rect::new(screen.x + (screen.w - w) / 2.0, screen.y + (screen.h - h) / 2.0 - 30.0, w, h);
        c.soft_shadow(r, 22.0, 26.0, 0.8);
        c.glass(r, t.rad(22.0), &t);
        c.fill_circle(r.x + 40.0, r.y + 44.0, 20.0, t.accent);
        glyph(c, r.x + 40.0, r.y + 44.0, [255, 255, 255, 255]);
        let name = &p.device;
        // (title, explanation, big code, input shown, yes label, no label)
        let (title, text, code, input, yes, no): (String, String, Option<String>, bool, &str, &str) = match &p.question {
            Question::Confirm { passkey } => (format!("Pair with {name}?"), "Check that the device shows this number.".into(), Some(format!("{passkey:06}")), false, "It matches", "Cancel"),
            Question::Pin => (format!("PIN for {name}"), "Type the device's PIN (often 0000 or 1234).".into(), None, true, "Pair", "Cancel"),
            Question::Passkey => (format!("Number from {name}"), "Type the number the device is showing.".into(), None, true, "Pair", "Cancel"),
            Question::Show { code, typed } => (format!("Type this on {name}"), format!("Then press Enter on the device. {typed} of {} typed.", code.len()), Some(code.clone()), false, "Hide", "Cancel pairing"),
            Question::Allow { service: None } => (format!("Allow {name}?"), "It wants to pair with this computer. Only allow devices you know.".into(), None, false, "Allow", "Refuse"),
            Question::Allow { service: Some(s) } => (format!("Allow {name}?"), format!("It wants to use {s}. Only allow devices you know."), None, false, "Allow", "Refuse"),
            Question::Receive { file, size } => ("Receive a file?".into(), format!("{name} is sending “{file}” ({}). It will be saved in Downloads.", size_words(*size)), None, false, "Accept", "Refuse"),
        };
        let title = c.ellipsize(&title, 18.0, true, w - 100.0);
        c.text(r.x + 72.0, r.y + 50.0, &title, 18.0, true, t.text);
        // up to two lines of explanation
        let mut lines = vec![String::new()];
        for word in text.split_whitespace() {
            let next = if lines.last().unwrap().is_empty() { word.to_string() } else { format!("{} {word}", lines.last().unwrap()) };
            if c.text_width(&next, 13.5, false) > w - 64.0 && !lines.last().unwrap().is_empty() {
                lines.push(word.to_string());
            } else {
                *lines.last_mut().unwrap() = next;
            }
        }
        for (k, l) in lines.iter().take(3).enumerate() {
            c.text(r.x + 32.0, r.y + 88.0 + k as f32 * 19.0, l, 13.5, false, t.text_dim);
        }
        if let Some(code) = code {
            let cw = c.text_width(&code, 34.0, true);
            c.text(r.x + (w - cw) / 2.0, r.y + 166.0, &code, 34.0, true, t.text);
        }
        if input {
            let bx = Rect::new(r.x + 32.0, r.y + 128.0, w - 64.0, 42.0);
            c.fill_rrect(bx, 21.0, if t.opaque { t.opaque_field } else { t.wash(22) });
            c.stroke_rrect(bx.inset(0.5), 21.0, 1.5, t.accent);
            let mut input = std::mem::take(&mut self.bt_ui.input);
            // its typing arrives through `bt_key_text`
            self.line_box(c, "bluetooth code", bx, Rect::new(bx.x + 20.0, bx.y, bx.w - 40.0, bx.h), &mut input, true, 16, Style::new(&t, 18.0, ""));
            self.bt_ui.input = input;
        }
        let ok = Rect::new(r.right() - 32.0 - 130.0, r.bottom() - 56.0, 130.0, 38.0);
        let cancel = Rect::new(ok.x - 12.0 - 130.0, ok.y, 130.0, 38.0);
        self.bt_reg("prompt yes", ok);
        self.bt_reg("prompt no", cancel);
        // unexpected requests are not answered by a stray click on a highlighted button
        let primary = !matches!(p.question, Question::Allow { .. } | Question::Receive { .. });
        if self.ui.button(c, &t, 9850, cancel, no, false) {
            self.bt_answer(Answer::No);
        } else if self.ui.button(c, &t, 9851, ok, yes, primary) {
            match p.question {
                Question::Pin | Question::Passkey => self.bt_key_enter(),
                _ => self.bt_answer(Answer::Yes),
            }
        }
        c.end_layer();
    }
}

fn size_words(n: u64) -> String {
    match n {
        0 => "size not given".into(),
        n if n < 1000 => format!("{n} B"),
        n if n < 1_000_000 => format!("{:.1} KB", n as f64 / 1e3),
        n if n < 1_000_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        n => format!("{:.1} GB", n as f64 / 1e9),
    }
}
