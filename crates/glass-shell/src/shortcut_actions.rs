//! Doing what a system shortcut says, taking a new combination for one, and the Settings page that lists them all.
use super::*;
use super::settings_ui::row_h;
use crate::media::Cmd as MediaCmd;
use glass_ui::shortcuts::{self, Combo, ACTIONS};

impl Desktop {
    /// Run a system shortcut's action (ids from `glass_ui::shortcuts`; "screenshot" is the session's to take).
    pub fn run_action(&mut self, id: &str) {
        match id {
            "launcher" => self.toggle_launcher(),
            "emoji" => self.toggle_emoji(),
            "search" => self.toggle_spotlight(),
            "quick-settings" => self.key_quick_settings(),
            "calendar" => {
                self.super_shortcut("n");
            }
            "overview" => {
                self.super_shortcut("tab");
            }
            "show-desktop" => {
                self.super_shortcut("d");
            }
            "dock-focus" => self.key_dock_focus(),
            "widgets" => {
                self.super_shortcut("w");
            }
            "new-note" => {
                self.super_shortcut("s");
            }
            "lock" => {
                self.super_shortcut("l");
            }
            "logout" => {
                if !self.input_captured() && !self.kiosk {
                    self.events.push(ShellEvent::Quit);
                }
            }
            "files" => {
                self.super_shortcut("e");
            }
            "settings" => {
                self.super_shortcut("i");
            }
            "task-manager" => self.open_task_manager(0),
            "clipboard" => self.open_clipboard(),
            "close" => self.key_close_window(),
            "fullscreen" => self.key_toggle_fullscreen(),
            "maximize" => self.key_toggle_maximize(),
            "minimize" => self.key_minimize_window(),
            "switcher" => self.key_switcher(true),
            "switcher-back" => self.key_switcher(false),
            "cycle" => self.key_cycle_window(),
            "snap-left" => self.key_snap_arrow('l'),
            "snap-right" => self.key_snap_arrow('r'),
            "snap-up" => self.key_snap_arrow('u'),
            "snap-down" => self.key_snap_arrow('d'),
            "move-left" => self.key_move_window(-24.0, 0.0),
            "move-right" => self.key_move_window(24.0, 0.0),
            "move-up" => self.key_move_window(0.0, -24.0),
            "move-down" => self.key_move_window(0.0, 24.0),
            "narrower" => self.key_resize_window(-24.0, 0.0),
            "wider" => self.key_resize_window(24.0, 0.0),
            "shorter" => self.key_resize_window(0.0, -24.0),
            "taller" => self.key_resize_window(0.0, 24.0),
            "desktop-previous" => {
                self.super_shortcut("desk-");
            }
            "desktop-next" => {
                self.super_shortcut("desk+");
            }
            "window-to-previous" => {
                self.super_shortcut("movedesk-");
            }
            "window-to-next" => {
                self.super_shortcut("movedesk+");
            }
            "volume-up" => self.key_volume(5),
            "volume-down" => self.key_volume(-5),
            "mute" => self.key_mute(),
            "brightness-up" => self.key_brightness(1),
            "brightness-down" => self.key_brightness(-1),
            "play-pause" => self.media_command(MediaCmd::PlayPause),
            "next-track" => self.media_command(MediaCmd::Next),
            "previous-track" => self.media_command(MediaCmd::Previous),
            other => {
                if let Some(n) = other.strip_prefix("desktop-").filter(|n| n.len() == 1) {
                    self.super_shortcut(n);
                }
            }
        }
    }
    pub fn recording_shortcut(&self) -> bool {
        self.recording.is_some()
    }
    /// The combination pressed while Settings was waiting for one. Escape alone gives up.
    pub fn record_shortcut(&mut self, combo: Combo) {
        let Some((id, add)) = self.recording.clone() else { return };
        if combo == (Combo { key: "Escape".into(), ..Default::default() }) {
            self.recording = None;
            return;
        }
        if !combo.allowed() {
            self.notify("That key is needed for typing", "Use it together with Super, Ctrl or Alt.");
            return;
        }
        self.recording = None;
        if let Some(from) = shortcuts::assign(&mut self.settings.shortcuts, &id, &combo, add) {
            let to = shortcuts::action(&id).map_or("", |a| a.title);
            self.notify("Shortcut moved", &format!("{} now does \"{to}\" instead of \"{from}\".", combo.text()));
        }
        self.settings_dirty = true;
    }
    pub(super) fn page_shortcuts(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        // leaving the page ends waiting
        let changes = self.settings.shortcuts.clone();
        let recording = self.recording.clone();
        let mut group = "";
        let mut start = None;
        let mut clear = None;
        let mut reset = None;
        for (n, a) in ACTIONS.iter().enumerate() {
            if a.group != group {
                group = a.group;
                self.caption(c, group);
                self.card(c, row_h() * ACTIONS.iter().filter(|x| x.group == group).count() as f32);
            }
            let keys = shortcuts::keys_of(&changes, a.id);
            let waiting = recording.as_ref().is_some_and(|r| r.0 == a.id);
            let text = if waiting {
                "Press the new keys (Esc cancels)…".to_string()
            } else if keys.is_empty() {
                "Off".to_string()
            } else {
                keys.iter().map(|k| k.text().replace('+', " + ")).collect::<Vec<_>>().join("   or   ")
            };
            let changed = changes.contains_key(a.id);
            let width = self.sp.w - if changed { 330.0 } else { 250.0 };
            let text = c.ellipsize(&text, 12.0, false, width.max(80.0));
            let r = self.row_begin(c, a.title, &text, row_h());
            if waiting {
                c.stroke_rrect(r.inset(3.0), 10.0, 2.0, t.accent);
            }
            let mut x = r.right() - 12.0;
            let mut button = |d: &mut Desktop, c: &mut Canvas, label: &str, name: String, w: f32, primary: bool| {
                x -= w;
                let b = Rect::new(x, r.y + (r.h - 30.0) / 2.0, w, 30.0);
                x -= 6.0;
                let id = d.nid();
                d.reg(&name, b);
                d.ui.button(c, &t, id, b, label, primary)
            };
            let _ = n;
            if button(self, c, "Off", format!("shortcut off:{}", a.id), 46.0, false) {
                clear = Some(a.id);
            }
            if button(self, c, "Add", format!("shortcut add:{}", a.id), 48.0, false) {
                start = Some((a.id, true));
            }
            if button(self, c, "Change", format!("shortcut change:{}", a.id), 72.0, waiting) {
                start = Some((a.id, false));
            }
            if changed && button(self, c, "Default", format!("shortcut default:{}", a.id), 70.0, false) {
                reset = Some(a.id);
            }
        }
        self.caption(c, "Fixed");
        self.card(c, row_h());
        self.row_info(c, "Switch to a text console", "Ctrl + Alt + F1 to F12");
        self.card(c, row_h());
        if self.row_button(c, "Restore every shortcut", "Back to the usual keys", "Restore all", false) {
            self.settings.shortcuts.clear();
            self.recording = None;
            self.settings_dirty = true;
        }
        if let Some((id, add)) = start {
            self.recording = Some((id.to_string(), add));
        }
        if let Some(id) = clear {
            self.settings.shortcuts.insert(id.to_string(), vec![]);
            self.recording = None;
            self.settings_dirty = true;
        }
        if let Some(id) = reset {
            // the usual keys come back, taken from whoever has them now
            self.settings.shortcuts.remove(id);
            let mine = shortcuts::keys_of(&self.settings.shortcuts, id);
            for (other, keys) in self.settings.shortcuts.iter_mut() {
                if other != id {
                    keys.retain(|k| Combo::parse(k).is_none_or(|c| !mine.contains(&c)));
                }
            }
            shortcuts::tidy(&mut self.settings.shortcuts);
            self.recording = None;
            self.settings_dirty = true;
        }
    }
}
