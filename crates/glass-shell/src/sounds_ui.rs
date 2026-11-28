//! The sounds of the desktop. Instead of every action remembering to make a noise, what changed since the last frame is
//! heard: windows coming and going, menus, desktops, locking, notifications, power, volume. Widgets ask for their own
//! (see `glass_ui::sound`). Also the "Interface sounds" part of Settings → Sound.
use super::*;
use super::settings_ui::row_h;
use glass_ui::sound::{self, Sfx, Wanted};

#[derive(Clone, Copy, PartialEq)]
struct Win {
    id: u32,
    minimized: bool,
    maximized: bool,
    snapped: bool,
}

/// What can be heard changing.
#[derive(Default)]
pub struct Heard {
    windows: Vec<Win>,
    launcher: bool,
    /// Pop-ups and overlays, one bit each.
    menus: u32,
    desk: usize,
    locked: bool,
    toasts: usize,
    switcher: Option<usize>,
    page: Option<usize>,
    charging: Option<bool>,
    volume: Option<(u8, bool)>,
    moving: bool,
    hover: Option<usize>,
}

impl Desktop {
    fn hear(&self) -> Heard {
        let menus = [self.qs_open, self.calendar_open, self.ctx.is_some(), self.dropdown.is_some(), self.emoji.is_some(), self.overview, self.widgets.edit, self.shortcut_dialog.is_some(), self.power_open];
        Heard {
            windows: self.windows.iter().filter(|w| !w.closing).map(|w| Win { id: w.id, minimized: w.minimized, maximized: w.restore.is_some() || w.fs_restore.is_some(), snapped: self.snapped.contains_key(&w.id) }).collect(),
            launcher: self.launcher_open,
            menus: menus.iter().enumerate().fold(0, |m, (i, on)| m | (u32::from(*on) << i)),
            desk: self.cur_desk,
            locked: self.locked,
            toasts: self.history.len(),
            switcher: self.switcher,
            page: self.windows.iter().rev().find(|w| !w.closing && w.app == AppKind::Settings).map(|w| w.page),
            charging: self.sys.battery.map(|b| b.1),
            volume: self.pending_volume.map(|p| (p.0, false)).or(self.sys.volume),
            moving: self.drag.is_some(),
            hover: self.dock_hover.iter().position(|h| h.target > 0.5),
        }
    }
    /// A press on something of the desktop's own (not bare wallpaper, not inside an application).
    pub(super) fn press_is_heard(&self) -> bool {
        let (x, y) = (self.ui.mx, self.ui.my);
        self.ui.clicked && !self.locked && (self.bar_contains(x, y) || self.launcher_open || self.qs_open || self.power_open || self.calendar_open || self.ctx.is_some() || self.emoji.is_some())
    }
    /// After a frame: cue what changed, then play.
    pub(super) fn sound_frame(&mut self, tapped: bool) {
        sound::configure(Wanted::from(&self.settings));
        let mut now = self.hear();
        // while a slider is held the volume sound waits: it is played once, for where it is let go
        if let (true, Some(before)) = (self.ui.active.is_some() && self.ui.down, self.heard.as_ref()) {
            now.volume = before.volume;
        }
        match self.heard.replace(now) {
            None => {
                if std::mem::take(&mut self.greet) {
                    sound::cue(Sfx::Startup);
                }
            }
            Some(before) => self.cue_changes(&before),
        }
        if tapped {
            sound::cue(Sfx::Tap);
        }
        sound::flush();
    }
    fn cue_changes(&self, was: &Heard) {
        let Some(now) = &self.heard else { return };
        if now.locked != was.locked {
            sound::cue(if now.locked { Sfx::Lock } else { Sfx::Unlock });
            return;
        }
        if now.desk != was.desk {
            sound::cue(Sfx::Desktop);
        }
        let mut snapped = false;
        for w in &now.windows {
            match was.windows.iter().find(|o| o.id == w.id) {
                None => sound::cue(Sfx::WindowOpen),
                Some(o) => {
                    if w.minimized != o.minimized {
                        sound::cue(if w.minimized { Sfx::Minimize } else { Sfx::Restore });
                    } else if w.snapped && !o.snapped {
                        snapped = true;
                        sound::cue(Sfx::Snap);
                    } else if w.maximized != o.maximized {
                        sound::cue(if w.maximized { Sfx::Maximize } else { Sfx::Unmaximize });
                    }
                }
            }
        }
        if was.windows.iter().any(|o| !now.windows.iter().any(|w| w.id == o.id)) {
            sound::cue(Sfx::WindowClose);
        }
        if now.launcher != was.launcher {
            sound::cue(if now.launcher { Sfx::LauncherOpen } else { Sfx::LauncherClose });
        }
        if now.menus & !was.menus != 0 {
            sound::cue(Sfx::MenuOpen);
        } else if was.menus & !now.menus != 0 {
            sound::cue(Sfx::MenuClose);
        }
        if now.toasts > was.toasts {
            // quiet while Do not disturb hides the pop-up
            if let Some(n) = self.history.last().filter(|_| !self.settings.dnd) {
                sound::cue(match n.title.as_str() {
                    "Screenshot saved" => Sfx::Screenshot,
                    "Emoji copied" => Sfx::Copy,
                    t if t.contains("failed") || t.contains("Could not") || t.contains("could not") => Sfx::Error,
                    _ => Sfx::Notify,
                });
            }
        }
        if now.switcher != was.switcher && now.switcher.is_some() {
            sound::cue(Sfx::Slide);
        }
        if let (Some(a), Some(b)) = (was.page, now.page) {
            if a != b {
                sound::cue(Sfx::Page);
            }
        }
        if let (Some(a), Some(b)) = (was.charging, now.charging) {
            if a != b {
                sound::cue(if b { Sfx::PlugIn } else { Sfx::Unplug });
            }
        }
        if let (Some(a), Some(b)) = (was.volume, now.volume) {
            if a != b {
                sound::cue(Sfx::Volume);
            }
        }
        if was.moving && !now.moving && !snapped {
            sound::cue(Sfx::Drop);
        }
        if now.hover != was.hover && now.hover.is_some() {
            sound::cue(Sfx::Hover);
        }
    }
    /// The interface-sound settings, at the top of Settings → Sound.
    pub(super) fn sound_settings(&mut self, c: &mut Canvas) {
        self.caption(c, "Interface sounds");
        self.card(c, row_h() * 6.0);
        let before = Wanted::from(&self.settings);
        let on = self.row_toggle(c, "Interface sounds", "Windows, menus, buttons, notifications and more", self.settings.sounds);
        self.settings.sounds = on;
        let v = self.row_slider(c, "Sound effect volume", &format!("{}%", (self.settings.sound_volume * 100.0).round()), self.settings.sound_volume * 100.0, 0.0, 100.0);
        if (v / 100.0 - self.settings.sound_volume).abs() > 0.001 {
            self.settings.sound_volume = v / 100.0;
        }
        let h = self.row_toggle(c, "Hover sounds", "A faint tick when the pointer reaches a taskbar item", self.settings.sound_hover);
        self.settings.sound_hover = h;
        let k = self.row_toggle(c, "Typing sounds", "A soft key sound as you type", self.settings.sound_typing);
        self.settings.sound_typing = k;
        // the only way into the Sound Studio
        if self.row_button(c, "Sound packs", "Design your own, switch single sounds off, export and import", "Sound Studio…", false) {
            self.events.push(ShellEvent::Launch { argv: vec![glass_ui::beside_program("glass-sound-studio")] });
        }
        const SAMPLES: [Sfx; 6] = [Sfx::LauncherOpen, Sfx::WindowOpen, Sfx::Notify, Sfx::Success, Sfx::Error, Sfx::Startup];
        if self.row_button(c, "Hear a sample", SAMPLES[self.sample % SAMPLES.len()].name(), "Play", false) {
            sound::configure(Wanted::from(&self.settings));
            sound::play(SAMPLES[self.sample % SAMPLES.len()]);
            self.sample += 1;
        }
        if Wanted::from(&self.settings) != before {
            self.settings_dirty = true;
        }
    }
}
