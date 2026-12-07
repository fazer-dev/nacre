//! Every system shortcut: what it does, its usual keys, and the user's changes (Settings → Keyboard → Shortcuts).
//!
//! A combination is written "Super+Shift+Left": modifiers (Super, Ctrl, Alt, Shift) and one key, or "Super" alone for
//! tapping the Super key.
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Combo {
    pub logo: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The key's name ("A", "Left", "F4", "Period", "VolumeUp"); empty: Super tapped by itself.
    pub key: String,
}

impl Combo {
    pub fn parse(text: &str) -> Option<Combo> {
        let mut c = Combo::default();
        if text == "Super" {
            c.logo = true;
            return Some(c);
        }
        let mut parts: Vec<&str> = text.split('+').collect();
        let key = parts.pop()?;
        if key.is_empty() || matches!(key, "Super" | "Ctrl" | "Alt" | "Shift") {
            return None;
        }
        for p in parts {
            match p {
                "Super" => c.logo = true,
                "Ctrl" => c.ctrl = true,
                "Alt" => c.alt = true,
                "Shift" => c.shift = true,
                _ => return None,
            }
        }
        c.key = key.to_string();
        Some(c)
    }
    pub fn text(&self) -> String {
        if self.key.is_empty() {
            return "Super".into();
        }
        let mut s = String::new();
        for (on, name) in [(self.logo, "Super"), (self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift")] {
            if on {
                s.push_str(name);
                s.push('+');
            }
        }
        s + &self.key
    }
    fn function_key(&self) -> bool {
        self.key.len() >= 2 && self.key.starts_with('F') && self.key[1..].parse::<u8>().is_ok()
    }
    fn hardware_key(&self) -> bool {
        matches!(self.key.as_str(), "VolumeUp" | "VolumeDown" | "Mute" | "BrightnessUp" | "BrightnessDown" | "Play" | "Next" | "Previous" | "Print")
    }
    /// May this be a shortcut at all? A plain letter or editing key would make typing impossible.
    pub fn allowed(&self) -> bool {
        self.key.is_empty() || self.logo || self.ctrl || self.alt || self.function_key() || self.hardware_key()
    }
    /// Keys applications use themselves: a focused application gets these, and the desktop only when none is focused.
    pub fn belongs_to_apps(&self) -> bool {
        if self.logo || self.key.is_empty() {
            return false;
        }
        let plain_f = !self.ctrl && !self.alt && !self.shift && matches!(self.key.as_str(), "F1" | "F2" | "F3" | "F4");
        let alt_arrow = self.alt && !self.ctrl && matches!(self.key.as_str(), "Left" | "Right" | "Up" | "Down");
        let close_tab = self.ctrl && !self.alt && self.key == "W";
        plain_f || alt_arrow || close_tab
    }
    /// Works while a sticky note is being typed in.
    pub fn works_while_typing(&self) -> bool {
        self.logo || self.function_key() || self.hardware_key() || (self.alt && self.key == "Tab") || (self.ctrl && self.shift && self.key == "Escape")
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Action {
    pub id: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub defaults: &'static [&'static str],
    /// Works on the lock screen too (sound, brightness, music).
    pub when_locked: bool,
}
const fn act(group: &'static str, id: &'static str, title: &'static str, defaults: &'static [&'static str]) -> Action {
    Action { id, title, group, defaults, when_locked: false }
}
const fn hw(id: &'static str, title: &'static str, defaults: &'static [&'static str]) -> Action {
    Action { id, title, group: "Sound, screen and music", defaults, when_locked: true }
}

pub const ACTIONS: &[Action] = &[
    act("Desktop", "launcher", "Open the launcher", &["Super", "F1"]),
    act("Desktop", "search", "Spotlight search", &["Super+Space"]),
    act("Desktop", "quick-settings", "Quick Settings", &["F4", "Super+A"]),
    act("Desktop", "calendar", "Calendar and notifications", &["Super+N"]),
    act("Desktop", "overview", "Overview of windows and desktops", &["Super+Tab"]),
    act("Desktop", "show-desktop", "Show the desktop", &["Super+D"]),
    act("Desktop", "dock-focus", "Move to the taskbar with the keyboard", &["F2", "Super+T"]),
    act("Desktop", "widgets", "Edit widgets", &["Super+W"]),
    act("Desktop", "new-note", "New sticky note", &["Super+S"]),
    act("Desktop", "emoji", "Emoji picker", &["Super+Period"]),
    act("Desktop", "lock", "Lock the screen", &["Super+L"]),
    act("Desktop", "logout", "Log out", &["Ctrl+Alt+BackSpace"]),
    act("Apps", "files", "Open Files", &["Super+E"]),
    act("Apps", "settings", "Open Settings", &["Super+I"]),
    act("Apps", "task-manager", "Task Manager", &["Ctrl+Shift+Escape"]),
    act("Apps", "clipboard", "Clipboard history", &["Super+V"]),
    act("Apps", "screenshot", "Take a screenshot of the whole screen", &["Print"]),
    act("Apps", "record", "Record the screen (press again to stop)", &["Super+Alt+R"]),
    act("Apps", "snip", "Choose what to capture (area, window or screen)", &["Super+Shift+S"]),
    act("Windows", "close", "Close the window", &["Alt+F4", "Ctrl+W"]),
    act("Windows", "fullscreen", "Fullscreen", &["F11", "Super+F"]),
    act("Windows", "maximize", "Maximize or restore", &["Alt+F10"]),
    act("Windows", "minimize", "Minimize", &["Alt+F9"]),
    act("Windows", "switcher", "Switch windows", &["Alt+Tab"]),
    act("Windows", "switcher-back", "Switch windows backwards", &["Alt+Shift+Tab"]),
    act("Windows", "cycle", "Next window at once", &["F3"]),
    act("Windows", "snap-left", "Snap to the left half", &["Super+Left"]),
    act("Windows", "snap-right", "Snap to the right half", &["Super+Right"]),
    act("Windows", "snap-up", "Maximize (snap up)", &["Super+Up"]),
    act("Windows", "snap-down", "Restore or minimize (snap down)", &["Super+Down"]),
    act("Windows", "move-left", "Move window left", &["Alt+Left", "Super+Alt+Left"]),
    act("Windows", "move-right", "Move window right", &["Alt+Right", "Super+Alt+Right"]),
    act("Windows", "move-up", "Move window up", &["Alt+Up", "Super+Alt+Up"]),
    act("Windows", "move-down", "Move window down", &["Alt+Down", "Super+Alt+Down"]),
    act("Windows", "narrower", "Make window narrower", &["Alt+Shift+Left", "Super+Alt+Shift+Left"]),
    act("Windows", "wider", "Make window wider", &["Alt+Shift+Right", "Super+Alt+Shift+Right"]),
    act("Windows", "shorter", "Make window shorter", &["Alt+Shift+Up", "Super+Alt+Shift+Up"]),
    act("Windows", "taller", "Make window taller", &["Alt+Shift+Down", "Super+Alt+Shift+Down"]),
    act("Virtual desktops", "desktop-previous", "Previous desktop", &["Super+Ctrl+Left"]),
    act("Virtual desktops", "desktop-next", "Next desktop", &["Super+Ctrl+Right"]),
    act("Virtual desktops", "window-to-previous", "Take window to previous desktop", &["Super+Ctrl+Shift+Left"]),
    act("Virtual desktops", "window-to-next", "Take window to next desktop", &["Super+Ctrl+Shift+Right"]),
    act("Virtual desktops", "desktop-1", "Desktop 1", &["Super+1"]),
    act("Virtual desktops", "desktop-2", "Desktop 2", &["Super+2"]),
    act("Virtual desktops", "desktop-3", "Desktop 3", &["Super+3"]),
    act("Virtual desktops", "desktop-4", "Desktop 4", &["Super+4"]),
    act("Virtual desktops", "desktop-5", "Desktop 5", &["Super+5"]),
    act("Virtual desktops", "desktop-6", "Desktop 6", &["Super+6"]),
    act("Virtual desktops", "desktop-7", "Desktop 7", &["Super+7"]),
    act("Virtual desktops", "desktop-8", "Desktop 8", &["Super+8"]),
    hw("volume-up", "Louder", &["VolumeUp"]),
    hw("volume-down", "Quieter", &["VolumeDown"]),
    hw("mute", "Mute", &["Mute"]),
    hw("brightness-up", "Brighter", &["BrightnessUp"]),
    hw("brightness-down", "Dimmer", &["BrightnessDown"]),
    hw("play-pause", "Play or pause", &["Play"]),
    hw("next-track", "Next track", &["Next"]),
    hw("previous-track", "Previous track", &["Previous"]),
];

pub fn action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

/// The user's changes: action id to its combinations (none: switched off).
pub type Changes = BTreeMap<String, Vec<String>>;

/// The combinations in force for an action.
pub fn keys_of(changes: &Changes, id: &str) -> Vec<Combo> {
    match changes.get(id) {
        Some(v) => v.iter().filter_map(|s| Combo::parse(s)).collect(),
        None => action(id).map(|a| a.defaults.iter().filter_map(|s| Combo::parse(s)).collect()).unwrap_or_default(),
    }
}

/// What a combination does.
pub fn lookup(changes: &Changes, combo: &Combo) -> Option<&'static Action> {
    // the user's own choices win over another action's usual keys
    ACTIONS.iter().find(|a| changes.get(a.id).is_some_and(|v| v.iter().any(|s| Combo::parse(s).as_ref() == Some(combo)))).or_else(|| ACTIONS.iter().find(|a| !changes.contains_key(a.id) && a.defaults.iter().any(|s| Combo::parse(s).as_ref() == Some(combo))))
}

/// Give `combo` to action `id` (`add`: besides its other keys). Returns the action it was taken from, if any.
pub fn assign(changes: &mut Changes, id: &str, combo: &Combo, add: bool) -> Option<&'static str> {
    let mut taken = None;
    if let Some(other) = lookup(changes, combo).filter(|o| o.id != id) {
        let rest: Vec<String> = keys_of(changes, other.id).iter().filter(|c| *c != combo).map(Combo::text).collect();
        changes.insert(other.id.to_string(), rest);
        taken = Some(other.title);
    }
    let mut keys: Vec<String> = if add { keys_of(changes, id).iter().map(Combo::text).collect() } else { vec![] };
    if !keys.contains(&combo.text()) {
        keys.push(combo.text());
    }
    changes.insert(id.to_string(), keys);
    tidy(changes);
    taken
}
/// Forget changes that are the same as the usual keys.
pub fn tidy(changes: &mut Changes) {
    changes.retain(|id, v| action(id).is_some_and(|a| v.len() != a.defaults.len() || v.iter().zip(a.defaults).any(|(x, y)| x != y)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usual_keys_are_unique_and_changes_move_combinations() {
        let mut seen = std::collections::HashMap::new();
        for a in ACTIONS {
            assert!(!a.defaults.is_empty(), "{}", a.id);
            for d in a.defaults {
                let c = Combo::parse(d).unwrap_or_else(|| panic!("{d}"));
                assert_eq!(c.text(), *d, "written the standard way");
                assert!(c.allowed(), "{d}");
                assert_eq!(seen.insert(d, a.id), None, "{d} is used twice");
            }
        }
        let mut ch = Changes::new();
        let combo = Combo::parse("Super+L").unwrap();
        assert_eq!(lookup(&ch, &combo).unwrap().id, "lock");
        assert_eq!(assign(&mut ch, "files", &combo, true), Some("Lock the screen"));
        assert_eq!(lookup(&ch, &combo).unwrap().id, "files");
        assert!(keys_of(&ch, "lock").is_empty());
        assert_eq!(lookup(&ch, &Combo::parse("Super+E").unwrap()).unwrap().id, "files", "adding keeps the others");
        assign(&mut ch, "lock", &combo, false);
        assert_eq!(lookup(&ch, &combo).unwrap().id, "lock");
        assert!(!ch.contains_key("lock"), "back to the usual keys: no change is kept");
        assert!(!Combo::parse("A").unwrap().allowed() && !Combo::parse("Shift+Delete").unwrap().allowed());
        assert!(Combo::parse("Ctrl+").is_none() && Combo::parse("Hyper+A").is_none());
        assert!(Combo::parse("F2").unwrap().belongs_to_apps() && !Combo::parse("Super+T").unwrap().belongs_to_apps() && !Combo::parse("Alt+F4").unwrap().belongs_to_apps());
    }
}
