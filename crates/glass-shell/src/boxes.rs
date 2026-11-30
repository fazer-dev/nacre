//! The desktop's text boxes (where each one's cursor is, and the keys and clicks that move it) and its use of the file
//! picker.
use super::*;
use glass_ui::caret::{Caret, Style};
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::picker::{self, Browse};
use glass_ui::ui::TextEdit;
use std::path::PathBuf;

/// What the file picker was asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Asked {
    /// A picture or video to add as a wallpaper.
    Wallpaper,
    /// A VPN's configuration file.
    Vpn,
    /// A program or script to start at sign-in.
    Startup,
    /// An archive holding a pointer theme.
    CursorPack,
    /// A picture for the lock screen.
    LockPicture,
}

/// Apply one edit to a box. Returns what the clipboard is to do.
pub(super) fn apply(caret: &mut Caret, text: &mut String, edit: TextEdit, max: usize, secret: bool) -> Outcome {
    match edit {
        TextEdit::Type(s) => {
            // one line: what is pasted ends at its first line break
            caret.insert(text, s.lines().next().unwrap_or(""), max);
            Outcome::Handled
        }
        TextEdit::Key(k, m) => caret.key(text, k, m, max, secret),
    }
}

impl Desktop {
    /// The modifiers held with the keys that follow.
    pub fn set_key_mods(&mut self, m: Mods) {
        self.key_mods = m;
    }
    /// The cursor of the box called `id`.
    pub(super) fn caret(&mut self, id: &str) -> &mut Caret {
        self.carets.entry(id.to_string()).or_default()
    }
    pub(super) fn clipboard_of(&mut self, o: Outcome) {
        match o {
            Outcome::Copy(text, _) => self.events.push(ShellEvent::SetClipboard(text)),
            Outcome::Paste => self.events.push(ShellEvent::Paste),
            _ => {}
        }
    }

    /// A key that moves about in a text box. True when a dialog over everything else took it.
    pub(super) fn edit_key(&mut self, key: Key) -> bool {
        let m = self.key_mods;
        if self.locked {
            self.lock_edit(key, m);
        } else if self.polkit_dialog.is_some() {
            self.polkit_edit(key, m);
        } else if !self.bt_ui.prompts.is_empty() {
            self.bt_edit(key, m);
        } else if self.add_ui.is_some() {
            self.add_edit(key, m);
        } else if self.shortcut_dialog.is_some() || self.emoji.is_some() || self.spotlight.open.is_some() {
            return false;
        } else if self.font_ui.is_some() {
            self.font_edit(key, m);
        } else {
            if !self.input_captured() && !self.kiosk {
                self.ui.edits.push(TextEdit::Key(key, m));
            }
            return false;
        }
        true
    }
    pub fn key_delete(&mut self) {
        if self.edit_key(Key::Delete) {
            return;
        }
        self.overlay_edit(Key::Delete);
    }
    /// Ctrl with A, C, X or V: select all, copy, cut and paste in a text box.
    pub fn key_chord(&mut self, c: char) {
        let before = self.key_mods;
        self.key_mods = Mods { ctrl: true, ..before };
        let key = Key::Char(c.to_ascii_lowercase());
        if !self.edit_key(key) {
            self.overlay_edit(key);
        }
        self.key_mods = before;
    }
    /// The search boxes that lie over the desktop.
    fn overlay_edit(&mut self, key: Key) {
        // pasting comes back as typing, which each of them takes
        if matches!(key, Key::Char('v')) {
            if self.shortcut_dialog.is_some() || self.emoji.is_some() || self.spotlight.open.is_some() {
                self.events.push(ShellEvent::Paste);
            }
        } else if self.shortcut_dialog.is_some() {
            self.shortcut_key(key);
        } else if self.emoji.is_some() {
            self.emoji_key(key);
        } else if self.spotlight.open.is_some() {
            self.spotlight_key(key);
        }
    }
    /// Clipboard text for whichever box has the keyboard.
    pub(super) fn paste_into_box(&mut self, text: &str) {
        if self.input_captured() || self.emoji.is_some() || self.spotlight.open.is_some() {
            let line: String = text.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
            self.key_text(&line);
        } else {
            // a note takes all of it; a one-line box its first line
            self.ui.edits.push(TextEdit::Type(text.replace("\r\n", "\n")));
        }
    }

    /// Take this frame's typing and keys into a box that has the keyboard. True if its words changed.
    pub(super) fn box_edits(&mut self, id: &str, text: &mut String, max: usize, secret: bool) -> bool {
        let edits = std::mem::take(&mut self.ui.edits);
        let mut changed = false;
        for e in edits {
            let before = (!secret).then(|| text.clone());
            let o = apply(self.carets.entry(id.to_string()).or_default(), text, e, max, secret);
            changed |= before.is_none_or(|b| b != *text);
            self.clipboard_of(o);
        }
        self.ui.typed.clear();
        self.ui.backspace = false;
        changed
    }
    /// The pointer on a box: a press inside `hit` places the cursor, dragging from there selects.
    pub(super) fn box_pointer(&mut self, id: &str, hit: Rect, text: &str) {
        let (x, y, clicked, down) = (self.ui.mx, self.ui.my, self.ui.clicked, self.ui.down);
        let caret = self.caret(id);
        if clicked && hit.contains(x, y) {
            caret.press(text, x, false);
        } else if down {
            caret.drag(text, x);
        } else {
            caret.release();
        }
    }
    /// A one-line box whose words (drawn in `area`) are `text`: a press inside `hit` places the cursor, dragging
    /// selects, and with the keyboard (`focused`) this frame's typing is applied. The box itself is the caller's to
    /// draw. True if the words changed.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn line_box(&mut self, c: &mut Canvas, id: &str, hit: Rect, area: Rect, text: &mut String, focused: bool, max: usize, style: Style) -> bool {
        self.box_pointer(id, hit, text);
        let changed = focused && self.box_edits(id, text, max, style.secret);
        let blink = (self.clock_ms / 530.0) as u32 % 2 == 0;
        self.caret(id).draw(c, area, text, &Style { blink, ..style }, focused);
        if focused {
            self.settings_busy = true; // keep the cursor blinking
        }
        changed
    }

    // ------------------------------------------------------------------ the file picker
    /// Ask the file picker. False (with a notification) when it cannot be opened.
    pub(super) fn browse_for(&mut self, what: Asked, r: picker::Request) -> bool {
        let answer = match self.browse.as_mut() {
            Some(b) => b.ask(what, &r),
            None => Err("The file picker is only there in a Nacre session.".into()),
        };
        if let Err(e) = &answer {
            self.notify("Files", e);
        }
        answer.is_ok()
    }
    /// Give the desktop a file picker whose window opens with these variables set (the compositor does this).
    pub fn use_picker(&mut self, program: PathBuf, env: Vec<(String, String)>) {
        let mut b = Browse::default();
        (b.program, b.env) = (program, env);
        self.browse = Some(b);
    }
    pub fn picking(&self) -> bool {
        self.browse.as_ref().is_some_and(|b| b.busy())
    }
    /// The picker answered.
    pub(super) fn poll_browse(&mut self) -> bool {
        let Some((what, chosen)) = self.browse.as_mut().and_then(|b| b.poll()) else { return false };
        let chosen = chosen.into_iter().next();
        match what {
            // the dialog stepped aside for the picker; it comes back either way
            Asked::Wallpaper => {
                self.open_add_picker();
                if let Some(p) = chosen {
                    self.add_pick(&p);
                }
            }
            Asked::LockPicture => {
                if let Some(p) = chosen {
                    // keep the desktop's own picture: importing chooses what it imports
                    let before = (self.settings.wallpaper, self.settings.wallpaper_id.clone());
                    match self.import_wallpaper(&p) {
                        Ok(id) => self.settings.lock_wallpaper = id,
                        Err(e) => {
                            self.notify("That picture could not be added", &e);
                        }
                    }
                    (self.settings.wallpaper, self.settings.wallpaper_id) = before;
                    self.settings_dirty = true;
                }
            }
            Asked::CursorPack => {
                if let Some(p) = chosen {
                    self.install_cursor_pack(&p);
                }
            }
            Asked::Vpn => {
                if let Some(p) = chosen {
                    self.net.import_path = p.display().to_string();
                    self.carets.remove("net:Configuration file");
                }
            }
            Asked::Startup => {
                if let Some(p) = chosen {
                    self.tasks.new_command = p.display().to_string();
                    if self.tasks.new_name.trim().is_empty() {
                        self.tasks.new_name = p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    }
                    self.carets.remove("startup command");
                }
            }
        }
        true
    }
}
