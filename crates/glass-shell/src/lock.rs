//! The lock screen: while locked, nothing but the wallpaper, a clock and a password box is drawn, no window or panel
//! reacts to input, and the compositor keeps keyboard and pointer away from every client. The password is checked by PAM
//! (see glass-auth) on a worker thread. Locking can be started by Super+L, the Lock button in Quick Settings, or the idle timer.
use super::*;
use glass_ui::caret::Style;
use crate::services::Cmd;
use chrono::Local;
use glass_auth::accounts::Account;
use glass_auth::pam::{AuthError, Authenticator, Pam};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// Wrong-password pause before another attempt is accepted.
const RETRY_MS: f32 = 1200.0;
pub const MAX_PASSWORD_CHARS: usize = 256;

pub struct LockState {
    pw: String,
    /// What to tell the user under the box.
    pub msg: Option<(String, bool)>,
    rx: Option<Receiver<Result<(), AuthError>>>,
    pub fails: u32,
    wait_ms: f32,
    shake: f32,
    pub user: Option<Account>,
    pub auth: Arc<dyn Authenticator>,
    pub since_ms: f32,
    /// Restart / Shut Down asked once: (which, ms since).
    pub power_armed: Option<(u8, f32)>,
}
impl LockState {
    pub fn new() -> LockState {
        LockState { pw: String::new(), msg: None, rx: None, fails: 0, wait_ms: 0.0, shake: 0.0, user: None, auth: Arc::new(Pam), since_ms: 0.0, power_armed: None }
    }
    pub fn typed_len(&self) -> usize {
        self.pw.chars().count()
    }
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
    /// Overwrite and drop the typed password.
    fn wipe(&mut self) {
        // SAFETY: only writes zero bytes (valid UTF-8) over the string's own buffer
        unsafe {
            for b in self.pw.as_bytes_mut() {
                std::ptr::write_volatile(b, 0);
            }
        }
        self.pw.clear();
    }
}

impl Desktop {
    /// Leave the locked state without a password (tests only).
    #[doc(hidden)]
    pub fn unlock_for_test(&mut self) {
        self.locked = false;
        self.lock.wipe();
        self.lock.msg = None;
        self.lock.power_armed = None;
    }
    /// Is there anyone to check a password for? (Locking without a way to unlock would lock you out.)
    pub fn can_lock(&self) -> bool {
        self.lock.user.is_some() || glass_auth::accounts::current().is_some()
    }
    pub fn lock_now(&mut self) {
        if self.locked {
            return;
        }
        if self.lock.user.is_none() {
            self.lock.user = glass_auth::accounts::current();
        }
        if self.lock.user.is_none() {
            self.notify("Cannot lock the screen", "The current user account could not be found, so there would be no way to unlock.");
            return;
        }
        self.locked = true;
        self.lock.wipe();
        self.lock.msg = None;
        self.lock.fails = 0;
        self.lock.wait_ms = 0.0;
        self.lock.since_ms = 0.0;
        // nothing of the session stays interactive
        self.launcher_open = false;
        self.qs_open = false;
        self.calendar_open = false;
        self.power_open = false;
        self.overview = false;
        self.widgets.edit = false;
        self.ctx = None;
        self.drag = None;
        self.switcher = None;
        self.dock_focus = None;
        self.snap_preview = None;
        self.snap_win = None;
        self.tip = (None, 0.0);
        self.ui.focus = None;
        self.ui.typed.clear();
    }
    /// Sleep / restart / shut down; the screen is locked first when going to sleep (if that option is on).
    pub fn run_power(&mut self, a: crate::services::PowerAction) {
        use crate::services::PowerAction;
        if matches!(a, PowerAction::Suspend | PowerAction::Hibernate) && self.settings.lock_before_suspend {
            self.lock_now();
        }
        self.svc(Cmd::Power(a));
    }
    /// Any key, click or movement: the idle timer starts over.
    pub fn note_activity(&mut self) {
        self.wake();
        // "require password after N seconds": inside that window any key or click unlocks (never in the first moments,
        // so the keys that started the lock do not undo it)
        let grace = self.settings.lock_grace_s as f32 * 1000.0;
        if self.locked && grace > 0.0 && self.lock.since_ms > 500.0 && self.lock.since_ms < grace {
            self.locked = false;
            self.lock.wipe();
            self.lock.msg = None;
        }
    }
    /// Lock after the configured idle time, unless something (a video, a game) asked for the screen to stay on.
    pub(super) fn idle_lock(&mut self, dt_ms: f32, fullscreen: bool) {
        let moved = (self.ui.mx, self.ui.my) != self.idle_ptr;
        self.idle_ptr = (self.ui.mx, self.ui.my);
        if moved || self.ui.clicked || self.ui.down || !self.ui.typed.is_empty() || self.ui.activate || self.ui.tab {
            self.wake();
        } else {
            // real time between frames counts (an idle desktop draws only once a second)
            self.idle_ms += dt_ms.max(self.idle_tick.elapsed().as_secs_f32() * 1000.0);
        }
        self.idle_tick = std::time::Instant::now();
        let mins = self.settings.autolock_min;
        if mins > 0 && !self.locked && !self.idle_inhibit && !fullscreen && self.idle_ms >= mins as f32 * 60_000.0 {
            self.lock_now();
        }
    }

    /// Type into the password box as the keyboard would (for tests of other crates).
    #[doc(hidden)]
    pub fn lock_key_text_for_test(&mut self, s: &str) {
        self.lock_key_text(s);
    }
    // ---- keyboard while locked ----
    pub(super) fn lock_key_text(&mut self, s: &str) {
        if self.lock.busy() || self.lock.wait_ms > 0.0 {
            return;
        }
        for (n, line) in s.split(['\n', '\r']).enumerate() {
            if n > 0 {
                self.lock_submit();
            }
            if !line.is_empty() && !self.lock.busy() {
                let mut pw = std::mem::take(&mut self.lock.pw);
                self.caret("lock").insert(&mut pw, line, MAX_PASSWORD_CHARS);
                self.lock.pw = pw;
                self.lock.msg = None;
            }
        }
    }
    pub(super) fn lock_key_backspace(&mut self) {
        self.lock_edit(glass_ui::edit::Key::Backspace, Default::default());
    }
    /// A key that moves about in the password or takes from it.
    pub(super) fn lock_edit(&mut self, key: glass_ui::edit::Key, m: glass_ui::edit::Mods) {
        if !self.lock.busy() {
            let mut pw = std::mem::take(&mut self.lock.pw);
            // a password never goes to the clipboard
            self.caret("lock").key(&mut pw, key, m, MAX_PASSWORD_CHARS, true);
            self.lock.pw = pw;
        }
    }
    pub(super) fn lock_key_escape(&mut self) {
        if !self.lock.busy() {
            self.lock.wipe();
            self.lock.msg = None;
        }
    }
    pub fn lock_submit(&mut self) {
        if self.lock.busy() || self.lock.wait_ms > 0.0 || self.lock.pw.is_empty() {
            return;
        }
        let Some(user) = self.lock.user.as_ref().map(|u| u.name.clone()) else { return };
        let (auth, pw) = (self.lock.auth.clone(), std::mem::take(&mut self.lock.pw));
        let (tx, rx) = channel();
        self.lock.rx = Some(rx);
        self.lock.msg = Some(("Checking…".into(), false));
        std::thread::spawn(move || {
            let mut pw = pw;
            let r = auth.check(&user, &pw);
            // overwrite our copy before it is freed
            unsafe {
                for b in pw.as_bytes_mut() {
                    std::ptr::write_volatile(b, 0);
                }
            }
            let _ = tx.send(r);
        });
    }
    /// Poll the worker; returns true while something is happening (keep drawing frames).
    fn lock_poll(&mut self, dt_ms: f32) -> bool {
        self.lock.since_ms += dt_ms;
        if self.lock.wait_ms > 0.0 {
            self.lock.wait_ms = (self.lock.wait_ms - dt_ms).max(0.0);
        }
        self.lock.shake = (self.lock.shake - dt_ms).max(0.0);
        let mut active = self.lock.wait_ms > 0.0 || self.lock.shake > 0.0;
        if let Some(rx) = &self.lock.rx {
            match rx.try_recv() {
                Ok(Ok(())) => {
                    self.lock.rx = None;
                    self.lock.wipe();
                    self.lock.msg = None;
                    self.lock.fails = 0;
                    self.locked = false;
                    self.idle_ms = 0.0;
                    return true;
                }
                Ok(Err(e)) => {
                    self.lock.rx = None;
                    self.lock.fails += 1;
                    self.lock.wait_ms = RETRY_MS;
                    self.lock.shake = 420.0;
                    self.lock.msg = Some((
                        match e {
                            AuthError::Denied => "Incorrect password".into(),
                            AuthError::Unavailable(why) => format!("Cannot check the password ({why})"),
                        },
                        true,
                    ));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => active = true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.lock.rx = None;
                    self.lock.msg = Some(("Password check failed".into(), true));
                }
            }
        }
        active
    }

    // ---- drawing ----
    /// Draw the lock screen over the (blurred, dimmed) wallpaper. Returns true while animating.
    pub(super) fn draw_lock(&mut self, c: &mut Canvas, dt_ms: f32) -> bool {
        let animating = self.lock_poll(dt_ms);
        if !self.locked {
            return true; // just unlocked: the next frame draws the desktop
        }
        let st = self.settings.clone();
        let now = Local::now();
        // the clock and the password box are on the main screen
        let screen = self.primary();
        let (w, h, top_y) = (screen.w, screen.h, screen.y);
        let cx = screen.x + w / 2.0;
        let white = |a: u8| [255, 255, 255, a];
        let time = super::widgets::time_text(now, st.clock_24h);
        let date = now.format("%A, %B %-d").to_string();
        let k = st.lock_clock_scale;
        let user = self.lock.user.clone();
        let (initials, hue, name) = user.as_ref().map(|u| (u.initials(), u.hue(), u.display().to_string())).unwrap_or(("?".into(), 210.0, "User".into()));
        // typing in the minimal style reveals the password box; the other styles always show it
        let show_box = st.lock_style != 2 || self.lock.typed_len() > 0 || self.lock.busy() || self.lock.msg.is_some();

        // ---- clock
        let (clock_y, avatar_cy, box_y) = match st.lock_style {
            // macOS: date over a big clock at the top, you near the bottom
            0 => {
                let size = 124.0 * k;
                if st.lock_show_date {
                    let dw = c.text_width(&date, 22.0, false);
                    c.text(cx - dw / 2.0, top_y + h * 0.12 + 8.0, &date, 22.0, true, white(235));
                }
                let tw = c.text_width(&time, size, st.lock_clock_bold);
                c.text(cx - tw / 2.0, top_y + h * 0.12 + 8.0 + size * 0.86 + 8.0, &time, size, st.lock_clock_bold, white(245));
                (0.0, top_y + h * 0.66, top_y + h * 0.66 + 76.0)
            }
            // centred: everything stacked in the middle
            1 => {
                let size = 76.0 * k;
                let top = top_y + (h * 0.30).max(120.0);
                let tw = c.text_width(&time, size, st.lock_clock_bold);
                c.text(cx - tw / 2.0, top, &time, size, st.lock_clock_bold, white(245));
                if st.lock_show_date {
                    let dw = c.text_width(&date, 19.0, false);
                    c.text(cx - dw / 2.0, top + 34.0, &date, 19.0, false, white(200));
                }
                (top, top + 116.0, top + 116.0 + 86.0)
            }
            // minimal: just the time, in the middle of the screen
            _ => {
                let size = 150.0 * k;
                let top = top_y + h * 0.42;
                let tw = c.text_width(&time, size, st.lock_clock_bold);
                c.text(cx - tw / 2.0, top, &time, size, st.lock_clock_bold, white(245));
                if st.lock_show_date {
                    let dw = c.text_width(&date, 22.0, false);
                    c.text(cx - dw / 2.0, top + 44.0, &date, 22.0, false, white(210));
                }
                (top, 0.0, top_y + h * 0.78)
            }
        };
        let _ = clock_y;
        let mut y_after = box_y;
        // ---- you: avatar and name
        if st.lock_show_user && st.lock_style != 2 {
            let r = if st.lock_style == 0 { 36.0 } else { 44.0 };
            self.lock_avatar(c, cx, avatar_cy, r, hue, &initials);
            let nw = c.text_width(&name, if st.lock_style == 0 { 18.0 } else { 20.0 }, true);
            c.text(cx - nw / 2.0, avatar_cy + r + 28.0, &name, if st.lock_style == 0 { 18.0 } else { 20.0 }, true, white(245));
        }
        // ---- password box
        if show_box {
            let shake = if self.lock.shake > 0.0 { (self.lock.shake / 420.0 * 6.0 * std::f32::consts::TAU).sin() * 10.0 * (self.lock.shake / 420.0) } else { 0.0 };
            let (bw, bh) = if st.lock_style == 0 { (250.0, 40.0) } else { (320.0, 48.0) };
            let bx = Rect::new(cx - bw / 2.0 + shake, box_y, bw, bh);
            let t = self.tokens.clone();
            c.soft_shadow(bx, bh / 2.0, 12.0, 0.4);
            c.glass(bx, bh / 2.0, &t);
            c.stroke_rrect(bx.inset(0.5), bh / 2.0, 1.5, if self.lock.msg.as_ref().is_some_and(|m| m.1) { t.danger } else { white(80) });
            let n = self.lock.typed_len();
            let fs = if st.lock_style == 0 { 14.0 } else { 15.0 };
            if n == 0 {
                let hint = if self.lock.busy() { "Checking…" } else if st.lock_style == 0 { "Enter Password" } else { "Password" };
                let hw = c.text_width(hint, fs, false);
                c.text(if st.lock_style == 0 { bx.x + (bx.w - hw) / 2.0 - 10.0 } else { bx.x + 22.0 }, bx.y + bh / 2.0 + 5.0, hint, fs, false, white(150));
            } else {
                let area = Rect::new(bx.x + 22.0, bx.y, bx.w - bh - 24.0, bh);
                let style = Style { size: 20.0, color: white(235), hint_color: white(150), ..Style::new(&t, 20.0, "").secret(true) };
                let mut pw = std::mem::take(&mut self.lock.pw);
                let busy = self.lock.busy();
                // the box has the keyboard whenever it is shown; its typing arrives through `lock_key_text`
                self.box_pointer("lock", bx, &pw);
                let blink = (self.lock.since_ms / 530.0) as u32 % 2 == 0;
                self.caret("lock").draw(c, area, &pw, &Style { blink, ..style }, !busy);
                self.lock.pw = std::mem::take(&mut pw);
            }
            let btn = Rect::new(bx.right() - bh + 6.0, bx.y + 6.0, bh - 12.0, bh - 12.0);
            let hov = btn.contains(self.ui.mx, self.ui.my);
            let ready = n > 0 && !self.lock.busy() && self.lock.wait_ms <= 0.0;
            let (bcx, bcy, br) = (btn.x + btn.w / 2.0, btn.y + btn.h / 2.0, btn.w / 2.0);
            c.fill_circle(bcx, bcy, br, if ready { if hov { t.control_hover } else { t.accent } } else { white(40) });
            c.line(bcx - 6.0, bcy, bcx + 6.0, bcy, 2.0, white(255));
            c.polyline(&[(bcx + 1.5, bcy - 6.0), (bcx + 7.5, bcy), (bcx + 1.5, bcy + 6.0)], 2.0, white(255));
            if self.ui.clicked && hov {
                self.lock_submit();
            }
            let (msg, err) = match (&self.lock.msg, self.lock.wait_ms > 0.0) {
                (Some(m), _) => (m.0.clone(), m.1),
                _ => (if st.lock_style == 0 { "Enter your password to unlock".to_string() } else { "Enter your password to unlock".to_string() }, false),
            };
            let mw = c.text_width(&msg, 13.0, false);
            c.text(cx - mw / 2.0, bx.bottom() + 26.0, &msg, 13.0, false, if err { [255, 150, 150, 255] } else { white(165) });
            if self.lock.fails >= 3 {
                let s = format!("{} failed attempts", self.lock.fails);
                let sw = c.text_width(&s, 12.0, false);
                c.text(cx - sw / 2.0, bx.bottom() + 46.0, &s, 12.0, false, white(120));
            }
            y_after = bx.bottom() + 52.0;
        } else {
            let hint = "Press any key";
            let hw = c.text_width(hint, 14.0, false);
            c.text(cx - hw / 2.0, if st.lock_show_power { top_y + h - 150.0 } else { top_y + h - 70.0 }, hint, 14.0, false, white(150));
        }
        // ---- Sleep / Restart / Shut Down
        if st.lock_show_power {
            self.lock_power_buttons(c, cx, (y_after + 36.0).min(top_y + h - 64.0).max(top_y + h - 110.0), dt_ms);
        }
        // ---- battery and Wi-Fi, top right
        if st.lock_show_status {
            let cy = 26.0;
            let mut x = w - 24.0;
            if let Some((p, ch)) = self.sys.battery {
                x -= 30.0;
                super::taskbar::battery_icon(c, x, cy - 6.0, p, ch, white(235));
                let s = format!("{p}%");
                let sw = c.text_width(&s, 12.0, false);
                c.text(x - sw - 6.0, cy + 4.0, &s, 12.0, false, white(220));
                x -= sw + 16.0;
            }
            if self.sys.wifi_present {
                x -= 22.0;
                let sig = self.sys.wifi_list.iter().find(|n| n.active).map(|n| n.signal).unwrap_or(0);
                let on = self.sys.wifi_on && self.sys.wifi_active.is_some();
                super::taskbar::signal_bars(c, x, cy - 7.0, if on { sig } else { 0 }, white(235), white(80));
            }
        }
        self.ui.ids.clear();
        animating | true // the clock and caret keep moving
    }

    fn lock_avatar(&mut self, c: &mut Canvas, cx: f32, cy: f32, r: f32, hue: f32, initials: &str) {
        let rect = Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r);
        c.soft_shadow(rect, r, 14.0, 0.5);
        c.vgradient_rrect(rect, r, hsl(hue, 0.55, 0.62), hsl(hue + 24.0, 0.60, 0.42));
        c.stroke_rrect(rect.inset(0.5), r, 1.5, [255, 255, 255, 120]);
        let fs = r * 0.68;
        let iw = c.text_width(initials, fs, true);
        c.text(cx - iw / 2.0, cy + fs * 0.36, initials, fs, true, [255, 255, 255, 255]);
    }

    /// Three small round buttons: Sleep, Restart, Shut Down (the last two ask twice).
    fn lock_power_buttons(&mut self, c: &mut Canvas, cx: f32, cy: f32, dt_ms: f32) {
        if let Some((_, ms)) = self.lock.power_armed.as_mut() {
            *ms += dt_ms;
        }
        if self.lock.power_armed.is_some_and(|(_, ms)| ms > 3000.0) {
            self.lock.power_armed = None;
        }
        let items = [(0u8, "Sleep"), (1, "Restart"), (2, "Shut Down")];
        let (r, gap) = (19.0f32, 62.0f32);
        for (k, (id, label)) in items.iter().enumerate() {
            let bx = cx + (k as f32 - 1.0) * gap * 1.4;
            let rect = Rect::new(bx - r, cy - r, 2.0 * r, 2.0 * r);
            let hov = rect.contains(self.ui.mx, self.ui.my);
            let armed = self.lock.power_armed.is_some_and(|(a, _)| a == *id);
            c.fill_circle(bx, cy, r, [255, 255, 255, if armed { 90 } else if hov { 64 } else { 38 }]);
            let col = [255, 255, 255, 235];
            match id {
                0 => {
                    // a "Z" for sleep
                    c.polyline(&[(bx - 5.0, cy - 6.0), (bx + 5.0, cy - 6.0), (bx - 5.0, cy + 6.0), (bx + 5.0, cy + 6.0)], 2.2, col);
                }
                1 => {
                    // a circular arrow
                    let pts: Vec<(f32, f32)> = (0..=10).map(|i| { let a = (40.0 + i as f32 * 28.0).to_radians(); (bx + 8.0 * a.cos(), cy + 8.0 * a.sin()) }).collect();
                    c.polyline(&pts, 2.0, col);
                    c.polyline(&[(bx + 8.0, cy - 7.0), (bx + 6.0, cy - 2.0), (bx + 11.0, cy - 3.0)], 2.0, col);
                }
                _ => {
                    c.stroke_rrect(Rect::new(bx - 8.0, cy - 8.0, 16.0, 16.0), 8.0, 2.0, col);
                    c.line(bx, cy - 11.0, bx, cy - 1.0, 2.4, col);
                }
            }
            let text = if armed { "Click again" } else { *label };
            let tw = c.text_width(text, 12.0, false);
            c.text(bx - tw / 2.0, cy + r + 18.0, text, 12.0, false, [255, 255, 255, if armed { 240 } else { 180 }]);
            if self.ui.clicked && hov {
                if *id == 0 {
                    self.svc(Cmd::Power(crate::services::PowerAction::Suspend));
                } else if armed {
                    self.lock.power_armed = None;
                    self.svc(Cmd::Power(if *id == 1 { crate::services::PowerAction::Reboot } else { crate::services::PowerAction::PowerOff }));
                } else {
                    self.lock.power_armed = Some((*id, 0.0));
                }
            }
        }
    }

    /// The dim-and-warn overlay in the seconds before the idle lock.
    pub(super) fn draw_lock_warning(&mut self, c: &mut Canvas) {
        let mins = self.settings.autolock_min;
        let warn = self.settings.lock_warn_s;
        if mins == 0 || warn == 0 || self.locked || self.idle_inhibit {
            return;
        }
        let total = mins as f32 * 60_000.0;
        let left = total - self.idle_ms;
        if left > warn as f32 * 1000.0 || left <= 0.0 {
            return;
        }
        let k = 1.0 - left / (warn as f32 * 1000.0);
        c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), 1.0);
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, (150.0 * k.clamp(0.0, 1.0)) as u8]);
        let msg = format!("Locking in {} s: move the mouse or press a key to cancel", (left / 1000.0).ceil() as u32);
        let t = self.tokens.clone();
        let w = c.text_width(&msg, 15.0, true) + 48.0;
        let screen = self.primary();
        let r = Rect::new(screen.x + (screen.w - w) / 2.0, screen.y + screen.h * 0.42, w, 46.0);
        c.glass(r, 23.0, &t);
        c.text(r.x + 24.0, r.y + 29.0, &msg, 15.0, true, t.text);
        c.end_layer();
        self.settings_busy = true;
    }
}

/// HSL (hue in degrees) -> opaque RGBA.
pub fn hsl(h: f32, s: f32, l: f32) -> [u8; 4] {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8, 255]
}
