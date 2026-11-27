//! Screen sharing in the shell: the "Share your screen?" question, the always-visible "Sharing your screen · Stop" pill, and
//! feeding the desktop picture to the portal backend (see screencast.rs).
use super::*;

impl Desktop {
    /// Is the share question on screen (it owns the keyboard and pointer)?
    pub fn share_ask_open(&self) -> bool {
        self.share_ask.is_some()
    }
    pub fn is_sharing(&self) -> bool {
        !self.share_apps.is_empty()
    }
    /// Does the portal want the finished picture right now?
    pub fn screen_wanted(&self) -> bool {
        self.screencast.as_ref().is_some_and(|p| p.shared.wants_frames())
    }
    /// Hand the finished desktop picture (RGBA, `w` x `h`) to anyone watching; at most 30 times a second.
    pub fn offer_screen_frame(&mut self, w: u32, h: u32, rgba: &[u8]) {
        let Some(p) = &self.screencast else { return };
        if !p.shared.wants_frames() {
            *p.shared.size.lock().unwrap() = (w, h);
            return;
        }
        if self.share_last.elapsed() >= std::time::Duration::from_millis(30) {
            self.share_last = std::time::Instant::now();
            p.push_frame(w, h, rgba);
        }
    }
    pub(super) fn poll_screencast(&mut self) -> bool {
        let Some(p) = &self.screencast else { return false };
        let mut events = vec![];
        while let Some(e) = p.poll() {
            events.push(e);
        }
        let changed = !events.is_empty();
        for e in events {
            match e {
                crate::screencast::Event::Ask { id, app } => {
                    if self.share_ask.is_none() {
                        self.share_ask = Some((id, app));
                    } else {
                        self.share_queue.push((id, app));
                    }
                }
                crate::screencast::Event::Withdrawn(id) => {
                    self.share_queue.retain(|(i, _)| *i != id);
                    if self.share_ask.as_ref().is_some_and(|(i, _)| *i == id) {
                        self.share_ask = self.share_queue.pop();
                    }
                }
                crate::screencast::Event::Changed => {}
            }
        }
        self.share_apps = p.watching();
        changed
    }
    pub fn share_answer(&mut self, allow: bool) {
        if let Some((id, app)) = self.share_ask.take() {
            if let Some(p) = &self.screencast {
                p.respond(id, allow);
            }
            if allow {
                self.notify("Screen sharing started", &format!("{} can see your screen. Use Stop in the red pill at the top to end it.", pretty_app(&app)));
            }
            self.share_ask = (!self.share_queue.is_empty()).then(|| self.share_queue.remove(0));
        }
    }
    pub fn stop_sharing(&mut self) {
        if let Some(p) = &self.screencast {
            p.stop_all();
        }
        self.share_apps.clear();
    }
    /// The red pill with Stop: shown whenever an app is watching, over everything except the lock screen.
    pub(super) fn draw_share_indicator(&mut self, c: &mut Canvas) {
        if self.is_sharing() && !self.locked {
            let label = if self.share_apps.len() == 1 { format!("Sharing your screen with {}", pretty_app(&self.share_apps[0])) } else { format!("Sharing your screen with {} apps", self.share_apps.len()) };
            let lw = c.text_width(&label, 12.5, true);
            let screen = self.primary();
            let pill = Rect::new(screen.x + (screen.w - (lw + 100.0)) / 2.0, screen.y + 8.0, lw + 100.0, 30.0);
            // a layer of its own (with room for the shadow), so the GPU renderer shows it
            c.begin_layer(Rect::new(pill.x - 20.0, screen.y, pill.w + 40.0, 68.0), 1.0);
            c.soft_shadow(pill, 15.0, 10.0, 0.5);
            c.fill_rrect(pill, 15.0, [200, 40, 48, 235]);
            c.fill_circle(pill.x + 15.0, pill.y + 15.0, 4.0, [255, 255, 255, 255]);
            c.text(pill.x + 28.0, pill.y + 20.0, &label, 12.5, true, [255, 255, 255, 255]);
            let stop = Rect::new(pill.right() - 62.0, pill.y + 4.0, 56.0, 22.0);
            self.reg_crop("share stop", stop);
            c.fill_rrect(stop, 11.0, [255, 255, 255, 235]);
            let sw = c.text_width("Stop", 12.0, true);
            c.text(stop.x + (stop.w - sw) / 2.0, stop.y + 15.5, "Stop", 12.0, true, [170, 20, 30, 255]);
            if stop.contains(self.ui.mx, self.ui.my) && self.ui.clicked && !self.input_captured() {
                self.ui.clicked = false;
                self.stop_sharing();
            }
            c.end_layer();
            self.settings_busy = true;
        }
    }
    /// The question an app's request opens (the caller gives it a full-screen layer).
    pub(super) fn draw_share_question(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let Some((_, app)) = self.share_ask.clone() else { return };
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 150]);
        let screen = self.primary();
        let card = Rect::new(screen.x + (screen.w - 440.0) / 2.0, screen.y + (screen.h - 250.0) / 2.0, 440.0, 250.0);
        c.soft_shadow(card, 22.0, 28.0, 0.8);
        c.glass(card, t.rad(22.0), &t);
        c.fill_circle(card.x + 44.0, card.y + 52.0, 20.0, [200, 40, 48, 255]);
        c.fill_rrect(Rect::new(card.x + 33.0, card.y + 44.0, 22.0, 14.0), 3.0, [255, 255, 255, 255]);
        c.fill_rrect(Rect::new(card.x + 39.0, card.y + 60.0, 10.0, 2.5), 1.0, [255, 255, 255, 255]);
        c.text(card.x + 78.0, card.y + 48.0, "Share your screen?", 19.0, true, t.text);
        let who = pretty_app(&app);
        let l1 = c.ellipsize(&format!("{who} wants to see everything on your screen."), 13.5, false, card.w - 104.0);
        c.text(card.x + 78.0, card.y + 70.0, &l1, 13.5, false, t.text_dim);
        for (i, line) in ["It will see windows, notifications and anything you type", "on screen, until you press Stop in the red pill at the top.", "Only share with apps and people you trust."].iter().enumerate() {
            c.text(card.x + 28.0, card.y + 112.0 + i as f32 * 20.0, line, 13.0, false, t.text);
        }
        let deny = Rect::new(card.x + 28.0, card.bottom() - 62.0, 190.0, 40.0);
        let allow = Rect::new(card.right() - 28.0 - 190.0, card.bottom() - 62.0, 190.0, 40.0);
        self.reg_crop("share deny", deny);
        self.reg_crop("share allow", allow);
        let d = self.ui.button(c, &t, 9960, deny, "Don't share", false);
        let a = self.ui.button(c, &t, 9961, allow, "Share my screen", true);
        if d {
            self.share_answer(false);
        } else if a {
            self.share_answer(true);
        }
        self.settings_busy = true;
    }
}

/// "org.mozilla.firefox" -> "Firefox"; "" -> "An app".
fn pretty_app(id: &str) -> String {
    let last = id.trim_end_matches(".desktop").rsplit('.').next().unwrap_or(id);
    if last.is_empty() {
        return "An app".into();
    }
    let mut cs = last.chars();
    cs.next().map(|f| f.to_uppercase().collect::<String>() + cs.as_str()).unwrap_or_default()
}
