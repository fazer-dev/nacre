//! Notification pop-ups: drawing them, what a click on one does, and how they leave. A child module of `desktop`.
use super::*;

/// How long a pop-up takes to leave.
const LEAVE_MS: f32 = 240.0;

/// What a notification leads to when it is clicked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    /// The sending app asked to be told ("default" action): it then opens the message or page itself.
    pub action: bool,
    /// A web or file address named in the notification.
    pub link: Option<String>,
    /// The sending app's desktop entry (without ".desktop").
    pub desktop: String,
    /// It stays after being acted on.
    pub resident: bool,
}
impl Target {
    pub fn is_empty(&self) -> bool {
        !self.action && self.link.is_none() && self.desktop.is_empty()
    }
}

impl Desktop {
    /// The close button of pop-up `k`.
    pub fn toast_close_rect(&self, k: usize) -> Rect {
        let r = self.toast_rect(k);
        Rect::new(r.right() - 30.0, r.y + 8.0, 22.0, 22.0)
    }
    /// Take a pop-up away (reason as in the notification protocol: 1 timed out, 2 dismissed, 3 withdrawn). It slides
    /// out; with reduced motion it just goes.
    pub(super) fn dismiss_toast(&mut self, k: usize, reason: u32) {
        let Some(toast) = self.toasts.get_mut(k) else { return };
        if toast.leaving.is_some() {
            return;
        }
        toast.leaving = Some(0.0);
        let id = toast.ext_id;
        if self.tokens.reduced_motion {
            self.toasts.remove(k);
        }
        self.tell_closed(id, reason);
    }
    /// Age the pop-ups, let the finished ones go, and slide the rest into place.
    pub(super) fn step_toasts(&mut self, dt_ms: f32, instant: bool) {
        for t in self.toasts.iter_mut() {
            t.age += dt_ms;
            t.pos.step(dt_ms, instant);
            if let Some(gone) = t.leaving.as_mut() {
                *gone += dt_ms;
            }
        }
        for k in (0..self.toasts.len()).rev() {
            if self.toasts[k].leaving.is_none() && self.toasts[k].age >= self.toasts[k].ttl {
                self.dismiss_toast(k, 1);
            }
        }
        self.toasts.retain(|t| t.leaving.is_none_or(|gone| gone < LEAVE_MS));
        // the ones that stay close the gaps left by the ones leaving
        let mut slot = 0.0;
        for t in self.toasts.iter_mut().filter(|t| t.leaving.is_none()) {
            let want = slot * (TOAST_H + 10.0);
            t.lift = Some(match t.lift {
                Some(now) if !instant => now + (want - now) * (1.0 - (-dt_ms / 70.0).exp()),
                _ => want,
            });
            slot += 1.0;
        }
    }
    /// A click while the pointer is over a pop-up. True when it was one.
    pub(super) fn toast_click(&mut self, x: f32, y: f32) -> bool {
        let Some(k) = (0..self.toasts.len()).find(|&k| self.toasts[k].leaving.is_none() && self.toast_rect(k).contains(x, y)) else { return false };
        if self.toast_close_rect(k).contains(x, y) {
            self.dismiss_toast(k, 2);
            return true;
        }
        let (id, target, app) = (self.toasts[k].ext_id, self.toasts[k].target.clone(), self.toasts[k].app.clone());
        // only the close button puts one away; acting on it does too (unless its app wants it kept)
        if self.open_notification(id, &target, &app) && !target.resident {
            self.dismiss_toast(k, 2);
        }
        true
    }
    /// Go where a notification leads: tell its app (which opens the message or page), else open the address it names;
    /// either way the app's window comes forward, or the app is started.
    pub fn open_notification(&mut self, id: Option<u32>, target: &Target, app: &str) -> bool {
        let told = match (id, &self.notifyd) {
            (Some(id), Some(d)) if target.action => {
                d.invoke(id);
                true
            }
            _ => false,
        };
        let window = self.window_of_app(&target.desktop, app);
        if let Some((desk, wid)) = window {
            self.switch_desktop(desk);
            self.raise_window(wid);
        }
        if told {
            return true;
        }
        if let Some(link) = target.link.clone() {
            if let Some(path) = link.strip_prefix("file://").map(|_| glass_ui::mime::path_of(&link)) {
                self.events.push(ShellEvent::Launch { argv: vec![glass_ui::beside_program("glass-files"), "--select".into(), path.display().to_string()] });
                return true;
            }
            return self.open_url(&link);
        }
        if window.is_some() {
            return true;
        }
        let entry = self.installed.iter().find(|a| !target.desktop.is_empty() && a.id.trim_end_matches(".desktop").eq_ignore_ascii_case(&target.desktop));
        match entry.map(crate::apps::launch_argv) {
            Some(argv) => {
                self.events.push(ShellEvent::Launch { argv });
                true
            }
            None => false,
        }
    }
    /// An open window belonging to the sender, by its desktop entry or name: (virtual desktop, window), the current
    /// desktop first.
    fn window_of_app(&self, desktop: &str, app: &str) -> Option<(usize, u32)> {
        let same = |a: &str, b: &str| !b.is_empty() && (a.eq_ignore_ascii_case(b) || a.rsplit('.').next().is_some_and(|last| last.eq_ignore_ascii_case(b)));
        let theirs = |w: &&Window| !w.closing && matches!(w.app, AppKind::External(id) if self.externals.get(&id).is_some_and(|e| !e.app_id.is_empty() && (same(&e.app_id, desktop) || same(&e.app_id, app))));
        std::iter::once(self.cur_desk).chain(0..self.desktop_count()).find_map(|d| self.windows_on(d).iter().rev().find(theirs).map(|w| (d, w.id)))
    }
    pub(super) fn draw_toasts(&mut self, c: &mut Canvas, instant: bool) {
        let t = self.tokens.clone();
        for k in 0..self.toasts.len() {
            let e = if instant { 1.0 } else { self.toasts[k].pos.x };
            let gone = self.toasts[k].leaving.map_or(0.0, |g| (g / LEAVE_MS).clamp(0.0, 1.0));
            let mut r = self.toast_rect(k);
            // in from the right; out the same way, picking up speed and fading
            r.x += (1.0 - e) * 40.0 + gone * gone * (TOAST_W * 0.75);
            let over = self.toasts[k].leaving.is_none() && r.contains(self.ui.mx, self.ui.my);
            c.begin_layer(Rect::new(r.x - 4.0, r.y - 4.0, r.w + 8.0, r.h + 8.0), 1.0 - gone);
            c.soft_shadow(r, 16.0, 14.0, 0.6);
            c.glass(r, t.rad(16.0), &t);
            if over {
                c.fill_rrect(r, 16.0, t.wash(22));
            }
            c.fill_rrect(Rect::new(r.x + 12.0, r.y + 14.0, 4.0, r.h - 28.0), 2.0, t.accent);
            let (title, body) = (self.toasts[k].title.clone(), self.toasts[k].body.clone());
            let maxw = r.w - 28.0 - 16.0;
            // the first line gives way to the close button
            let top = maxw - 24.0;
            if self.toasts[k].app.is_empty() {
                let title = c.ellipsize(&title, 14.0, true, top);
                let body = c.ellipsize(&body, 13.0, false, maxw);
                c.text(r.x + 28.0, r.y + 28.0, &title, 14.0, true, t.text);
                c.text(r.x + 28.0, r.y + 50.0, &body, 13.0, false, t.text_dim);
            } else {
                // from another app: its name small above the summary
                let app = c.ellipsize(&self.toasts[k].app, 11.0, false, top);
                let title = c.ellipsize(&title, 14.0, true, top);
                let body = c.ellipsize(&body, 12.0, false, maxw);
                c.text(r.x + 28.0, r.y + 21.0, &app, 11.0, false, t.text_dim);
                c.text(r.x + 28.0, r.y + 39.0, &title, 14.0, true, t.text);
                c.text(r.x + 28.0, r.y + 57.0, &body, 12.0, false, t.text_dim);
            }
            let x = Rect::new(r.right() - 30.0, r.y + 8.0, 22.0, 22.0);
            let on = self.toasts[k].leaving.is_none() && x.contains(self.ui.mx, self.ui.my);
            if on || over {
                c.fill_circle(x.x + 11.0, x.y + 11.0, 11.0, t.wash(if on { 60 } else { 26 }));
            }
            let ink = if on { t.text } else { t.text_dim };
            for (a, b) in [((-3.6, -3.6), (3.6, 3.6)), ((-3.6, 3.6), (3.6, -3.6))] {
                c.polyline(&[(x.x + 11.0 + a.0, x.y + 11.0 + a.1), (x.x + 11.0 + b.0, x.y + 11.0 + b.1)], 1.7, ink);
            }
            c.end_layer();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::canvas::Canvas;

    #[test]
    fn notifications_open_where_they_lead_and_leave_smoothly() {
        let dir = std::env::temp_dir().join(format!("nacre-toasts-{}", std::process::id()));
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        let mut d = Desktop::new(1280, 800, Settings::default());
        let mut c = Canvas::new(1280, 800);
        let run = |d: &mut Desktop, c: &mut Canvas, ms: f32| {
            for _ in 0..(ms / 16.0) as usize + 1 {
                d.frame(16.0, c);
            }
        };
        let click = |d: &mut Desktop, c: &mut Canvas, r: Rect| {
            d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
            d.frame(16.0, c);
            d.pointer_button(true);
            d.frame(16.0, c);
            d.pointer_button(false);
            d.frame(16.0, c);
        };
        // a chat app's window, minimized
        let chat = d.open_external_for_test("com.discordapp.Discord", "Discord");
        run(&mut d, &mut c, 100.0);
        d.minimize_at(d.windows.len() - 1);
        d.notify("First", "one");
        d.notify("Second", "two");
        d.notify("Third", "three");
        run(&mut d, &mut c, 900.0);
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            d.pointer_move(d.toast_close_rect(1).x + 11.0, d.toast_close_rect(1).y + 11.0);
            d.frame(16.0, &mut c);
            c.save_png(&std::path::Path::new(&shots).join("toasts.png")).unwrap();
        }
        // the close button takes one away: it slides out while the one below moves up
        let below = d.toast_rect(2).y;
        let x = d.toast_close_rect(1);
        click(&mut d, &mut c, x);
        assert!(d.toasts.len() == 3 && d.toasts[1].leaving.is_some());
        run(&mut d, &mut c, 60.0);
        let mid = d.toast_rect(2).y;
        assert!(mid < below && mid > d.toast_rect(0).y + TOAST_H + 10.0, "on its way up: {mid} of {below}");
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            c.save_png(&std::path::Path::new(&shots).join("toasts-leaving.png")).unwrap();
        }
        run(&mut d, &mut c, 600.0);
        assert_eq!(d.toasts.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["First", "Third"]);
        // a click on one that leads nowhere leaves it there
        let body = { let r = d.toast_rect(0); Rect::new(r.x + 40.0, r.y + 40.0, 20.0, 10.0) };
        click(&mut d, &mut c, body);
        run(&mut d, &mut c, 400.0);
        assert_eq!(d.toasts.len(), 2);
        assert!((d.toast_rect(1).y - d.toast_rect(0).y - TOAST_H - 10.0).abs() < 1.0);
        assert_eq!(d.history.len(), 3, "closing keeps it in the list");
        d.toasts.clear();
        // one naming a web address opens it; the sender's window comes forward
        d.events.clear();
        d.installed = vec![];
        d.notify("Link", "see");
        let browser = crate::apps::DesktopApp { id: "browser.desktop".into(), name: "Browser".into(), argv: vec!["browser".into()], browser: true, ..Default::default() };
        d.installed = vec![browser];
        d.settings.default_browser = "browser.desktop".into();
        let target = Target { link: Some("https://example.org/page".into()), desktop: "com.discordapp.Discord".into(), ..Default::default() };
        d.set_notification_target(target.clone());
        run(&mut d, &mut c, 700.0);
        let body = { let r = d.toast_rect(0); Rect::new(r.x + 40.0, r.y + 40.0, 20.0, 10.0) };
        click(&mut d, &mut c, body);
        assert!(d.events.iter().any(|e| matches!(e, ShellEvent::Launch { argv } if argv.iter().any(|a| a == "https://example.org/page"))), "{:?}", d.events);
        assert!(d.windows.iter().any(|w| w.app == AppKind::External(chat) && !w.minimized), "its window came forward");
        run(&mut d, &mut c, 600.0);
        assert!(d.toasts.is_empty());
        // the list under the calendar leads there too
        d.events.clear();
        d.toggle_calendar();
        run(&mut d, &mut c, 700.0);
        let row = d.history_row_rect(0).expect("a row");
        click(&mut d, &mut c, row);
        assert!(d.events.iter().any(|e| matches!(e, ShellEvent::Launch { argv } if argv.iter().any(|a| a == "https://example.org/page"))), "{:?}", d.events);
        assert!(!d.calendar_open);
        // reduced motion: gone at once
        d.settings.reduced_motion = true;
        d.notify("Quick", "gone");
        run(&mut d, &mut c, 100.0);
        let x = d.toast_close_rect(0);
        click(&mut d, &mut c, x);
        assert!(d.toasts.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
