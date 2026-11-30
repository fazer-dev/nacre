//! The Nacre login screen, a greetd greeter: pick a user, type the password, choose a session, sign in.
//! greetd does the authentication (PAM) and starts the session; this program only draws and talks the greetd protocol
//! (glass-auth::greetd). It never sees anything but the password you type, and only hands it to greetd.
use glass_auth::accounts::Account;
use glass_auth::greetd::{Login, Step};
use glass_ui::caret::{Caret, Style};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::io;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub type Connector = Arc<dyn Fn() -> io::Result<UnixStream> + Send + Sync>;

/// How a sign-in attempt ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Started,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    User(usize),
    Session,
    Submit,
    Password,
    Restart,
    ShutDown,
}

const RETRY_MS: f32 = 1500.0;

pub struct Greeter {
    pub users: Vec<Account>,
    pub sel: usize,
    /// (name, command line) of the sessions that can be started.
    pub sessions: Vec<(String, String)>,
    pub sess: usize,
    pw: String,
    caret: Caret,
    /// Shift is held (a click then selects up to there).
    pub shift: bool,
    pub msg: Option<(String, bool)>,
    rx: Option<Receiver<Outcome>>,
    pub done: bool,
    pub fails: u32,
    wait_ms: f32,
    shake: f32,
    pub since_ms: f32,
    connect: Connector,
    pub mouse: (f32, f32),
    hits: Vec<(Rect, Hit)>,
    tokens: Tokens,
    wallpaper: Option<((u32, u32), tiny_skia::Pixmap)>,
    /// Set by the Restart / Shut down buttons: the program to run (tests inspect it instead of rebooting).
    pub power_request: Option<&'static str>,
}

/// The command line that starts a session: run through `sh -c` so quoting in the desktop entry just works.
pub fn session_cmd(exec: &str) -> Vec<String> {
    vec!["sh".into(), "-c".into(), exec.into()]
}

/// One full attempt against greetd (blocking: PAM may take a moment on a wrong password).
pub fn attempt(connect: &Connector, user: &str, password: &str, exec: &str) -> Outcome {
    let cmd = session_cmd(exec);
    let run = || -> io::Result<Outcome> {
        let mut l = Login::new(connect()?);
        let mut step = l.begin(user, &cmd)?;
        let mut answered = false;
        loop {
            match step {
                Step::Started => return Ok(Outcome::Started),
                Step::Failed(m) => return Ok(Outcome::Failed(m)),
                Step::Notice { .. } => step = l.answer(None, &cmd)?,
                Step::Ask { .. } if !answered => {
                    answered = true;
                    step = l.answer(Some(password.to_string()), &cmd)?;
                }
                Step::Ask { .. } => {
                    let _ = l.cancel();
                    return Ok(Outcome::Failed("This account asks for more than a password, which this login screen cannot do yet".into()));
                }
            }
        }
    };
    run().unwrap_or_else(|e| Outcome::Failed(format!("Cannot reach the login service ({e})")))
}

impl Greeter {
    pub fn new(users: Vec<Account>, sessions: Vec<(String, String)>, connect: Connector) -> Greeter {
        // prefer the Nacre session as the default choice
        // the desktop's own session (older installations still call it Glass)
        let sess = sessions.iter().position(|(n, _)| n.eq_ignore_ascii_case("nacre") || n.eq_ignore_ascii_case("glass")).unwrap_or(0);
        Greeter { users, sel: 0, sessions, sess, pw: String::new(), caret: Caret::default(), shift: false, msg: None, rx: None, done: false, fails: 0, wait_ms: 0.0, shake: 0.0, since_ms: 0.0, connect, mouse: (0.0, 0.0), hits: vec![], tokens: Tokens::from_settings(&Settings::default()), wallpaper: None, power_request: None }
    }
    pub fn typed_len(&self) -> usize {
        self.pw.chars().count()
    }
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
    pub fn selected(&self) -> Option<&Account> {
        self.users.get(self.sel)
    }

    // ---- input ----
    pub fn type_text(&mut self, s: &str) {
        if self.busy() || self.wait_ms > 0.0 {
            return;
        }
        if s.chars().any(|c| !c.is_control()) {
            self.caret.insert(&mut self.pw, s, 256);
            self.msg = None;
        }
    }
    pub fn backspace(&mut self) {
        self.edit(Key::Backspace, Mods::default());
    }
    /// A key that moves about in the password or takes from it. With nothing typed, Left and Right change who is
    /// signing in.
    pub fn edit(&mut self, key: Key, m: Mods) {
        if self.busy() {
            return;
        }
        match key {
            Key::Left if self.pw.is_empty() => self.next_user(-1),
            Key::Right if self.pw.is_empty() => self.next_user(1),
            // a password never goes to, or comes from, a clipboard here
            _ => drop(self.caret.key(&mut self.pw, key, m, 256, true)),
        }
    }
    /// The pointer moved.
    pub fn moved(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        self.caret.drag(&self.pw, x);
    }
    pub fn release(&mut self) {
        self.caret.release();
    }
    pub fn clear(&mut self) {
        if !self.busy() {
            self.wipe();
            self.msg = None;
        }
    }
    fn wipe(&mut self) {
        // SAFETY: writes zero bytes (valid UTF-8) over the string's own buffer
        unsafe {
            for b in self.pw.as_bytes_mut() {
                std::ptr::write_volatile(b, 0);
            }
        }
        self.pw.clear();
        self.caret.reset();
    }
    pub fn select_user(&mut self, i: usize) {
        if i < self.users.len() && i != self.sel && !self.busy() {
            self.sel = i;
            self.wipe();
            self.msg = None;
        }
    }
    pub fn next_user(&mut self, dir: i32) {
        let n = self.users.len() as i32;
        if n > 1 {
            self.select_user((self.sel as i32 + dir).rem_euclid(n) as usize);
        }
    }
    pub fn next_session(&mut self) {
        if !self.sessions.is_empty() {
            self.sess = (self.sess + 1) % self.sessions.len();
        }
    }
    pub fn submit(&mut self) {
        if self.busy() || self.wait_ms > 0.0 || self.pw.is_empty() {
            return;
        }
        let Some(user) = self.selected().map(|u| u.name.clone()) else { return };
        let Some(exec) = self.sessions.get(self.sess).map(|s| s.1.clone()) else {
            self.msg = Some(("No session is installed to start".into(), true));
            return;
        };
        let (connect, pw) = (self.connect.clone(), std::mem::take(&mut self.pw));
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.msg = Some(("Signing in…".into(), false));
        std::thread::spawn(move || {
            let mut pw = pw;
            let r = attempt(&connect, &user, &pw, &exec);
            unsafe {
                for b in pw.as_bytes_mut() {
                    std::ptr::write_volatile(b, 0);
                }
            }
            let _ = tx.send(r);
        });
    }
    /// Advance timers and collect the result of a running attempt. Returns true while something is moving.
    pub fn tick(&mut self, dt_ms: f32) -> bool {
        self.since_ms += dt_ms;
        self.wait_ms = (self.wait_ms - dt_ms).max(0.0);
        self.shake = (self.shake - dt_ms).max(0.0);
        let mut moving = self.wait_ms > 0.0 || self.shake > 0.0;
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(Outcome::Started) => {
                    self.rx = None;
                    self.done = true;
                    self.msg = Some(("Starting your session…".into(), false));
                }
                Ok(Outcome::Failed(m)) => {
                    self.rx = None;
                    self.fails += 1;
                    self.wait_ms = RETRY_MS;
                    self.shake = 420.0;
                    self.msg = Some((if m.is_empty() || m.to_lowercase().contains("authentication") { "Incorrect password".into() } else { m }, true));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => moving = true,
                Err(_) => {
                    self.rx = None;
                    self.msg = Some(("Sign-in failed".into(), true));
                }
            }
        }
        moving
    }
    pub fn click(&mut self, x: f32, y: f32) {
        let hit = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h);
        match hit {
            Some(Hit::User(i)) => self.select_user(i),
            Some(Hit::Session) => self.next_session(),
            Some(Hit::Submit) => self.submit(),
            Some(Hit::Password) => self.caret.press(&self.pw, x, self.shift),
            Some(Hit::Restart) => self.power_request = Some("reboot"),
            Some(Hit::ShutDown) => self.power_request = Some("poweroff"),
            None => {}
        }
    }

    // ---- drawing ----
    pub fn draw(&mut self, c: &mut Canvas) {
        let (w, h) = (c.pm.width() as f32, c.pm.height() as f32);
        let t = self.tokens.clone();
        self.hits.clear();
        let key = (c.pm.width(), c.pm.height());
        if self.wallpaper.as_ref().map(|(k, _)| *k) != Some(key) {
            // the one chosen in Settings, else Nacre's own
            let chosen = Some(std::path::PathBuf::from("/etc/nacre/login-wallpaper.png")).filter(|p| p.is_file());
            let picture = chosen.or_else(|| glass_ui::library::shipped(glass_ui::library::DEFAULT)).and_then(|p| glass_ui::library::load(&p, key.0.max(key.1))).map(|src| {
                let crop = glass_ui::wallpaper::auto_crop(&src, key.0 as f32 / key.1 as f32);
                glass_ui::wallpaper::render_crop(&src, key.0, key.1, crop)
            });
            self.wallpaper = Some((key, picture.unwrap_or_else(|| glass_ui::wallpaper::silk(key.0, key.1, true, 0))));
        }
        if let Some((_, wp)) = &self.wallpaper {
            c.pm.draw_pixmap(0, 0, wp.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
        }
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, [0, 0, 0, 90]);
        glass_ui::brand::lockup(c, 28.0, 44.0, 36.0, "", [255, 255, 255, 240], [255, 255, 255, 170]);
        let now = chrono::Local::now();
        let cx = w / 2.0;
        let time = now.format("%-I:%M").to_string();
        let tw = c.text_width(&time, 72.0, true);
        let top = (h * 0.20).max(90.0);
        c.text(cx - tw / 2.0, top, &time, 72.0, true, [255, 255, 255, 245]);
        let date = now.format("%A, %B %-d").to_string();
        let dw = c.text_width(&date, 19.0, false);
        c.text(cx - dw / 2.0, top + 32.0, &date, 19.0, false, [255, 255, 255, 200]);
        // the selected user
        let (ay, r) = (top + 130.0, 42.0);
        let sel = self.selected().cloned();
        let (ini, hue, name) = sel.as_ref().map(|u| (u.initials(), u.hue(), u.display().to_string())).unwrap_or(("?".into(), 210.0, "No users".into()));
        self.avatar(c, cx, ay, r, hue, &ini);
        let nw = c.text_width(&name, 20.0, true);
        c.text(cx - nw / 2.0, ay + r + 32.0, &name, 20.0, true, [255, 255, 255, 245]);
        // password box
        let shake = if self.shake > 0.0 { (self.shake / 420.0 * 6.0 * std::f32::consts::TAU).sin() * 10.0 * (self.shake / 420.0) } else { 0.0 };
        let bx = Rect::new(cx - 160.0 + shake, ay + r + 52.0, 320.0, 48.0);
        c.soft_shadow(bx, 24.0, 14.0, 0.5);
        c.glass(bx, 24.0, &t);
        c.stroke_rrect(bx.inset(0.5), 24.0, 1.5, if self.msg.as_ref().is_some_and(|m| m.1) { t.danger } else { [255, 255, 255, 90] });
        let n = self.typed_len();
        if n == 0 {
            c.text(bx.x + 22.0, bx.y + 30.0, if self.busy() { "Signing in…" } else { "Password" }, 15.0, false, [255, 255, 255, 140]);
        } else {
            let area = Rect::new(bx.x + 22.0, bx.y + 8.0, bx.w - 72.0, 32.0);
            let style = Style { size: 22.0, color: [255, 255, 255, 235], accent: t.accent, hint: "", hint_color: [255, 255, 255, 140], secret: true, blink: (self.since_ms / 530.0) as u32 % 2 == 0 };
            let busy = self.busy();
            self.caret.draw(c, area, &self.pw, &style, !busy);
        }
        self.hits.push((bx, Hit::Password));
        let btn = Rect::new(bx.right() - 40.0, bx.y + 8.0, 32.0, 32.0);
        let ready = n > 0 && !self.busy() && self.wait_ms <= 0.0;
        let hov = btn.contains(self.mouse.0, self.mouse.1);
        c.fill_circle(btn.x + 16.0, btn.y + 16.0, 16.0, if ready { if hov { t.control_hover } else { t.accent } } else { [255, 255, 255, 40] });
        c.line(btn.x + 9.0, btn.y + 16.0, btn.x + 23.0, btn.y + 16.0, 2.0, [255, 255, 255, 255]);
        c.polyline(&[(btn.x + 17.0, btn.y + 9.0), (btn.x + 24.0, btn.y + 16.0), (btn.x + 17.0, btn.y + 23.0)], 2.0, [255, 255, 255, 255]);
        self.hits.push((btn, Hit::Submit));
        let (msg, err) = self.msg.clone().unwrap_or(("Enter your password".into(), false));
        let mw = c.text_width(&msg, 14.0, false);
        c.text(cx - mw / 2.0, bx.bottom() + 28.0, &msg, 14.0, false, if err { [255, 150, 150, 255] } else { [255, 255, 255, 170] });
        // other users
        if self.users.len() > 1 {
            let sz = 44.0;
            let total = self.users.len() as f32 * (sz + 14.0) - 14.0;
            for (i, u) in self.users.clone().iter().enumerate() {
                let ux = cx - total / 2.0 + i as f32 * (sz + 14.0) + sz / 2.0;
                let uy = h - 150.0;
                if i == self.sel {
                    c.stroke_rrect(Rect::new(ux - sz / 2.0 - 3.0, uy - sz / 2.0 - 3.0, sz + 6.0, sz + 6.0), sz / 2.0 + 3.0, 2.0, [255, 255, 255, 220]);
                }
                self.avatar(c, ux, uy, sz / 2.0, u.hue(), &u.initials());
                self.hits.push((Rect::new(ux - sz / 2.0, uy - sz / 2.0, sz, sz), Hit::User(i)));
            }
        }
        // session chooser and power buttons
        if let Some((name, _)) = self.sessions.get(self.sess) {
            let label = format!("Session: {name}");
            let lw = c.text_width(&label, 13.0, false);
            let r = Rect::new(cx - lw / 2.0 - 14.0, h - 80.0, lw + 28.0, 32.0);
            c.fill_rrect(r, 16.0, if r.contains(self.mouse.0, self.mouse.1) { [255, 255, 255, 50] } else { [255, 255, 255, 24] });
            c.text(r.x + 14.0, r.y + 21.0, &label, 13.0, false, [255, 255, 255, 220]);
            self.hits.push((r, Hit::Session));
        }
        for (k, (label, hit)) in [("Restart", Hit::Restart), ("Shut down", Hit::ShutDown)].iter().enumerate() {
            let lw = c.text_width(label, 13.0, false);
            let r = Rect::new(w - 24.0 - (k as f32 + 1.0) * 110.0 + 20.0, h - 56.0, 100.0f32.max(lw + 24.0), 34.0);
            c.fill_rrect(r, 17.0, if r.contains(self.mouse.0, self.mouse.1) { [255, 255, 255, 50] } else { [255, 255, 255, 24] });
            c.text(r.x + (r.w - lw) / 2.0, r.y + 22.0, label, 13.0, false, [255, 255, 255, 220]);
            self.hits.push((r, *hit));
        }
    }
    fn avatar(&self, c: &mut Canvas, cx: f32, cy: f32, r: f32, hue: f32, ini: &str) {
        let rect = Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r);
        c.soft_shadow(rect, r, 12.0, 0.45);
        c.vgradient_rrect(rect, r, hsl(hue, 0.55, 0.62), hsl(hue + 24.0, 0.6, 0.42));
        c.stroke_rrect(rect.inset(0.5), r, 1.4, [255, 255, 255, 110]);
        let fs = r * 0.72;
        let w = c.text_width(ini, fs, true);
        c.text(cx - w / 2.0, cy + fs * 0.35, ini, fs, true, [255, 255, 255, 255]);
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

#[cfg(test)]
mod tests {
    use super::*;
    use glass_auth::greetd::*;

    fn acct(name: &str, full: &str) -> Account {
        Account { name: name.into(), uid: 1000, gid: 1000, full_name: full.into(), home: format!("/home/{name}").into(), shell: "/bin/bash".into(), admin: false, groups: vec![] }
    }
    /// A connector that starts a fake greetd per attempt: user "ada", password "correct horse"; records the started command.
    fn fake(started: Arc<std::sync::Mutex<Vec<Vec<String>>>>) -> Connector {
        Arc::new(move || {
            let (a, mut b) = UnixStream::pair()?;
            let started = started.clone();
            std::thread::spawn(move || {
                let mut user = String::new();
                while let Ok(req) = read_msg::<_, Request>(&mut b) {
                    let resp = match req {
                        Request::CreateSession { username } => {
                            user = username;
                            Response::AuthMessage { auth_message_type: AuthMessageType::Secret, auth_message: "Password: ".into() }
                        }
                        Request::PostAuthMessageResponse { response } => {
                            if user == "ada" && response.as_deref() == Some("correct horse") {
                                Response::Success
                            } else {
                                Response::Error { error_type: ErrorType::AuthError, description: "Authentication failed".into() }
                            }
                        }
                        Request::StartSession { cmd, .. } => {
                            started.lock().unwrap().push(cmd);
                            Response::Success
                        }
                        Request::CancelSession => Response::Success,
                    };
                    if write_msg(&mut b, &resp).is_err() {
                        break;
                    }
                }
            });
            Ok(a)
        })
    }
    fn wait(g: &mut Greeter) {
        for _ in 0..500 {
            g.tick(16.0);
            if !g.busy() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("sign-in did not finish");
    }

    #[test]
    fn the_right_password_signs_in_and_starts_the_chosen_session() {
        let started = Arc::new(std::sync::Mutex::new(vec![]));
        let mut g = Greeter::new(vec![acct("ada", "Ada Lovelace")], vec![("GNOME".into(), "gnome-session".into()), ("Nacre".into(), "glass-start".into())], fake(started.clone()));
        assert_eq!(g.sessions[g.sess].0, "Nacre", "Nacre is the default choice when installed");
        g.type_text("correct horse");
        assert_eq!(g.typed_len(), 13);
        g.submit();
        wait(&mut g);
        assert!(g.done, "{:?}", g.msg);
        assert_eq!(started.lock().unwrap().as_slice(), [vec!["sh".to_string(), "-c".into(), "glass-start".into()]]);
        assert_eq!(g.typed_len(), 0, "the password is gone after the attempt");
    }
    #[test]
    fn a_wrong_password_shows_an_error_pauses_and_allows_a_retry() {
        let started = Arc::new(std::sync::Mutex::new(vec![]));
        let mut g = Greeter::new(vec![acct("ada", "Ada")], vec![("Nacre".into(), "glass-start".into())], fake(started.clone()));
        g.type_text("nope");
        g.submit();
        wait(&mut g);
        assert!(!g.done && g.fails == 1);
        assert_eq!(g.msg, Some(("Incorrect password".into(), true)));
        g.type_text("correct horse");
        assert_eq!(g.typed_len(), 0, "typing is paused right after a failure");
        for _ in 0..100 {
            g.tick(16.0);
        }
        g.type_text("correct horse");
        g.submit();
        wait(&mut g);
        assert!(g.done);
    }
    #[test]
    fn unreachable_greetd_is_reported_not_crashed() {
        let mut g = Greeter::new(vec![acct("ada", "Ada")], vec![("Nacre".into(), "x".into())], Arc::new(|| Err(io::Error::other("no socket"))));
        g.type_text("pw");
        g.submit();
        wait(&mut g);
        assert!(!g.done && g.msg.as_ref().is_some_and(|m| m.1 && m.0.contains("Cannot reach")), "{:?}", g.msg);
    }
    #[test]
    fn a_click_moves_the_cursor_in_the_password() {
        let mut g = Greeter::new(vec![acct("ada", "Ada"), acct("bob", "Bob")], vec![("A".into(), "a".into())], Arc::new(|| Err(io::Error::other("x"))));
        let mut c = Canvas::new(1280, 800);
        g.type_text("abcdef");
        g.draw(&mut c);
        let r = g.hits.iter().find(|(_, h)| *h == Hit::Password).unwrap().0;
        g.click(r.x + 22.0 + 3.0 * c.text_width("•", 22.0, false), r.y + r.h / 2.0);
        g.release();
        g.type_text("-");
        assert_eq!(g.pw, "abc-def");
        // Left and Right move in the words rather than changing who signs in
        g.edit(Key::Left, Mods::default());
        g.edit(Key::Delete, Mods::default());
        assert_eq!((g.pw.as_str(), g.sel), ("abcdef", 0));
        g.clear();
        g.edit(Key::Right, Mods::default());
        assert_eq!(g.sel, 1);
    }
    #[test]
    fn users_and_sessions_can_be_switched_and_switching_clears_the_password() {
        let mut g = Greeter::new(vec![acct("ada", "Ada Lovelace"), acct("bob", "Bob")], vec![("A".into(), "a".into()), ("B".into(), "b".into())], Arc::new(|| Err(io::Error::other("x"))));
        g.type_text("abc");
        g.next_user(1);
        assert_eq!((g.sel, g.typed_len()), (1, 0));
        g.next_user(1);
        assert_eq!(g.sel, 0, "wraps around");
        g.next_session();
        assert_eq!(g.sess, 1);
        g.next_session();
        assert_eq!(g.sess, 0);
        g.backspace();
        g.clear();
    }
    #[test]
    fn the_screen_draws_and_clicks_hit_the_right_things() {
        let mut g = Greeter::new(vec![acct("ada", "Ada Lovelace"), acct("bob", "Bob Builder")], vec![("Nacre".into(), "glass-start".into())], Arc::new(|| Err(io::Error::other("x"))));
        let mut c = Canvas::new(1280, 800);
        g.draw(&mut c);
        // click the second user's avatar, then Shut down
        let (r, _) = g.hits.iter().find(|(_, h)| *h == Hit::User(1)).copied().unwrap();
        g.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
        assert_eq!(g.sel, 1);
        let (r, _) = g.hits.iter().find(|(_, h)| *h == Hit::ShutDown).copied().unwrap();
        g.click(r.x + 5.0, r.y + 5.0);
        assert_eq!(g.power_request, Some("poweroff"));
        // something bright (the clock) is on screen
        let bright = c.pm.data().chunks_exact(4).filter(|p| p[0] > 230 && p[1] > 230 && p[2] > 230).count();
        assert!(bright > 500, "{bright}");
    }
}
