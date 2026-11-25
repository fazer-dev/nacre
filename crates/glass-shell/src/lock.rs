//! The lock screen: while locked, nothing but the wallpaper, a clock and a password box is drawn, no window or panel
//! reacts to input, and the compositor keeps keyboard and pointer away from every client. The password is checked by PAM
//! (see glass-auth) on a worker thread. Locking can be started by Super+L, the Lock button in Quick Settings, or the idle timer.
use super::*;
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
}
impl LockState {
    pub fn new() -> LockState {
        LockState { pw: String::new(), msg: None, rx: None, fails: 0, wait_ms: 0.0, shake: 0.0, user: None, auth: Arc::new(Pam), since_ms: 0.0 }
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
    /// Any key, click or movement: the idle timer starts over.
    pub fn note_activity(&mut self) {
        self.idle_ms = 0.0;
    }
    /// Lock after the configured idle time, unless something (a video, a game) asked for the screen to stay on.
    pub(super) fn idle_lock(&mut self, dt_ms: f32, fullscreen: bool) {
        let moved = (self.ui.mx, self.ui.my) != self.idle_ptr;
        self.idle_ptr = (self.ui.mx, self.ui.my);
        if moved || self.ui.clicked || self.ui.down || !self.ui.typed.is_empty() || self.ui.activate || self.ui.tab {
            self.idle_ms = 0.0;
        } else {
            self.idle_ms += dt_ms;
        }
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
        for ch in s.chars() {
            if ch == '\n' || ch == '\r' {
                self.lock_submit();
            } else if !ch.is_control() && self.lock.typed_len() < MAX_PASSWORD_CHARS {
                self.lock.pw.push(ch);
                self.lock.msg = None;
            }
        }
    }
    pub(super) fn lock_key_backspace(&mut self) {
        if !self.lock.busy() {
            self.lock.pw.pop();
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
    /// Draw the lock screen over the wallpaper. Returns true while animating.
    pub(super) fn draw_lock(&mut self, c: &mut Canvas, dt_ms: f32) -> bool {
        let mut animating = self.lock_poll(dt_ms);
        if !self.locked {
            return true; // just unlocked: the next frame draws the desktop
        }
        let t = self.tokens.clone();
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 96]);
        let now = Local::now();
        let (cx, mut cy) = (self.w / 2.0, (self.h * 0.30).max(120.0));
        // clock
        let time = super::widgets::time_text(now, self.settings.clock_24h);
        let tw = c.text_width(&time, 76.0, true);
        c.text(cx - tw / 2.0, cy, &time, 76.0, true, [255, 255, 255, 245]);
        let date = now.format("%A, %B %-d").to_string();
        let dw = c.text_width(&date, 19.0, false);
        c.text(cx - dw / 2.0, cy + 34.0, &date, 19.0, false, [255, 255, 255, 200]);
        cy += 64.0;
        // avatar
        let user = self.lock.user.clone();
        let (initials, hue, name) = user.as_ref().map(|u| (u.initials(), u.hue(), u.display().to_string())).unwrap_or(("?".into(), 210.0, "User".into()));
        let r = 44.0;
        let (ax, ay) = (cx, cy + 52.0);
        let top = hsl(hue, 0.55, 0.62);
        let bot = hsl(hue + 24.0, 0.60, 0.42);
        c.soft_shadow(Rect::new(ax - r, ay - r, 2.0 * r, 2.0 * r), r, 14.0, 0.5);
        c.vgradient_rrect(Rect::new(ax - r, ay - r, 2.0 * r, 2.0 * r), r, top, bot);
        c.stroke_rrect(Rect::new(ax - r + 0.5, ay - r + 0.5, 2.0 * r - 1.0, 2.0 * r - 1.0), r, 1.5, [255, 255, 255, 120]);
        let iw = c.text_width(&initials, 30.0, true);
        c.text(ax - iw / 2.0, ay + 11.0, &initials, 30.0, true, [255, 255, 255, 255]);
        let nw = c.text_width(&name, 20.0, true);
        c.text(cx - nw / 2.0, ay + r + 34.0, &name, 20.0, true, [255, 255, 255, 245]);
        // password box (shakes after a wrong password)
        let shake = if self.lock.shake > 0.0 { (self.lock.shake / 420.0 * 6.0 * std::f32::consts::TAU).sin() * 10.0 * (self.lock.shake / 420.0) } else { 0.0 };
        let bw = 320.0;
        let bx = Rect::new(cx - bw / 2.0 + shake, ay + r + 54.0, bw, 48.0);
        c.soft_shadow(bx, 24.0, 14.0, 0.5);
        c.glass(bx, 24.0, &t);
        c.stroke_rrect(bx.inset(0.5), 24.0, 1.5, if self.lock.msg.as_ref().is_some_and(|m| m.1) { t.danger } else { [255, 255, 255, 90] });
        let n = self.lock.typed_len();
        if n == 0 {
            let hint = if self.lock.busy() { "Checking…" } else { "Password" };
            c.text(bx.x + 22.0, bx.y + 30.0, hint, 15.0, false, [255, 255, 255, 140]);
        } else {
            let shown = n.min(22);
            for k in 0..shown {
                c.fill_circle(bx.x + 26.0 + k as f32 * 12.0, bx.y + 24.0, 3.6, [255, 255, 255, 235]);
            }
            if n > shown {
                c.text(bx.x + 26.0 + shown as f32 * 12.0, bx.y + 29.0, "…", 15.0, false, [255, 255, 255, 200]);
            }
            // blinking caret
            if (self.lock.since_ms / 530.0) as u32 % 2 == 0 && !self.lock.busy() {
                c.fill_rrect(Rect::new(bx.x + 24.0 + shown as f32 * 12.0 - 2.0, bx.y + 13.0, 1.6, 22.0), 0.8, [255, 255, 255, 220]);
            }
        }
        // submit button
        let btn = Rect::new(bx.right() - 40.0, bx.y + 8.0, 32.0, 32.0);
        let hov = btn.contains(self.ui.mx, self.ui.my);
        let ready = n > 0 && !self.lock.busy() && self.lock.wait_ms <= 0.0;
        c.fill_circle(btn.x + 16.0, btn.y + 16.0, 16.0, if ready { if hov { t.control_hover } else { t.accent } } else { [255, 255, 255, 40] });
        c.line(btn.x + 9.0, btn.y + 16.0, btn.x + 23.0, btn.y + 16.0, 2.0, [255, 255, 255, 255]);
        c.polyline(&[(btn.x + 17.0, btn.y + 9.0), (btn.x + 24.0, btn.y + 16.0), (btn.x + 17.0, btn.y + 23.0)], 2.0, [255, 255, 255, 255]);
        if self.ui.clicked && hov {
            self.lock_submit();
        }
        // message
        let (msg, err) = match (&self.lock.msg, self.lock.wait_ms > 0.0) {
            (Some(m), _) => (m.0.clone(), m.1),
            _ => ("Enter your password to unlock".to_string(), false),
        };
        let mw = c.text_width(&msg, 14.0, false);
        c.text(cx - mw / 2.0, bx.bottom() + 28.0, &msg, 14.0, false, if err { [255, 150, 150, 255] } else { [255, 255, 255, 170] });
        if self.lock.fails >= 3 {
            let s = format!("{} failed attempts", self.lock.fails);
            let sw = c.text_width(&s, 12.0, false);
            c.text(cx - sw / 2.0, bx.bottom() + 48.0, &s, 12.0, false, [255, 255, 255, 120]);
        }
        let hint = "Esc clears the box";
        let hw = c.text_width(hint, 12.0, false);
        c.text(cx - hw / 2.0, self.h - 28.0, hint, 12.0, false, [255, 255, 255, 110]);
        animating |= true; // the clock and caret keep moving
        animating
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
