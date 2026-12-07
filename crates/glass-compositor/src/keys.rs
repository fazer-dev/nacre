//! Keyboard handling for every frontend (the display session and the nested window): keymap translation through the
//! seat's xkb state, the shell's shortcuts, sticky notes, and text for the shell's own fields. Hosted apps get
//! everything that is not a shell shortcut.
use super::*;
use glass_ui::edit::{Key as EditKey, Mods};
use glass_ui::shortcuts::{self, Changes, Combo};
use smithay::input::keyboard::{keysyms as ks, Keysym, ModifiersState};

/// What a key press means to the shell.
#[derive(Clone, Debug, PartialEq)]
pub enum Dec {
    /// A system shortcut (an id from `glass_ui::shortcuts`).
    Action(&'static str),
    /// Settings is waiting for a new shortcut: this is it.
    Record(Combo),
    /// Plain key for the shell's own widgets (launcher search, Notes, Tab navigation, ...).
    Text { sym: u32, ch: Option<char>, ctrl: bool, shift: bool },
    /// A key for the sticky note being edited.
    Edit { sym: u32, ch: Option<char>, ctrl: bool, shift: bool, alt: bool },
    /// A modifier or an unused combination: nothing to do.
    Nothing,
}

struct Ctx<'a> {
    pressed: bool,
    goes_to_client: bool,
    logo: bool,
    locked: bool,
    kiosk: bool,
    /// A sticky note is being typed in.
    editing: bool,
    /// Settings is waiting for a new shortcut.
    recording: bool,
    changes: &'a Changes,
}

/// A key's name as shortcuts write it, from its symbol without Shift.
fn key_name(sym: Keysym) -> Option<String> {
    let name = match sym.raw() {
        ks::KEY_Left => "Left",
        ks::KEY_Right => "Right",
        ks::KEY_Up => "Up",
        ks::KEY_Down => "Down",
        ks::KEY_space => "Space",
        ks::KEY_Tab | ks::KEY_ISO_Left_Tab => "Tab",
        ks::KEY_Escape => "Escape",
        ks::KEY_Return | ks::KEY_KP_Enter => "Return",
        ks::KEY_BackSpace => "BackSpace",
        ks::KEY_Delete => "Delete",
        ks::KEY_Insert => "Insert",
        ks::KEY_Home => "Home",
        ks::KEY_End => "End",
        ks::KEY_Page_Up => "PageUp",
        ks::KEY_Page_Down => "PageDown",
        ks::KEY_Print | ks::KEY_Sys_Req => "Print",
        ks::KEY_period => "Period",
        ks::KEY_comma => "Comma",
        ks::KEY_slash => "Slash",
        ks::KEY_minus => "Minus",
        ks::KEY_equal => "Equal",
        ks::KEY_grave => "Grave",
        ks::KEY_semicolon => "Semicolon",
        ks::KEY_apostrophe => "Apostrophe",
        ks::KEY_bracketleft => "BracketLeft",
        ks::KEY_bracketright => "BracketRight",
        ks::KEY_backslash => "Backslash",
        ks::KEY_XF86AudioRaiseVolume => "VolumeUp",
        ks::KEY_XF86AudioLowerVolume => "VolumeDown",
        ks::KEY_XF86AudioMute => "Mute",
        ks::KEY_XF86MonBrightnessUp => "BrightnessUp",
        ks::KEY_XF86MonBrightnessDown => "BrightnessDown",
        ks::KEY_XF86AudioPlay | ks::KEY_XF86AudioPause => "Play",
        ks::KEY_XF86AudioNext => "Next",
        ks::KEY_XF86AudioPrev => "Previous",
        raw @ ks::KEY_F1..=ks::KEY_F12 => return Some(format!("F{}", raw - ks::KEY_F1 + 1)),
        _ => {
            let c = sym.key_char()?;
            return (!c.is_control() && !c.is_whitespace()).then(|| c.to_uppercase().collect());
        }
    };
    Some(name.to_string())
}

fn decide(c: &Ctx, mods: &ModifiersState, sym: Keysym, plain: Keysym) -> FilterResult<Dec> {
    let raw = sym.raw();
    let is_mod = matches!(raw, ks::KEY_Shift_L | ks::KEY_Shift_R | ks::KEY_Control_L | ks::KEY_Control_R | ks::KEY_Alt_L | ks::KEY_Alt_R | ks::KEY_Super_L | ks::KEY_Super_R | ks::KEY_Meta_L | ks::KEY_Meta_R | ks::KEY_Caps_Lock | ks::KEY_Num_Lock);
    if !c.pressed {
        // releases go to the focused app unless a shell shortcut consumed the press
        return if c.goes_to_client { FilterResult::Forward } else { FilterResult::Intercept(Dec::Nothing) };
    }
    let shell = |d: Dec| FilterResult::Intercept(d);
    if c.kiosk {
        // a kiosk session (the login screen): every key belongs to the one app; no shell shortcut exists
        return if c.goes_to_client { FilterResult::Forward } else { shell(Dec::Nothing) };
    }
    let combo = key_name(plain).map(|key| Combo { logo: c.logo, ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, key });
    if c.recording && !c.locked {
        return shell(match combo {
            Some(combo) if !is_mod => Dec::Record(combo),
            _ => Dec::Nothing,
        });
    }
    let action = combo.as_ref().and_then(|combo| shortcuts::lookup(c.changes, combo).map(|a| (a, combo)));
    if c.locked {
        // the screen is locked: only typing the password (and the sound, brightness and music keys) does anything;
        // nothing is forwarded to a client
        return match action {
            Some((a, _)) if a.when_locked => shell(Dec::Action(a.id)),
            _ if is_mod || mods.alt || c.logo => shell(Dec::Nothing),
            _ => shell(Dec::Text { sym: raw, ch: sym.key_char(), ctrl: false, shift: mods.shift }),
        };
    }
    if let Some((a, combo)) = action {
        // keys applications use themselves are theirs when one has the keyboard; a note keeps all but a few
        let apps = c.goes_to_client && combo.belongs_to_apps();
        let note = c.editing && !combo.works_while_typing();
        if !apps && !note {
            return shell(Dec::Action(a.id));
        }
    }
    if c.editing && !is_mod {
        return shell(Dec::Edit { sym: raw, ch: sym.key_char(), ctrl: mods.ctrl, shift: mods.shift, alt: mods.alt });
    }
    if c.goes_to_client {
        FilterResult::Forward
    } else if is_mod {
        shell(Dec::Nothing)
    } else {
        shell(Dec::Text { sym: raw, ch: sym.key_char(), ctrl: mods.ctrl, shift: mods.shift })
    }
}

/// A key symbol as the text editor knows it.
fn edit_key(sym: u32, ch: Option<char>) -> Option<EditKey> {
    Some(match sym {
        ks::KEY_Up | ks::KEY_KP_Up => EditKey::Up,
        ks::KEY_Down | ks::KEY_KP_Down => EditKey::Down,
        ks::KEY_Left | ks::KEY_KP_Left => EditKey::Left,
        ks::KEY_Right | ks::KEY_KP_Right => EditKey::Right,
        ks::KEY_Home | ks::KEY_KP_Home => EditKey::Home,
        ks::KEY_End | ks::KEY_KP_End => EditKey::End,
        ks::KEY_Page_Up | ks::KEY_KP_Page_Up => EditKey::PageUp,
        ks::KEY_Page_Down | ks::KEY_KP_Page_Down => EditKey::PageDown,
        ks::KEY_Return | ks::KEY_KP_Enter => EditKey::Enter,
        ks::KEY_BackSpace => EditKey::Backspace,
        ks::KEY_Delete | ks::KEY_KP_Delete => EditKey::Delete,
        ks::KEY_Insert | ks::KEY_KP_Insert => EditKey::Insert,
        ks::KEY_Escape => EditKey::Escape,
        ks::KEY_Tab | ks::KEY_ISO_Left_Tab => EditKey::Tab,
        _ => EditKey::Char(ch.filter(|c| !c.is_control())?),
    })
}

/// What a window on another desktop knows about a key that a raw device does not.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostKey<'a> {
    /// The text the host's keyboard layout makes of it (dead keys and compose included).
    pub text: Option<&'a str>,
    /// An automatic repeat of a held key. Applications repeat keys themselves and must not get it.
    pub repeat: bool,
}

impl Compositor {
    /// A raw key event (Linux evdev code, e.g. KEY_A = 30).
    pub fn key_event(&mut self, evdev: u32, pressed: bool) {
        self.key_input(evdev, pressed, None);
    }
    /// The nested window lost the keyboard: let go of the keys it was holding, without acting on them.
    pub fn release_keys(&mut self, held: impl IntoIterator<Item = u32>) {
        self.logo_used = true;
        for code in held {
            self.key_input(code, false, None);
        }
    }
    /// A key from a raw device (`host`: none) or from a window on another desktop.
    pub fn key_input(&mut self, evdev: u32, pressed: bool, host: Option<HostKey>) {
        self.dirty = true;
        let Some(kbd) = self.state.seat.get_keyboard() else { return };
        let t = self.state.time_ms();
        // the key that wakes a dark screen does nothing else
        if pressed && self.desktop.wake() {
            return;
        }
        self.desktop.note_activity();
        let changes = self.desktop.settings.shortcuts.clone();
        let ctx = Ctx { pressed, goes_to_client: self.keyboard_goes_to_client() && self.desktop.dock_focus.is_none(), logo: self.logo_down, locked: self.desktop.input_captured(), kiosk: self.desktop.kiosk, editing: self.desktop.note_wants_keys(), recording: self.desktop.recording_shortcut(), changes: &changes };
        if host.is_some_and(|h| h.repeat) && ctx.goes_to_client {
            return;
        }
        let repeated = host.is_some_and(|h| h.repeat);
        // the host's text for this key, if it is something typed
        let typed = host.and_then(|h| h.text).filter(|t| !t.is_empty() && !t.chars().any(char::is_control));
        let st = if pressed { KeyState::Pressed } else { KeyState::Released };
        let mut seen_sym = 0u32;
        let dec = kbd.input(&mut self.state, Keycode::new(evdev + 8), st, SERIAL_COUNTER.next_serial(), t, |_, mods, h| {
            seen_sym = h.modified_sym().raw();
            // the key's own symbol, whatever Shift makes of it ("1", not "!")
            let plain = h.raw_latin_sym_or_raw_current_sym().unwrap_or_else(|| h.modified_sym());
            decide(&ctx, mods, h.modified_sym(), plain)
        });
        // the typing sound (when wanted): letters, Enter and Backspace, in any application
        if pressed && !self.desktop.locked && ((0x20..0xfd00).contains(&seen_sym) || seen_sym >= 0x0100_0000 || seen_sym == 0xff0d || seen_sym == 0xff08) {
            glass_ui::sound::play(glass_ui::sound::Sfx::Key);
        }
        let is_logo = matches!(seen_sym, ks::KEY_Super_L | ks::KEY_Super_R);
        let is_alt = matches!(seen_sym, ks::KEY_Alt_L | ks::KEY_Alt_R);
        // modifier bookkeeping: tap Super = launcher; releasing Alt commits the Alt+Tab choice
        if is_logo {
            if pressed {
                self.logo_down = true;
                self.logo_used = false;
            } else {
                self.logo_down = false;
                // Super tapped by itself is a shortcut of its own
                if !self.logo_used {
                    let tap = Combo { logo: true, ..Default::default() };
                    if self.desktop.recording_shortcut() {
                        self.desktop.record_shortcut(tap);
                    } else if let Some(a) = shortcuts::lookup(&changes, &tap).filter(|_| !self.desktop.input_captured() && !self.desktop.kiosk) {
                        self.run_action(a.id);
                    }
                }
            }
        } else if pressed && self.logo_down {
            self.logo_used = true;
        }
        if is_alt && !pressed && self.desktop.switcher.is_some() {
            self.desktop.switcher_commit();
        }
        if !pressed && !is_logo {
            self.desktop.note_key_release();
        }
        let Some(dec) = dec else { return };
        match dec {
            Dec::Action(a) => {
                // held keys repeat only what makes sense repeated
                if !repeated || matches!(a, "volume-up" | "volume-down" | "brightness-up" | "brightness-down" | "move-left" | "move-right" | "move-up" | "move-down" | "narrower" | "wider" | "shorter" | "taller") {
                    self.run_action(a);
                }
                return;
            }
            Dec::Record(combo) => return self.desktop.record_shortcut(combo),
            _ => {}
        }
        let d = &mut self.desktop;
        match dec {
            Dec::Action(_) | Dec::Record(_) | Dec::Nothing => {}
            Dec::Edit { sym, ch, ctrl, shift, alt } => {
                let ch = typed.filter(|_| !ctrl).and_then(|t| t.chars().next()).or(ch);
                if let Some(key) = edit_key(sym, ch) {
                    let m = Mods { ctrl, shift, alt };
                    d.note_key(key, m);
                    // a host window sends its own repeats
                    if host.is_none() {
                        d.note_key_hold(key, m);
                    }
                }
            }
            Dec::Text { sym, ch, ctrl, shift } => {
                d.set_key_mods(Mods { ctrl, shift, alt: false });
                match sym {
                    ks::KEY_BackSpace => d.key_backspace(),
                    ks::KEY_Tab => d.key_tab(),
                    ks::KEY_Return | ks::KEY_KP_Enter => d.key_enter(),
                    ks::KEY_Escape => d.key_escape(),
                    ks::KEY_Up => d.key_up(),
                    ks::KEY_Down => d.key_down(),
                    ks::KEY_Left => d.key_left(),
                    ks::KEY_Right => d.key_right(),
                    ks::KEY_Home => d.key_home(),
                    ks::KEY_End => d.key_end(),
                    ks::KEY_Delete | ks::KEY_KP_Delete => d.key_delete(),
                    ks::KEY_space => d.key_text(" "),
                    _ => {
                        if ctrl && ch.map(|c| c.eq_ignore_ascii_case(&'s')).unwrap_or(false) {
                            d.key_save();
                        } else if let Some(c) = ch.filter(|c| ctrl && matches!(c.to_ascii_lowercase(), 'a' | 'c' | 'x' | 'v')) {
                            // select all, copy, cut and paste in the desktop's own text boxes
                            d.key_chord(c);
                        } else if let Some(t) = typed.filter(|_| !ctrl) {
                            d.key_text(t);
                        } else if let Some(c) = ch.filter(|c| !c.is_control()) {
                            d.key_text(&c.to_string());
                        }
                    }
                }
            }
        }
    }
    fn run_action(&mut self, id: &str) {
        if id == "screenshot" {
            self.shot_request = Some(ShotKind::Whole);
        } else if id == "record" {
            self.toggle_recording();
        } else if id == "snip" {
            self.shot_request = Some(ShotKind::Choose);
        } else {
            self.desktop.run_action(id);
        }
    }
    /// Current pointer position in screen pixels.
    pub fn pointer_position(&self) -> (f32, f32) {
        self.last_ptr
    }
    /// Start recording the screen to ~/Videos, or finish the recording in progress.
    pub fn toggle_recording(&mut self) {
        if let Some(r) = self.recorder.take() {
            self.desktop.recording_secs = None;
            let name = r.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let _ = match r.stop() {
                Ok(_) => self.desktop.notify("Screen recording saved", &name),
                Err(e) => self.desktop.notify("The recording could not be finished", &e),
            };
            self.dirty = true;
            return;
        }
        if !record::available() {
            let _ = self.desktop.notify("Recording needs ffmpeg", "Install it (sudo pacman -S ffmpeg), then press the keys again.");
            return;
        }
        let (w, h) = (self.canvas.width() as u32, self.canvas.height() as u32);
        let dir = std::env::var("XDG_VIDEOS_DIR").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join("Videos"));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        match record::Recorder::start(&dir.join(format!("Nacre-{}.mp4", now.as_secs())), w, h, "ffmpeg") {
            Ok(r) => {
                self.recorder = Some(r);
                self.desktop.recording_secs = Some(0);
                let _ = self.desktop.notify("Recording the screen", "Press the same keys again to stop");
            }
            Err(e) => {
                let _ = self.desktop.notify("The recording could not start", &e);
            }
        }
        self.dirty = true;
    }
    /// A screen recording is going on.
    pub fn recording(&self) -> bool {
        self.recorder.is_some()
    }
    /// Is the next picture of the screen wanted for the recording now?
    pub fn recording_due(&self) -> bool {
        self.recorder.as_ref().is_some_and(|r| r.due())
    }
    /// The screen (RGBA, `w` × `h`) for the recording.
    pub fn record_frame(&mut self, w: u32, h: u32, frame: &[u8]) {
        if let Some(r) = self.recorder.as_mut().filter(|r| r.size() == (w, h)) {
            r.frame(frame.to_vec());
        }
    }
    /// A touchpad swipe with `fingers` fingers ended after moving (`dx`, `dy`): the desktop it asks for.
    pub fn swipe(&mut self, fingers: u32, dx: f64, dy: f64) {
        if self.desktop.input_captured() {
            return;
        }
        if let Some(id) = crate::swipe_action(fingers, dx, dy) {
            self.desktop.note_activity();
            self.desktop.run_action(id);
            self.dirty = true;
        }
    }
    /// Once after a screenshot key was pressed: what is wanted of the next whole picture of the screen (the display
    /// backend reads it and hands it to `deliver_shot`).
    pub fn take_screenshot_request(&mut self) -> Option<ShotKind> {
        self.shot_request.take()
    }
    /// The screen as `frame` (RGBA, `w` × `h`): kept whole, or frozen for choosing what to keep.
    pub fn deliver_shot(&mut self, kind: ShotKind, w: u32, h: u32, frame: &[u8]) {
        let Some(mut pm) = tiny_skia::Pixmap::new(w, h) else { return };
        if pm.data().len() != frame.len() {
            return;
        }
        pm.data_mut().copy_from_slice(frame);
        match kind {
            ShotKind::Whole => self.finish_shot(pm),
            ShotKind::Choose => {
                self.desktop.begin_snip(pm);
                self.dirty = true;
            }
        }
    }
    /// Save a picture of the screen to Pictures and put it on the clipboard.
    pub fn finish_shot(&mut self, pm: tiny_skia::Pixmap) {
        let dir = glass_shell::desktop::pictures_dir();
        let _ = std::fs::create_dir_all(&dir);
        // (to the millisecond: two pictures in a second are two files)
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let name = format!("Nacre-{}-{:03}.png", now.as_secs(), now.subsec_millis());
        let path = dir.join(&name);
        let png = match pm.encode_png() {
            Ok(p) => p,
            Err(e) => return eprintln!("screenshot: {e}"),
        };
        let saved = std::fs::write(&path, &png);
        let parts: std::sync::Arc<glass_shell::desktop::clip_ui::Parts> = std::sync::Arc::new(vec![("image/png".to_string(), std::sync::Arc::new(png))]);
        self.state.offer(parts.clone());
        self.remember(parts);
        match saved {
            Ok(()) => {
                println!("screenshot: {}", path.display());
                self.desktop.notify("Screenshot saved", &format!("{name}, and copied to the clipboard"));
            }
            Err(e) => {
                eprintln!("screenshot: {}: {e}", path.display());
                self.desktop.notify("Screenshot copied", "It could not be saved to Pictures");
            }
        }
        self.dirty = true;
    }
}
