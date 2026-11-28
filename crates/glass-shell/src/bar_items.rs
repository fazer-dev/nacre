//! What is on the taskbar is the user's choice: which applications are pinned (the built-in Settings, Notes and Task
//! Manager included), in which order (drag them, or use their menus or the Taskbar page), dragging one off the bar to
//! unpin it, and which of the bar's own parts are shown.
use super::*;
use super::settings_ui::row_h;

/// A pin being pressed, and perhaps dragged.
pub struct DockDrag {
    slot: DockSlot,
    /// What would be pinned or moved (none for the start button and unknown windows).
    key: Option<String>,
    from: (f32, f32),
    pub moved: bool,
}
/// How far from the bar a pin must be dropped to be taken off it.
const AWAY: f32 = 60.0;

pub fn builtin_key(kind: AppKind) -> &'static str {
    match kind {
        AppKind::Settings => "glass:settings",
        AppKind::Notes => "glass:notes",
        AppKind::Clipboard => "glass:clipboard",
        _ => "glass:tasks",
    }
}
pub fn builtin_of(key: &str) -> Option<usize> {
    (0..APPS.len()).find(|&i| builtin_key(APPS[i].kind) == key)
}

impl Desktop {
    /// The pin id behind a taskbar slot.
    pub fn slot_key(&self, slot: DockSlot) -> Option<String> {
        match slot {
            DockSlot::Launcher => None,
            DockSlot::App(a) => Some(builtin_key(APPS[a].kind).to_string()),
            DockSlot::Pinned(p) => self.installed.get(p).map(|a| a.id.clone()),
            DockSlot::Window(id) => {
                let w = self.windows.iter().find(|w| w.id == id)?;
                match w.app {
                    AppKind::External(e) => (0..self.installed.len()).find(|&i| self.app_matches(i, e)).map(|i| self.installed[i].id.clone()),
                    kind => Some(builtin_key(kind).to_string()),
                }
            }
        }
    }
    pub fn is_pinned(&self, key: &str) -> bool {
        self.settings.dock_pins.iter().any(|p| p == key)
    }
    /// The pins that appear on the bar, in order.
    pub fn shown_pins(&self) -> Vec<String> {
        self.settings.dock_pins.iter().filter(|id| builtin_of(id).is_some() || self.installed.iter().any(|a| &a.id == *id)).cloned().collect()
    }
    pub fn pin_label(&self, key: &str) -> String {
        match builtin_of(key) {
            Some(a) => APPS[a].name.to_string(),
            None => self.installed.iter().find(|a| a.id == key).map_or_else(|| key.to_string(), |a| a.name.clone()),
        }
    }
    pub fn pin(&mut self, key: &str) {
        if !self.is_pinned(key) {
            self.settings.dock_pins.push(key.to_string());
            self.settings_dirty = true;
        }
    }
    pub fn unpin(&mut self, key: &str) {
        if self.is_pinned(key) {
            self.settings.dock_pins.retain(|p| p != key);
            self.settings_dirty = true;
        }
    }
    /// Put a pin (adding it if needed) at place `to` among the shown pins.
    pub fn place_pin(&mut self, key: &str, to: usize) {
        let mut shown = self.shown_pins();
        let at = shown.iter().position(|p| p == key);
        if let Some(at) = at {
            if at == to.min(shown.len() - 1) {
                return;
            }
            shown.remove(at);
        }
        let before = shown.get(to).cloned();
        self.settings.dock_pins.retain(|p| p != key);
        let i = before.and_then(|b| self.settings.dock_pins.iter().position(|p| *p == b)).unwrap_or(self.settings.dock_pins.len());
        self.settings.dock_pins.insert(i, key.to_string());
        self.settings_dirty = true;
    }
    /// Move a pin one place toward the start (-1) or the end (+1).
    pub fn shift_pin(&mut self, key: &str, by: i32) {
        let shown = self.shown_pins();
        if let Some(at) = shown.iter().position(|p| p == key) {
            let to = (at as i32 + by).clamp(0, shown.len() as i32 - 1) as usize;
            self.place_pin(key, to);
        }
    }
    /// A taskbar item was pressed: a click on release, or a drag.
    pub(super) fn press_dock(&mut self, slot: DockSlot) {
        if slot == DockSlot::Launcher {
            return self.activate_dock_slot(slot);
        }
        self.dock_drag = Some(DockDrag { slot, key: self.slot_key(slot), from: (self.ui.mx, self.ui.my), moved: false });
    }
    /// Is the pointer far enough from the bar that letting go would unpin?
    pub fn drag_would_unpin(&self) -> bool {
        let Some(d) = &self.dock_drag else { return false };
        let bar = self.dock_rect().inset(-AWAY);
        d.moved && !bar.contains(self.ui.mx, self.ui.my) && d.key.as_ref().is_some_and(|k| self.is_pinned(k))
    }
    /// Follow a pressed pin: reorder while it is dragged along the bar, act when it is let go.
    pub(super) fn update_dock_drag(&mut self) {
        let Some(d) = &self.dock_drag else { return };
        let (slot, key, from, moved) = (d.slot, d.key.clone(), d.from, d.moved);
        let (x, y) = (self.ui.mx, self.ui.my);
        let moved = moved || (x - from.0).hypot(y - from.1) > 8.0;
        if let Some(d) = self.dock_drag.as_mut() {
            d.moved = moved;
        }
        if moved {
            if let Some(key) = &key {
                if self.dock_rect().inset(-18.0).contains(x, y) {
                    // the place is where the pointer is among the other pins
                    let vertical = self.bar_vertical();
                    let along = if vertical { y } else { x };
                    let slots = self.dock_slots();
                    let to = slots
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| matches!(s, DockSlot::App(_) | DockSlot::Pinned(_)) && self.slot_key(**s).as_ref() != Some(key))
                        .filter(|(i, _)| {
                            let r = self.dock_item(*i);
                            along > if vertical { r.y + r.h / 2.0 } else { r.x + r.w / 2.0 }
                        })
                        .count();
                    // an unpinned window joins the pins only when dragged in among them
                    if self.is_pinned(key) || to < self.shown_pins().len() {
                        self.place_pin(key, to);
                    }
                }
            }
        }
        if !self.ui.down || self.ui.released {
            let away = self.drag_would_unpin();
            self.dock_drag = None;
            if !moved {
                self.activate_dock_slot(slot);
            } else if away {
                if let Some(key) = key {
                    let name = self.pin_label(&key);
                    self.unpin(&key);
                    glass_ui::sound::cue(glass_ui::sound::Sfx::Pop);
                    self.notify("Unpinned", &format!("{name} was taken off the taskbar."));
                }
            }
        }
    }
    /// The key of the pin being dragged, once it moves.
    pub fn dragged_pin(&self) -> Option<String> {
        self.dock_drag.as_ref().filter(|d| d.moved).and_then(|d| d.key.clone())
    }
    /// Taskbar page: which parts show, and the pinned applications in order.
    pub(super) fn taskbar_items_settings(&mut self, c: &mut Canvas) {
        self.caption(c, "Show on the taskbar");
        let panel = self.has_panel();
        self.card(c, row_h() * if panel { 5.0 } else { 6.0 });
        let before = (self.settings.bar_launcher, self.settings.bar_clock, self.settings.bar_status, self.settings.bar_tray, self.settings.bar_show_desktop);
        let (mut a, mut b, mut s, mut t, mut d) = before;
        a = self.row_toggle(c, "Start button", "The Super key opens the start menu either way", a);
        b = self.row_toggle(c, "Clock", "Opens the calendar", b);
        s = self.row_toggle(c, "Wi-Fi, sound and battery", "Opens Quick Settings (also Super+A)", s);
        t = self.row_toggle(c, "App tray icons", "Icons other programs put in the status area", t);
        if !panel {
            d = self.row_toggle(c, "Show-desktop button", "The sliver at the end of the bar", d);
        }
        let power = self.row_toggle(c, "Power button", "Lock, log out, sleep, restart and shut down", self.settings.bar_power);
        if power != self.settings.bar_power {
            self.settings.bar_power = power;
            self.settings_dirty = true;
        }
        if (a, b, s, t, d) != before {
            (self.settings.bar_launcher, self.settings.bar_clock, self.settings.bar_status, self.settings.bar_tray, self.settings.bar_show_desktop) = (a, b, s, t, d);
            self.settings_dirty = true;
        }
        self.caption(c, "Pinned applications");
        let shown = self.shown_pins();
        let spare: Vec<String> = APPS.iter().map(|a| builtin_key(a.kind).to_string()).filter(|k| !self.is_pinned(k)).collect();
        self.card(c, row_h() * (shown.len() + spare.len()).max(1) as f32);
        if shown.is_empty() && spare.is_empty() {
            self.row_info(c, "Nothing pinned", "Right-click an app to pin it");
        }
        let t = self.tokens.clone();
        for (i, key) in shown.iter().enumerate() {
            let label = self.pin_label(key);
            let r = self.row_begin(c, &label, "", row_h());
            let mut x = r.right() - 12.0;
            for (button, w) in [("Unpin", 70.0), ("↓", 40.0), ("↑", 40.0)] {
                x -= w;
                let b = Rect::new(x, r.y + (r.h - 30.0) / 2.0, w, 30.0);
                x -= 6.0;
                if (button == "↑" && i == 0) || (button == "↓" && i + 1 == shown.len()) {
                    continue;
                }
                let id = self.nid();
                self.reg(&format!("pin {button}:{key}"), b);
                if self.ui.button(c, &t, id, b, button, false) {
                    match button {
                        "Unpin" => self.unpin(key),
                        "↑" => self.shift_pin(key, -1),
                        _ => self.shift_pin(key, 1),
                    }
                }
            }
        }
        for key in spare {
            let label = self.pin_label(&key);
            if self.row_button(c, &label, "Not on the taskbar", "Pin", false) {
                self.pin(&key);
            }
        }
        c.text(self.sp.x + 8.0, self.sp.y + 12.0, "Drag icons along the bar to arrange them; drag one off it to unpin. Right-click any app to pin it.", 12.0, false, t.text_dim);
        self.sp.y += 26.0;
    }
}
