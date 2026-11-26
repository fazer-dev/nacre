//! The right-click menu on files and folders: open, open with another application, or change what opens that kind of file.
use super::*;
use glass_ui::apps::DesktopApp;
use glass_ui::dropdown::{Dropdown, Input, Outcome};
use glass_ui::mime;

const ITEM: f32 = 28.0;
const MENU_W: f32 = 280.0;
/// Applications listed directly in the menu; the rest are behind "Another application…".
const LISTED: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// With the default application (a folder: show it).
    Open,
    With(String),
    /// Choose any application, once.
    Other,
    /// Choose the application this kind of file opens with from now on.
    Always,
}
#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    /// None: a heading, not clickable.
    pub action: Option<Action>,
    pub checked: bool,
}
pub struct Menu {
    pub target: PathBuf,
    pub items: Vec<Item>,
    pub rect: Rect,
    pub sel: Option<usize>,
}
pub struct Picker {
    pub target: PathBuf,
    pub always: bool,
    pub list: Dropdown,
    ids: Vec<String>,
}

impl Files {
    fn apps_with_browser(&self) -> String {
        mime::browser_id(&self.browser, &self.apps)
    }
    /// A word for the kind of file, for "Always open … with".
    fn kind_name(path: &Path) -> String {
        if path.is_dir() {
            return "folders".into();
        }
        match path.extension() {
            Some(e) => format!(".{} files", e.to_string_lossy().to_lowercase()),
            None => "this kind of file".into(),
        }
    }
    /// The menu for `target`, opened at (x, y) and kept inside the window.
    pub fn open_menu(&mut self, target: PathBuf, x: f32, y: f32) {
        let m = mime::mime_of(&target);
        let assoc = mime::Associations::load();
        let browser = self.apps_with_browser();
        let default = assoc.default_for(&m, &self.apps, &browser).map(|a| a.id.clone());
        let folder = target.is_dir();
        let head = if folder { "Open".to_string() } else { match default.as_ref().and_then(|d| self.apps.iter().find(|a| &a.id == d)) {
            Some(a) => format!("Open with {}", a.name),
            None => "Open".to_string(),
        } };
        let mut items = vec![Item { label: head, action: Some(Action::Open), checked: false }];
        // folders are shown by Files itself, so its own entry is not repeated for them
        let others: Vec<&DesktopApp> = assoc.candidates(&m, &self.apps, &browser).into_iter().filter(|a| !(folder && a.id == "glass-files.desktop")).take(LISTED).collect();
        if !others.is_empty() {
            items.push(Item { label: "Open with".into(), action: None, checked: false });
            items.extend(others.iter().map(|a| Item { label: a.name.clone(), action: Some(Action::With(a.id.clone())), checked: !folder && default.as_deref() == Some(a.id.as_str()) }));
        }
        items.push(Item { label: "Another application…".into(), action: Some(Action::Other), checked: false });
        if !folder {
            items.push(Item { label: format!("Always open {} with…", Self::kind_name(&target)), action: Some(Action::Always), checked: false });
        }
        let h = items.len() as f32 * ITEM + 12.0;
        let w = MENU_W.min(self.w - 8.0);
        let rect = Rect::new(x.min(self.w - w - 4.0).max(4.0), y.min(self.h - h - 4.0).max(4.0), w, h);
        self.menu = Some(Menu { target, items, rect, sel: None });
        self.picker = None;
    }
    pub fn menu_item_rect(&self, i: usize) -> Option<Rect> {
        let m = self.menu.as_ref()?;
        (i < m.items.len()).then(|| Rect::new(m.rect.x + 6.0, m.rect.y + 6.0 + i as f32 * ITEM, m.rect.w - 12.0, ITEM))
    }
    /// Right button: choose the row under the pointer and open its menu.
    pub fn right_click(&mut self, x: f32, y: f32) {
        self.mx = x;
        self.my = y;
        self.menu = None;
        self.picker = None;
        if !self.list_rect().contains(x, y) {
            return;
        }
        let i = ((y - self.list_rect().y + self.scroll) / ROW_H).floor() as usize;
        let Some(name) = self.b.visible().get(i).map(|e| e.name.clone()) else { return };
        self.b.select(i);
        self.last_click = None;
        self.open_menu(self.b.dir.join(name), x, y);
    }
    /// The menu of the selected row (the Menu key, Shift+F10).
    pub fn menu_for_selection(&mut self) {
        let Some(name) = self.b.selected().map(|e| e.name.clone()) else { return };
        let r = self.row_rect(self.b.sel);
        self.open_menu(self.b.dir.join(name), r.x + 60.0, r.bottom());
    }
    fn run_with(&mut self, app: &str, file: &Path) {
        let Some(a) = self.apps.iter().find(|a| a.id == app).cloned() else { return };
        let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.status = Some(match (self.runner)(&mime::open_with(&a, file)) {
            Ok(()) => format!("Opened {name} with {}", a.name),
            Err(e) => format!("Could not open: {e}"),
        });
    }
    pub fn menu_action(&mut self, action: Action) {
        let Some(m) = self.menu.take() else { return };
        match action {
            Action::Open if m.target.is_dir() => self.navigate(m.target),
            Action::Open => self.open(&m.target),
            Action::With(id) => self.run_with(&id, &m.target),
            Action::Other | Action::Always => {
                if self.apps.is_empty() {
                    self.status = Some("No applications were found".into());
                    return;
                }
                let always = action == Action::Always;
                let kind = mime::mime_of(&m.target);
                let current = mime::Associations::load().default_for(&kind, &self.apps, &self.apps_with_browser()).map(|a| a.id.clone());
                let names = self.apps.iter().map(|a| a.name.clone()).collect();
                let at = current.and_then(|c| self.apps.iter().position(|a| a.id == c)).unwrap_or(0);
                let list = Dropdown::new(names, at, Rect::new(m.rect.x, m.rect.y, m.rect.w.max(260.0), 1.0)).with_search();
                let ids = self.apps.iter().map(|a| a.id.clone()).collect();
                self.picker = Some(Picker { target: m.target, always, list, ids });
                self.picker_input = Input::default();
            }
        }
    }
    fn picked(&mut self, k: usize) {
        let Some(p) = self.picker.take() else { return };
        let Some(id) = p.ids.get(k).cloned() else { return };
        if p.always {
            let m = mime::mime_of(&p.target);
            if let Err(e) = mime::set_default(&[&m], &id) {
                self.status = Some(format!("Could not save the choice: {e}"));
                return;
            }
        }
        self.run_with(&id, &p.target);
        if p.always {
            if let Some(a) = self.apps.iter().find(|a| a.id == id) {
                self.status = Some(format!("{} now opens {}", a.name, Self::kind_name(&p.target)));
            }
        }
    }
    /// Keys while the menu or the application list is open. Returns true if used.
    pub(super) fn overlay_key(&mut self, k: &Key) -> bool {
        if let Some(p) = self.picker.as_mut() {
            match k {
                Key::Escape => self.picker_input.escape = true,
                Key::Enter => self.picker_input.enter = true,
                Key::Up => self.picker_input.up = true,
                Key::Down => self.picker_input.down = true,
                Key::Backspace => self.picker_input.backspace = true,
                Key::Char(s) => p.list.type_text(s),
                _ => {}
            }
            return true;
        }
        let Some(m) = self.menu.as_mut() else { return false };
        let live: Vec<usize> = (0..m.items.len()).filter(|&i| m.items[i].action.is_some()).collect();
        let pos = m.sel.and_then(|s| live.iter().position(|&i| i == s));
        match k {
            Key::Escape => self.menu = None,
            Key::Down => m.sel = Some(live[pos.map(|p| (p + 1) % live.len()).unwrap_or(0)]),
            Key::Up => m.sel = Some(live[pos.map(|p| (p + live.len() - 1) % live.len()).unwrap_or(live.len() - 1)]),
            Key::Enter => {
                if let Some(a) = m.sel.and_then(|s| m.items[s].action.clone()) {
                    self.menu_action(a);
                }
            }
            _ => self.menu = None,
        }
        true
    }
    /// A left click while the menu or list is open. Returns true if used.
    pub(super) fn overlay_click(&mut self, x: f32, y: f32) -> bool {
        if self.picker.is_some() {
            self.picker_input.clicked = true;
            return true;
        }
        let Some(m) = &self.menu else { return false };
        let hit = (0..m.items.len()).find(|&i| self.menu_item_rect(i).is_some_and(|r| r.contains(x, y)));
        match hit.and_then(|i| self.menu.as_ref().and_then(|m| m.items[i].action.clone())) {
            Some(a) => self.menu_action(a),
            None if hit.is_none() => self.menu = None,
            None => {}
        }
        true
    }
    pub(super) fn draw_overlays(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        if let Some(m) = &self.menu {
            let r = m.rect;
            c.soft_shadow(r, 12.0, 18.0, 0.7);
            c.fill_rrect(r, 12.0, if t.dark { [t.opaque_card[0], t.opaque_card[1], t.opaque_card[2], 248] } else { [250, 250, 253, 252] });
            c.stroke_rrect(r.inset(0.5), 12.0, 1.0, t.wash(60));
            for (i, it) in m.items.iter().enumerate() {
                let row = Rect::new(r.x + 6.0, r.y + 6.0 + i as f32 * ITEM, r.w - 12.0, ITEM);
                if it.action.is_none() {
                    c.fill_rrect(Rect::new(row.x + 4.0, row.y + 3.0, row.w - 8.0, 1.0), 0.0, t.wash(30));
                    c.text(row.x + 10.0, row.y + 21.0, &it.label.to_uppercase(), 10.5, true, t.text_dim);
                    continue;
                }
                let hot = row.contains(self.mx, self.my) || m.sel == Some(i);
                if hot {
                    c.fill_rrect(row, 7.0, [t.accent[0], t.accent[1], t.accent[2], 225]);
                }
                let col = if hot { [255, 255, 255, 255] } else { t.text };
                if it.checked {
                    c.polyline(&[(row.x + 8.0, row.y + 14.0), (row.x + 12.0, row.y + 18.0), (row.x + 19.0, row.y + 9.0)], 1.8, col);
                }
                let label = c.ellipsize(&it.label, 13.5, false, row.w - 34.0);
                c.text(row.x + 26.0, row.y + 19.0, &label, 13.5, false, col);
            }
        }
        if self.picker.is_some() {
            c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 90]);
            let title = {
                let p = self.picker.as_ref().unwrap();
                if p.always { format!("Always open {} with", Self::kind_name(&p.target)) } else { format!("Open {} with", p.target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()) }
            };
            let (w, h, mx, my) = (self.w, self.h, self.mx, self.my);
            let mut input = std::mem::take(&mut self.picker_input);
            (input.mx, input.my) = (mx, my);
            let mut out = Outcome::Open;
            if let Some(p) = self.picker.as_mut() {
                // centred, under its title
                let aw = 340.0f32.min(w - 24.0);
                p.list.anchor = Rect::new((w - aw) / 2.0, (h * 0.12).max(40.0), aw, 1.0);
                let title = c.ellipsize(&title, 15.0, true, aw);
                c.text(p.list.anchor.x + 4.0, p.list.anchor.y - 10.0, &title, 15.0, true, [255, 255, 255, 255]);
                out = p.list.draw(c, &t, w, h, input);
            }
            match out {
                Outcome::Open => {}
                Outcome::Pick(k) => {
                    self.picked(k);
                    self.redraw = true;
                }
                Outcome::Close => {
                    self.picker = None;
                    self.redraw = true;
                }
            }
        }
    }
}
