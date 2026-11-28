//! Keyboard handling for every frontend (the display session and the nested window): keymap translation through the
//! seat's xkb state, the shell's shortcuts, sticky notes, and text for the shell's own fields. Hosted apps get
//! everything that is not a shell shortcut.
use super::*;
use glass_ui::edit::{Key as EditKey, Mods};
use smithay::input::keyboard::{keysyms as ks, Keysym, ModifiersState};

/// What a key press means to the shell.
#[derive(Clone, Debug, PartialEq)]
pub enum Dec {
    Launcher,
    Fullscreen,
    Maximize,
    Minimize,
    DockFocus,
    QuickSettings,
    Cycle,
    Switcher(bool),
    CloseWindow,
    Move(f32, f32),
    Resize(f32, f32),
    SnapArrow(char),
    Super(String),
    Volume(i32),
    Mute,
    Brightness(i32),
    /// Play/pause, next or previous for the music player.
    Media(glass_shell::media::Cmd),
    Screenshot,
    TaskManager,
    /// Plain key for the shell's own widgets (launcher search, Notes, Tab navigation, ...).
    Text { sym: u32, ch: Option<char>, ctrl: bool },
    /// A key for the sticky note being edited.
    Edit { sym: u32, ch: Option<char>, ctrl: bool, shift: bool, alt: bool },
    /// A modifier or an unused combination: nothing to do.
    Nothing,
}

struct Ctx {
    pressed: bool,
    goes_to_client: bool,
    logo: bool,
    locked: bool,
    kiosk: bool,
    /// A sticky note is being typed in.
    editing: bool,
}

fn decide(c: &Ctx, mods: &ModifiersState, sym: Keysym) -> FilterResult<Dec> {
    let raw = sym.raw();
    let ch = sym.key_char().map(|c| c.to_ascii_lowercase());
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
    if c.locked {
        // the screen is locked: only typing the password (and volume/brightness keys) does anything; nothing is
        // forwarded to a client and no shortcut works
        return match raw {
            ks::KEY_XF86AudioRaiseVolume => shell(Dec::Volume(5)),
            ks::KEY_XF86AudioLowerVolume => shell(Dec::Volume(-5)),
            ks::KEY_XF86AudioMute => shell(Dec::Mute),
            ks::KEY_XF86AudioPlay | ks::KEY_XF86AudioPause => shell(Dec::Media(glass_shell::media::Cmd::PlayPause)),
            ks::KEY_XF86AudioNext => shell(Dec::Media(glass_shell::media::Cmd::Next)),
            ks::KEY_XF86AudioPrev => shell(Dec::Media(glass_shell::media::Cmd::Previous)),
            ks::KEY_XF86MonBrightnessUp => shell(Dec::Brightness(1)),
            ks::KEY_XF86MonBrightnessDown => shell(Dec::Brightness(-1)),
            _ if is_mod || mods.alt || c.logo => shell(Dec::Nothing),
            _ => shell(Dec::Text { sym: raw, ch: sym.key_char(), ctrl: false }),
        };
    }
    if c.logo {
        let d = match raw {
            // Super+Alt+arrows move the window, with Shift resize it (works whatever has the keyboard)
            ks::KEY_Left | ks::KEY_Right | ks::KEY_Up | ks::KEY_Down if mods.alt => Some(window_arrow(raw, mods.shift)),
            ks::KEY_Left if mods.ctrl => Some(Dec::Super(if mods.shift { "movedesk-" } else { "desk-" }.into())),
            ks::KEY_Right if mods.ctrl => Some(Dec::Super(if mods.shift { "movedesk+" } else { "desk+" }.into())),
            ks::KEY_Tab => Some(Dec::Super("tab".into())),
            ks::KEY_Left => Some(Dec::SnapArrow('l')),
            ks::KEY_Right => Some(Dec::SnapArrow('r')),
            ks::KEY_Up => Some(Dec::SnapArrow('u')),
            ks::KEY_Down => Some(Dec::SnapArrow('d')),
            ks::KEY_space => Some(Dec::Launcher),
            _ => match ch {
                Some('f') => Some(Dec::Fullscreen),
                Some(l) if "deianlstw12345678".contains(l) => Some(Dec::Super(l.to_string())),
                _ => None,
            },
        };
        if let Some(d) = d {
            return shell(d);
        }
    }
    if c.editing && !is_mod {
        // everything but the window switcher, function, media and screenshot keys belongs to the note
        let shell_key = (ks::KEY_F1..=ks::KEY_F12).contains(&raw)
            || (mods.alt && matches!(raw, ks::KEY_Tab | ks::KEY_ISO_Left_Tab))
            || (mods.ctrl && mods.shift && raw == ks::KEY_Escape)
            || matches!(raw, ks::KEY_Print | ks::KEY_XF86AudioPlay | ks::KEY_XF86AudioPause | ks::KEY_XF86AudioNext | ks::KEY_XF86AudioPrev | ks::KEY_XF86AudioRaiseVolume | ks::KEY_XF86AudioLowerVolume | ks::KEY_XF86AudioMute | ks::KEY_XF86MonBrightnessUp | ks::KEY_XF86MonBrightnessDown);
        if !shell_key {
            return shell(Dec::Edit { sym: raw, ch: sym.key_char(), ctrl: mods.ctrl, shift: mods.shift, alt: mods.alt });
        }
    }
    // Keys that applications use themselves (rename, find next, the command palette, closing a tab, history) are the
    // focused application's; the shell takes them only when no application has the keyboard.
    if c.goes_to_client {
        let function = matches!(raw, ks::KEY_F1 | ks::KEY_F2 | ks::KEY_F3 | ks::KEY_F4) && !(mods.alt && raw == ks::KEY_F4);
        let arrow = mods.alt && matches!(raw, ks::KEY_Left | ks::KEY_Right | ks::KEY_Up | ks::KEY_Down);
        let close_tab = mods.ctrl && ch == Some('w');
        if function || arrow || close_tab {
            return FilterResult::Forward;
        }
    }
    match raw {
        ks::KEY_XF86AudioRaiseVolume => return shell(Dec::Volume(5)),
        ks::KEY_XF86AudioLowerVolume => return shell(Dec::Volume(-5)),
        ks::KEY_XF86AudioMute => return shell(Dec::Mute),
        ks::KEY_XF86AudioPlay | ks::KEY_XF86AudioPause => return shell(Dec::Media(glass_shell::media::Cmd::PlayPause)),
        ks::KEY_XF86AudioNext => return shell(Dec::Media(glass_shell::media::Cmd::Next)),
        ks::KEY_XF86AudioPrev => return shell(Dec::Media(glass_shell::media::Cmd::Previous)),
        ks::KEY_XF86MonBrightnessUp => return shell(Dec::Brightness(1)),
        ks::KEY_XF86MonBrightnessDown => return shell(Dec::Brightness(-1)),
        ks::KEY_Print => return shell(Dec::Screenshot),
        ks::KEY_F11 => return shell(Dec::Fullscreen),
        ks::KEY_F1 => return shell(Dec::Launcher),
        ks::KEY_F2 => return shell(Dec::DockFocus),
        ks::KEY_F3 => return shell(Dec::Cycle),
        ks::KEY_F4 if mods.alt => return shell(Dec::CloseWindow),
        ks::KEY_F4 => return shell(Dec::QuickSettings),
        ks::KEY_F9 if mods.alt => return shell(Dec::Minimize),
        ks::KEY_F10 if mods.alt => return shell(Dec::Maximize),
        ks::KEY_Tab if mods.alt => return shell(Dec::Switcher(true)),
        ks::KEY_ISO_Left_Tab if mods.alt => return shell(Dec::Switcher(false)),
        ks::KEY_Left | ks::KEY_Right | ks::KEY_Up | ks::KEY_Down if mods.alt => return shell(window_arrow(raw, mods.shift)),
        _ => {}
    }
    if mods.ctrl && mods.shift && raw == ks::KEY_Escape {
        return shell(Dec::TaskManager);
    }
    if mods.ctrl && ch == Some('w') {
        return shell(Dec::CloseWindow);
    }
    if is_mod {
        return if c.goes_to_client { FilterResult::Forward } else { shell(Dec::Nothing) };
    }
    if c.goes_to_client {
        FilterResult::Forward
    } else {
        shell(Dec::Text { sym: raw, ch: sym.key_char(), ctrl: mods.ctrl })
    }
}

fn window_arrow(raw: u32, resize: bool) -> Dec {
    let (dx, dy) = match raw {
        ks::KEY_Left => (-24.0, 0.0),
        ks::KEY_Right => (24.0, 0.0),
        ks::KEY_Up => (0.0, -24.0),
        _ => (0.0, 24.0),
    };
    if resize { Dec::Resize(dx, dy) } else { Dec::Move(dx, dy) }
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
        let ctx = Ctx { pressed, goes_to_client: self.keyboard_goes_to_client() && self.desktop.dock_focus.is_none(), logo: self.logo_down, locked: self.desktop.input_captured(), kiosk: self.desktop.kiosk, editing: self.desktop.note_wants_keys() };
        if host.is_some_and(|h| h.repeat) && ctx.goes_to_client {
            return;
        }
        // the host's text for this key, if it is something typed
        let typed = host.and_then(|h| h.text).filter(|t| !t.is_empty() && !t.chars().any(char::is_control));
        let st = if pressed { KeyState::Pressed } else { KeyState::Released };
        let mut seen_sym = 0u32;
        let dec = kbd.input(&mut self.state, Keycode::new(evdev + 8), st, SERIAL_COUNTER.next_serial(), t, |_, mods, h| {
            seen_sym = h.modified_sym().raw();
            decide(&ctx, mods, h.modified_sym())
        });
        let is_logo = matches!(seen_sym, ks::KEY_Super_L | ks::KEY_Super_R);
        let is_alt = matches!(seen_sym, ks::KEY_Alt_L | ks::KEY_Alt_R);
        // modifier bookkeeping: tap Super = launcher; releasing Alt commits the Alt+Tab choice
        if is_logo {
            if pressed {
                self.logo_down = true;
                self.logo_used = false;
            } else {
                self.logo_down = false;
                if !self.logo_used {
                    self.desktop.toggle_launcher();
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
        let d = &mut self.desktop;
        match dec {
            Dec::Launcher => d.toggle_launcher(),
            Dec::Fullscreen => d.key_toggle_fullscreen(),
            Dec::Maximize => d.key_toggle_maximize(),
            Dec::Minimize => d.key_minimize_window(),
            Dec::DockFocus => d.key_dock_focus(),
            Dec::QuickSettings => d.key_quick_settings(),
            Dec::Cycle => d.key_cycle_window(),
            Dec::Switcher(f) => d.key_switcher(f),
            Dec::CloseWindow => d.key_close_window(),
            Dec::Move(dx, dy) => d.key_move_window(dx, dy),
            Dec::Resize(dx, dy) => d.key_resize_window(dx, dy),
            Dec::SnapArrow(c) => d.key_snap_arrow(c),
            Dec::Super(k) => {
                d.super_shortcut(&k);
            }
            Dec::Volume(v) => d.key_volume(v),
            Dec::Mute => d.key_mute(),
            Dec::Media(cmd) => d.media_command(cmd),
            Dec::Brightness(v) => d.key_brightness(v),
            Dec::Screenshot => self.screenshot_requested = true,
            Dec::TaskManager => d.open_task_manager(0),
            Dec::Nothing => {}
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
            Dec::Text { sym, ch, ctrl } => match sym {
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
                ks::KEY_space => d.key_text(" "),
                _ => {
                    if ctrl && ch.map(|c| c.eq_ignore_ascii_case(&'s')).unwrap_or(false) {
                        d.key_save();
                    } else if let Some(t) = typed.filter(|_| !ctrl) {
                        d.key_text(t);
                    } else if let Some(c) = ch.filter(|c| !c.is_control()) {
                        d.key_text(&c.to_string());
                    }
                }
            },
        }
    }
    /// Current pointer position in screen pixels.
    pub fn pointer_position(&self) -> (f32, f32) {
        self.last_ptr
    }
    /// True once after a screenshot key was pressed (the frontend saves the frame).
    pub fn take_screenshot_request(&mut self) -> bool {
        std::mem::take(&mut self.screenshot_requested)
    }
}
