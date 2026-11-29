//! The emoji picker (Super+Period): search or browse, click or press Enter, and the emoji is typed where you were.
use super::*;
use glass_ui::edit::Key;
use glass_ui::emoji;
use glass_ui::field::Field;

const CELL: f32 = 42.0;
const COLS: usize = 10;
const ROWS: usize = 7;
const RECENT: usize = 20;

pub struct EmojiPicker {
    pub search: Field,
    /// 0: recently used; then the groups.
    pub tab: usize,
    pub scroll: usize,
    pub selected: usize,
}

fn recent_file() -> std::path::PathBuf {
    glass_ui::settings::config_dir().join("emoji-recent.txt")
}
fn recent() -> Vec<String> {
    std::fs::read_to_string(recent_file()).unwrap_or_default().lines().filter(|l| !l.is_empty()).take(RECENT).map(String::from).collect()
}

impl Desktop {
    pub fn toggle_emoji(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        if self.emoji.take().is_some() {
            return;
        }
        self.spotlight.open = None;
        self.launcher_open = false;
        self.qs_open = false;
        self.calendar_open = false;
        self.power_open = false;
        self.ctx = None;
        let tab = if recent().is_empty() { 1 } else { 0 };
        self.emoji = Some(EmojiPicker { search: Field::new("", false), tab, scroll: 0, selected: 0 });
    }
    /// What the picker is showing: (emoji, name).
    pub fn emoji_shown(&self) -> Vec<(String, String)> {
        let Some(p) = &self.emoji else { return vec![] };
        let own = |(e, n): (&str, &str)| (e.to_string(), n.to_string());
        if !p.search.text().trim().is_empty() {
            emoji::search(p.search.text(), 200).into_iter().map(own).collect()
        } else if p.tab == 0 {
            recent().into_iter().map(|e| (e.clone(), String::new())).collect()
        } else {
            emoji::groups().get(p.tab - 1).map(|g| g.items.iter().copied().map(own).collect()).unwrap_or_default()
        }
    }
    /// Put an emoji where the user is typing (`keep`: leave the picker open for another).
    pub fn choose_emoji(&mut self, e: &str, keep: bool) {
        glass_ui::sound::cue(glass_ui::sound::Sfx::Pop);
        let mut used = recent();
        used.retain(|u| u != e);
        used.insert(0, e.to_string());
        used.truncate(RECENT);
        let file = recent_file();
        if let Some(d) = file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(file, used.join("\n"));
        if !keep {
            self.emoji = None;
        }
        if self.editing_note().is_some() {
            self.paste_text(Some(e.to_string()));
        } else if self.shortcut_dialog.is_some() {
            self.shortcut_key_text(e);
        } else if self.set_search_focus {
            self.key_text(e);
        } else if self.top_external().is_some() {
            self.events.push(ShellEvent::TypeText(e.to_string()));
        } else {
            self.events.push(ShellEvent::SetClipboard(e.to_string()));
            self.notify("Emoji copied", "Paste it with Ctrl+V.");
        }
    }
    pub(super) fn emoji_key(&mut self, key: Key) {
        let n = self.emoji_shown().len();
        let m = self.key_mods;
        let Some(p) = self.emoji.as_mut() else { return };
        match key {
            Key::Escape => self.emoji = None,
            Key::Left => p.selected = p.selected.saturating_sub(1),
            Key::Right => p.selected = (p.selected + 1).min(n.saturating_sub(1)),
            Key::Up => p.selected = p.selected.saturating_sub(COLS),
            Key::Down => p.selected = (p.selected + COLS).min(n.saturating_sub(1)),
            Key::Tab => {
                p.tab = (p.tab + 1) % (emoji::groups().len() + 1);
                (p.selected, p.scroll) = (0, 0);
                p.search.set("");
            }
            Key::Enter => {
                let at = p.selected;
                if let Some((e, _)) = self.emoji_shown().get(at).cloned() {
                    self.choose_emoji(&e, false);
                }
            }
            _ => {
                p.search.key(key, m);
                (p.selected, p.scroll) = (0, 0);
            }
        }
        // the selection stays in view
        if let Some(p) = self.emoji.as_mut() {
            let row = p.selected / COLS;
            if row < p.scroll {
                p.scroll = row;
            } else if row >= p.scroll + ROWS {
                p.scroll = row + 1 - ROWS;
            }
        }
    }
    pub(super) fn emoji_text(&mut self, text: &str) {
        if let Some(p) = self.emoji.as_mut() {
            p.search.paste(text);
            (p.selected, p.scroll) = (0, 0);
        }
    }
    pub(super) fn emoji_wheel(&mut self, lines: f32) -> bool {
        let n = self.emoji_shown().len();
        let Some(p) = self.emoji.as_mut() else { return false };
        let max = n.div_ceil(COLS).saturating_sub(ROWS);
        p.scroll = (p.scroll as i64 + lines.signum() as i64).clamp(0, max as i64) as usize;
        true
    }
    pub fn emoji_rect(&self) -> Rect {
        let b = self.work_bounds();
        let (w, h) = (COLS as f32 * CELL + 28.0, ROWS as f32 * CELL + 140.0);
        Rect::new(b.right() - w - 16.0, (b.bottom() - h - 16.0).max(b.y + 8.0), w, h)
    }
    pub(super) fn draw_emoji(&mut self, c: &mut Canvas) {
        let Some(p) = &self.emoji else { return };
        let (tab, scroll, selected, searching) = (p.tab, p.scroll, p.selected, !p.search.text().trim().is_empty());
        let shown = self.emoji_shown();
        let t = self.tokens.clone();
        let card = self.emoji_rect();
        c.soft_shadow(card, 20.0, 24.0, 0.8);
        c.glass(card, t.rad(20.0), &t);
        let field = Rect::new(card.x + 14.0, card.y + 14.0, card.w - 28.0, 34.0);
        let (px, py, clicked, down) = (self.ui.mx, self.ui.my, self.ui.clicked, self.ui.down);
        if let Some(p) = self.emoji.as_mut() {
            // a press puts the cursor there; dragging selects
            if down && field.contains(px, py) {
                p.search.point(px, py, !clicked);
            }
            p.search.draw(c, &t, field, "Search emoji", true);
        }
        // groups: the recent ones, then one picture for each group
        let icons: Vec<String> = std::iter::once("🕘".to_string()).chain(emoji::groups().iter().map(|g| g.items.first().map(|e| e.0.to_string()).unwrap_or_default())).collect();
        let tw = (card.w - 28.0) / icons.len() as f32;
        let mut pick_tab = None;
        for (k, icon) in icons.iter().enumerate() {
            let r = Rect::new(card.x + 14.0 + k as f32 * tw, field.bottom() + 8.0, tw - 2.0, 30.0);
            self.reg_crop(&format!("emoji tab:{k}"), r);
            if k == tab && !searching {
                c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], 90]);
            } else if r.contains(self.ui.mx, self.ui.my) {
                c.fill_rrect(r, 8.0, t.wash(24));
            }
            let w = c.text_width(icon, 16.0, false);
            c.text(r.x + (r.w - w) / 2.0, r.y + 21.0, icon, 16.0, false, t.text);
            if r.contains(self.ui.mx, self.ui.my) && self.ui.clicked {
                pick_tab = Some(k);
                self.ui.clicked = false;
            }
        }
        let top = field.bottom() + 46.0;
        let mut chosen = None;
        let mut hovered = None;
        for (k, (e, _)) in shown.iter().enumerate().skip(scroll * COLS).take(ROWS * COLS) {
            let at = k - scroll * COLS;
            let r = Rect::new(card.x + 14.0 + (at % COLS) as f32 * CELL, top + (at / COLS) as f32 * CELL, CELL, CELL);
            self.reg_crop(&format!("emoji:{e}"), r);
            let hover = r.contains(self.ui.mx, self.ui.my);
            if hover {
                hovered = Some(k);
            }
            if hover || k == selected {
                c.fill_rrect(r.inset(2.0), 9.0, t.wash(if hover { 40 } else { 26 }));
            }
            let w = c.text_width(e, 24.0, false);
            c.text(r.x + (r.w - w) / 2.0, r.y + 30.0, e, 24.0, false, t.text);
            if hover && self.ui.clicked {
                chosen = Some(e.clone());
                self.ui.clicked = false;
            }
        }
        if shown.is_empty() {
            c.text(card.x + 20.0, top + 28.0, if searching { "No emoji has that name." } else { "The ones you use appear here." }, 13.0, false, t.text_dim);
        }
        let name = shown.get(hovered.unwrap_or(selected)).map(|e| e.1.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Click, or press Enter, to type it".into());
        let name = c.ellipsize(&name, 12.5, false, card.w - 32.0);
        c.text(card.x + 16.0, card.bottom() - 16.0, &name, 12.5, false, t.text_dim);
        if let Some(k) = pick_tab {
            if let Some(p) = self.emoji.as_mut() {
                (p.tab, p.scroll, p.selected) = (k, 0, 0);
                p.search.set("");
            }
        }
        if let Some(e) = chosen {
            self.choose_emoji(&e, false);
        } else if self.ui.clicked && !card.contains(self.ui.mx, self.ui.my) {
            self.emoji = None;
        } else if card.contains(self.ui.mx, self.ui.my) {
            self.ui.clicked = false;
        }
        self.settings_busy = true;
    }
}
