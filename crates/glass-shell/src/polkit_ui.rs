//! The "Authentication required" dialog for polkit requests (see polkit.rs).
use super::*;
use glass_ui::caret::Style;
use crate::polkit::{self, Event, Request};
use std::sync::mpsc::{channel, Receiver};

pub struct PolkitDialog {
    pub req: Request,
    pub sel: usize,
    pw: String,
    pub msg: Option<(String, bool)>,
    rx: Option<Receiver<Result<bool, String>>>,
    wait_ms: f32,
    shake: f32,
    since_ms: f32,
}

impl Desktop {
    /// Is a polkit dialog on screen (and so owning the keyboard and pointer)?
    pub fn polkit_open(&self) -> bool {
        self.polkit_dialog.is_some()
    }
    /// The lock screen or an authentication dialog has the input: shortcuts are off and apps get nothing.
    pub fn input_captured(&self) -> bool {
        self.locked || self.polkit_dialog.is_some() || self.crop_ui.is_some() || self.snip.is_some() || self.add_ui.is_some() || self.shortcut_dialog.is_some() || self.font_ui.is_some() || self.share_ask.is_some() || !self.bt_ui.prompts.is_empty()
    }

    pub(super) fn poll_polkit(&mut self) -> bool {
        let mut events = vec![];
        if let Some(a) = &self.polkit {
            events.extend(a.rx.try_iter());
        }
        let changed = !events.is_empty();
        for e in events {
            match e {
                Event::Begin(req) => {
                    if self.polkit_dialog.is_none() {
                        self.open_polkit(req);
                    } else {
                        self.polkit_queue.push(req);
                    }
                }
                Event::Cancel(cookie) => {
                    self.polkit_queue.retain(|r| r.cookie != cookie);
                    if self.polkit_dialog.as_ref().is_some_and(|d| d.req.cookie == cookie) {
                        self.next_polkit();
                    }
                }
            }
        }
        changed
    }
    pub(crate) fn open_polkit(&mut self, req: Request) {
        // the user running the session is the natural choice, else the first one offered
        let me = std::env::var("USER").unwrap_or_default();
        let sel = req.identities.iter().position(|(_, n)| *n == me).unwrap_or(0);
        self.polkit_dialog = Some(PolkitDialog { req, sel, pw: String::new(), msg: None, rx: None, wait_ms: 0.0, shake: 0.0, since_ms: 0.0 });
        // nothing else keeps the keyboard or the pointer
        self.launcher_open = false;
        self.qs_open = false;
        self.calendar_open = false;
        self.power_open = false;
        self.ctx = None;
        self.drag = None;
    }
    fn next_polkit(&mut self) {
        self.polkit_dialog = None;
        if !self.polkit_queue.is_empty() {
            let r = self.polkit_queue.remove(0);
            self.open_polkit(r);
        }
    }
    pub fn polkit_cancel(&mut self) {
        if let Some(d) = self.polkit_dialog.as_ref() {
            if let Some(a) = &self.polkit {
                a.respond(&d.req.cookie, false);
            }
        }
        self.next_polkit();
    }
    pub(super) fn polkit_key_text(&mut self, s: &str) {
        for (n, line) in s.split(['\n', '\r']).enumerate() {
            if n > 0 {
                return self.polkit_submit();
            }
            let Some(d) = self.polkit_dialog.as_mut() else { return };
            if d.rx.is_some() || d.wait_ms > 0.0 || line.is_empty() {
                continue;
            }
            d.msg = None;
            let mut pw = std::mem::take(&mut d.pw);
            self.caret("polkit").insert(&mut pw, line, 256);
            if let Some(d) = self.polkit_dialog.as_mut() {
                d.pw = pw;
            }
        }
    }
    pub(super) fn polkit_key_backspace(&mut self) {
        self.polkit_edit(glass_ui::edit::Key::Backspace, Default::default());
    }
    /// A key that moves about in the password or takes from it.
    pub(super) fn polkit_edit(&mut self, key: glass_ui::edit::Key, m: glass_ui::edit::Mods) {
        let Some(d) = self.polkit_dialog.as_mut().filter(|d| d.rx.is_none()) else { return };
        let mut pw = std::mem::take(&mut d.pw);
        self.caret("polkit").key(&mut pw, key, m, 256, true);
        if let Some(d) = self.polkit_dialog.as_mut() {
            d.pw = pw;
        }
    }
    pub fn polkit_submit(&mut self) {
        let Some(d) = self.polkit_dialog.as_mut() else { return };
        if d.rx.is_some() || d.wait_ms > 0.0 || d.pw.is_empty() {
            return;
        }
        let Some((_, user)) = d.req.identities.get(d.sel).cloned() else {
            d.msg = Some(("Nobody is allowed to authorise this".into(), true));
            return;
        };
        let (cookie, pw) = (d.req.cookie.clone(), std::mem::take(&mut d.pw));
        let (tx, rx) = channel();
        d.rx = Some(rx);
        d.msg = Some(("Checking…".into(), false));
        std::thread::spawn(move || {
            let mut pw = pw;
            let r = polkit::authenticate(&user, &cookie, &pw);
            unsafe {
                for b in pw.as_bytes_mut() {
                    std::ptr::write_volatile(b, 0);
                }
            }
            let _ = tx.send(r);
        });
    }

    pub(super) fn draw_polkit(&mut self, c: &mut Canvas, dt_ms: f32) {
        // collect a finished attempt
        let mut finished: Option<Result<bool, String>> = None;
        if let Some(d) = self.polkit_dialog.as_mut() {
            d.since_ms += dt_ms;
            d.wait_ms = (d.wait_ms - dt_ms).max(0.0);
            d.shake = (d.shake - dt_ms).max(0.0);
            if let Some(rx) = &d.rx {
                match rx.try_recv() {
                    Ok(r) => finished = Some(r),
                    Err(std::sync::mpsc::TryRecvError::Empty) => self.settings_busy = true,
                    Err(_) => finished = Some(Err("the password check stopped".into())),
                }
            }
        }
        if let Some(r) = finished {
            let cookie = self.polkit_dialog.as_ref().map(|d| d.req.cookie.clone()).unwrap_or_default();
            match r {
                Ok(true) => {
                    if let Some(a) = &self.polkit {
                        a.respond(&cookie, true);
                    }
                    self.next_polkit();
                }
                Ok(false) => {
                    if let Some(d) = self.polkit_dialog.as_mut() {
                        d.rx = None;
                        d.wait_ms = 1000.0;
                        d.shake = 420.0;
                        d.msg = Some(("Authentication failed. Try again.".into(), true));
                    }
                }
                Err(e) => {
                    if let Some(d) = self.polkit_dialog.as_mut() {
                        d.rx = None;
                        d.msg = Some((e, true));
                    }
                }
            }
        }
        let Some(d) = self.polkit_dialog.as_ref() else { return };
        let (req, sel, n, msg, busy, shake, since) = (d.req.clone(), d.sel, d.pw.chars().count(), d.msg.clone(), d.rx.is_some(), d.shake, d.since_ms);
        let t = self.tokens.clone();
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 120]);
        let w = 460.0;
        let ids = req.identities.len().min(4);
        let h = 250.0 + if ids > 1 { 44.0 } else { 0.0 } + req.details.len().min(2) as f32 * 18.0;
        let screen = self.primary();
        let r = Rect::new(screen.x + (screen.w - w) / 2.0 + if shake > 0.0 { (shake / 420.0 * 6.0 * std::f32::consts::TAU).sin() * 9.0 * (shake / 420.0) } else { 0.0 }, screen.y + (screen.h - h) / 2.0 - 30.0, w, h);
        c.soft_shadow(r, 22.0, 26.0, 0.8);
        c.glass(r, t.rad(22.0), &t);
        // a shield
        let (sx, sy) = (r.x + 40.0, r.y + 46.0);
        c.fill_circle(sx, sy, 20.0, t.accent);
        c.polyline(&[(sx - 8.0, sy - 8.0), (sx, sy - 11.0), (sx + 8.0, sy - 8.0), (sx + 8.0, sy + 2.0), (sx, sy + 11.0), (sx - 8.0, sy + 2.0), (sx - 8.0, sy - 8.0)], 2.0, [255, 255, 255, 255]);
        c.text(r.x + 72.0, r.y + 42.0, "Authentication required", 18.0, true, t.text);
        let message = c.ellipsize(&req.message, 14.0, false, w - 100.0);
        c.text(r.x + 72.0, r.y + 64.0, &message, 14.0, false, t.text_dim);
        let mut y = r.y + 92.0;
        for (k, v) in req.details.iter().take(2) {
            let line = c.ellipsize(&format!("{k}: {v}"), 12.0, false, w - 60.0);
            c.text(r.x + 36.0, y + 8.0, &line, 12.0, false, t.text_dim);
            y += 18.0;
        }
        y += 8.0;
        if ids > 1 {
            c.text(r.x + 36.0, y + 16.0, "Authenticate as", 12.0, false, t.text_dim);
            let mut x = r.x + 150.0;
            for (i, (_, name)) in req.identities.iter().take(4).enumerate() {
                let bw = (c.text_width(name, 13.0, true) + 26.0).max(60.0);
                let b = Rect::new(x, y, bw, 30.0);
                if self.ui.button(c, &t, 9701 + i as u32, b, name, i == sel) {
                    if let Some(dd) = self.polkit_dialog.as_mut() {
                        dd.sel = i;
                    }
                }
                x += bw + 8.0;
            }
            y += 44.0;
        } else if let Some((_, name)) = req.identities.first() {
            c.text(r.x + 36.0, y + 16.0, &format!("Authenticating as {name}"), 12.0, false, t.text_dim);
            y += 26.0;
        }
        // password pill
        let bx = Rect::new(r.x + 36.0, y + 8.0, w - 72.0, 42.0);
        c.fill_rrect(bx, 21.0, if t.opaque { t.opaque_field } else { t.wash(22) });
        c.stroke_rrect(bx.inset(0.5), 21.0, 1.5, if msg.as_ref().is_some_and(|m| m.1) { t.danger } else { t.accent });
        if n == 0 {
            c.text(bx.x + 20.0, bx.y + 26.0, if busy { "Checking…" } else { "Password" }, 15.0, false, t.text_dim);
        } else if let Some(mut pw) = self.polkit_dialog.as_mut().map(|d| std::mem::take(&mut d.pw)) {
            self.box_pointer("polkit", bx, &pw);
            let area = Rect::new(bx.x + 20.0, bx.y, bx.w - 40.0, bx.h);
            let style = Style { blink: (since / 530.0) as u32 % 2 == 0, ..Style::new(&t, 20.0, "").secret(true) };
            self.caret("polkit").draw(c, area, &pw, &style, !busy);
            if let Some(d) = self.polkit_dialog.as_mut() {
                d.pw = std::mem::take(&mut pw);
            }
        }
        if let Some((m, err)) = &msg {
            let m = c.ellipsize(m, 13.0, false, w - 72.0);
            c.text(r.x + 36.0, bx.bottom() + 20.0, &m, 13.0, false, if *err { t.danger } else { t.text_dim });
        }
        // buttons
        let by = r.bottom() - 58.0;
        let cancel = Rect::new(r.right() - 36.0 - 130.0 - 12.0 - 110.0, by, 110.0, 38.0);
        let ok = Rect::new(r.right() - 36.0 - 130.0, by, 130.0, 38.0);
        self.reg_polkit("polkit cancel", cancel);
        self.reg_polkit("polkit authenticate", ok);
        if self.ui.button(c, &t, 9710, cancel, "Cancel", false) {
            self.polkit_cancel();
            return;
        }
        if self.ui.button(c, &t, 9711, ok, "Authenticate", true) {
            self.polkit_submit();
        }
        self.settings_busy = true;
    }
    fn reg_polkit(&mut self, label: &str, r: Rect) {
        self.polkit_rects.retain(|(l, _)| l != label);
        self.polkit_rects.push((label.to_string(), r));
    }
    pub fn polkit_rect(&self, label: &str) -> Option<Rect> {
        self.polkit_rects.iter().find(|(l, _)| l == label).map(|(_, r)| *r)
    }
}
