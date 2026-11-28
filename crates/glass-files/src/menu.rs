//! Context menus (items, empty space, sidebar, tabs), the command bar's drop-downs and "open with another application".
use super::*;
use glass_ui::apps::DesktopApp;
use glass_ui::dropdown::{Dropdown, Input, Outcome};
use glass_ui::{mime, Canvas};

const ITEM: f32 = 28.0;
const SEP: f32 = 9.0;
const MENU_W: f32 = 300.0;
/// Applications listed directly in the menu; the rest are behind "Another application…".
const LISTED: usize = 5;

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    /// None: a separator, or (with a label) an unavailable entry.
    pub cmd: Option<Cmd>,
    pub checked: bool,
    pub shortcut: &'static str,
}
pub(crate) fn item(label: impl Into<String>, cmd: Cmd, shortcut: &'static str) -> Item {
    Item { label: label.into(), cmd: Some(cmd), checked: false, shortcut }
}
fn checked(label: impl Into<String>, cmd: Cmd, on: bool, shortcut: &'static str) -> Item {
    Item { checked: on, ..item(label, cmd, shortcut) }
}
fn sep() -> Item {
    Item { label: String::new(), cmd: None, checked: false, shortcut: "" }
}
fn unless(off: bool, mut i: Item) -> Item {
    if off {
        i.cmd = None;
    }
    i
}

pub struct Menu {
    pub items: Vec<Item>,
    pub rect: Rect,
    pub sel: Option<usize>,
    /// The height of a row (smaller when a long menu has to fit a small window).
    row: f32,
}
pub struct Picker {
    pub target: PathBuf,
    pub always: bool,
    pub list: Dropdown,
    ids: Vec<String>,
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

impl Files {
    fn browser_app(&self) -> String {
        mime::browser_id(&self.browser, &self.apps)
    }
    /// Show a menu at (x, y), kept inside the window.
    pub fn show_menu(&mut self, mut items: Vec<Item>, x: f32, y: f32) {
        // no leading, trailing or doubled separators
        items.dedup_by(|a, b| a.label.is_empty() && b.label.is_empty());
        while items.first().is_some_and(|i| i.label.is_empty()) {
            items.remove(0);
        }
        while items.last().is_some_and(|i| i.label.is_empty()) {
            items.pop();
        }
        if items.is_empty() {
            return;
        }
        let seps = items.iter().filter(|i| i.label.is_empty()).count() as f32;
        let n = items.len() as f32 - seps;
        let row = ((self.h - 20.0 - seps * SEP) / n).clamp(18.0, ITEM);
        let h = n * row + seps * SEP + 12.0;
        let w = MENU_W.min(self.w - 8.0);
        let rect = Rect::new(x.min(self.w - w - 4.0).max(4.0), y.min(self.h - h - 4.0).max(4.0), w, h);
        self.menu = Some(Menu { items, rect, sel: None, row });
        self.picker = None;
        (self.menu_dir, self.menu_was_space) = (None, false);
    }
    pub fn menu_item_rect(&self, i: usize) -> Option<Rect> {
        let m = self.menu.as_ref()?;
        if i >= m.items.len() {
            return None;
        }
        let y: f32 = m.items[..i].iter().map(|x| if x.label.is_empty() { SEP } else { m.row }).sum();
        Some(Rect::new(m.rect.x + 6.0, m.rect.y + 6.0 + y, m.rect.w - 12.0, if m.items[i].label.is_empty() { SEP } else { m.row }))
    }

    /// The menu of the selected item(s).
    pub fn open_item_menu(&mut self, x: f32, y: f32) {
        let sel = self.b().selection();
        let Some(first) = sel.first().cloned() else { return };
        let many = sel.len() > 1;
        let mut items = vec![];
        if self.b().kind == Kind::Trash {
            items = vec![item("Restore", Cmd::Restore, ""), item("Delete for good", Cmd::DeleteForever, "Del"), sep(), item("Properties", Cmd::Properties, "Alt+Enter")];
            return self.show_menu(items, x, y);
        }
        let clip = self.clipboard.has_files();
        let archives = sel.iter().all(|e| !e.is_dir && archive::is_archive(&e.path));
        let searching = matches!(self.b().kind, Kind::Search(_));
        if many {
            items.push(item("Open", Cmd::Open, "Enter"));
            if sel.iter().all(|e| e.is_dir) {
                items.push(item("Open each in a new tab", Cmd::OpenInTab, ""));
            }
        } else if first.is_dir {
            items.extend([item("Open", Cmd::Open, "Enter"), item("Open in new tab", Cmd::OpenInTab, "Ctrl+Enter"), item("Open in new window", Cmd::OpenWindow, ""), item("Open in terminal", Cmd::Terminal, "F4")]);
            if self.pins.contains(&first.path) {
                items.push(item("Unpin from sidebar", Cmd::Unpin(first.path.clone()), ""));
            } else {
                items.push(item("Pin to sidebar", Cmd::Pin(first.path.clone()), ""));
            }
            let m = "inode/directory";
            let assoc = mime::Associations::load();
            let others: Vec<DesktopApp> = assoc.candidates(m, &self.apps, &self.browser_app()).into_iter().filter(|a| a.id != "glass-files.desktop").take(LISTED).cloned().collect();
            items.extend(others.iter().map(|a| item(format!("Open with {}", a.name), Cmd::OpenWith(a.id.clone()), "")));
        } else {
            let m = mime::mime_of(&first.path);
            let assoc = mime::Associations::load();
            let browser = self.browser_app();
            let default = assoc.default_for(&m, &self.apps, &browser).map(|a| (a.id.clone(), a.name.clone()));
            if first.is_exec {
                items.push(item("Run", Cmd::RunProgram(first.path.clone()), ""));
                items.push(item("Open as text", Cmd::OpenAsText, ""));
            }
            if !(first.is_exec && default.is_none()) {
                items.push(item(match &default { Some((_, n)) => format!("Open with {n}"), None => "Open".into() }, Cmd::Open, if first.is_exec { "" } else { "Enter" }));
            }
            let others: Vec<DesktopApp> = assoc.candidates(&m, &self.apps, &browser).into_iter().filter(|a| Some(&a.id) != default.as_ref().map(|d| &d.0)).take(LISTED).cloned().collect();
            items.extend(others.iter().map(|a| item(format!("Open with {}", a.name), Cmd::OpenWith(a.id.clone()), "")));
            items.push(item("Open with another application…", Cmd::OpenOther, ""));
            items.push(item(format!("Always open {} with…", kind_name(&first.path)), Cmd::AlwaysWith, ""));
        }
        if searching {
            items.push(item("Show in folder", Cmd::ShowInFolder, ""));
        }
        items.push(sep());
        if archives {
            items.push(item(if many { "Extract all here" } else { "Extract here" }, Cmd::ExtractHere, ""));
        }
        items.push(item("Compress…", Cmd::Compress, ""));
        if sel.iter().all(|e| !e.is_dir) && self.bluetooth {
            items.push(item("Send with Bluetooth…", Cmd::BluetoothMenu, ""));
        }
        items.push(sep());
        items.extend([item("Cut", Cmd::Cut, "Ctrl+X"), item("Copy", Cmd::Copy, "Ctrl+C")]);
        if !many && first.is_dir {
            items.push(unless(!clip, item("Paste into folder", Cmd::PasteInto(first.path.clone()), "")));
        }
        items.extend([item("Copy path", Cmd::CopyPath, "Ctrl+Shift+C"), unless(searching, item("Duplicate", Cmd::Duplicate, "")), unless(searching, item("Make link", Cmd::MakeLink, ""))]);
        items.push(sep());
        if !many && !first.is_dir && printable(&first.path) {
            items.push(item("Print…", Cmd::Print, ""));
        }
        items.push(item("Change icon…", Cmd::ChangeIcon, ""));
        items.extend([item(if many { "Rename all…" } else { "Rename" }, Cmd::Rename, "F2"), item("Move to Trash", Cmd::Delete, "Del"), item("Delete for good", Cmd::DeleteForever, "Shift+Del"), sep(), item("Properties", Cmd::Properties, "Alt+Enter")]);
        self.show_menu(items, x, y);
    }
    fn sort_items(&self) -> Vec<Item> {
        let s = self.b().sort;
        let mut v: Vec<Item> = [("Sort by name", SortKey::Name), ("Sort by size", SortKey::Size), ("Sort by type", SortKey::Type), (if self.b().kind == Kind::Trash { "Sort by date deleted" } else { "Sort by date changed" }, SortKey::Modified)].into_iter().map(|(l, k)| checked(l, Cmd::SortBy(k), s.key == k, "")).collect();
        v.extend([sep(), checked("Ascending", Cmd::SortDirection(false), !s.descending, ""), checked("Descending", Cmd::SortDirection(true), s.descending, "")]);
        v
    }
    fn view_items(&self) -> Vec<Item> {
        vec![
            checked("Details", Cmd::SetView(View::Details), self.view == View::Details, "Ctrl+1"),
            checked("Icons", Cmd::SetView(View::Grid), self.view == View::Grid, "Ctrl+2"),
            sep(),
            checked("Hidden files", Cmd::ToggleHidden, self.b().show_hidden, "Ctrl+H"),
            checked("Preview pane", Cmd::TogglePreview, self.preview, "Alt+P"),
        ]
    }
    fn new_items(&self) -> Vec<Item> {
        vec![item("New folder", Cmd::NewFolder, "Ctrl+Shift+N"), item("New text file", Cmd::NewTextFile, ""), item("New script", Cmd::NewScript, ""), sep(), item("New tab", Cmd::NewTab, "Ctrl+T"), item("New window", Cmd::OpenWindow, "Ctrl+N")]
    }
    /// The menu of the empty part of a folder.
    pub fn open_space_menu(&mut self, x: f32, y: f32) {
        let mut items;
        match self.b().kind {
            Kind::Trash => {
                let empty = self.b().total() == 0;
                items = vec![unless(empty, item("Restore everything", Cmd::RestoreAll, "")), unless(empty, item("Empty Trash", Cmd::EmptyTrash, "")), sep()];
                items.extend(self.sort_items());
                items.extend([sep(), item("Refresh", Cmd::Refresh, "F5")]);
            }
            _ => {
                let folder = self.here().is_some();
                let clip = self.clipboard.has_files();
                items = if folder { self.new_items() } else { vec![] };
                items.extend([sep(), unless(!(clip && folder), item("Paste", Cmd::Paste, "Ctrl+V")), unless(self.undo.is_empty(), item("Undo", Cmd::Undo, "Ctrl+Z")), sep()]);
                items.extend(self.view_items());
                items.extend([sep(), item("Sort by…", Cmd::SortBy(self.b().sort.key), ""), item("Select all", Cmd::SelectAll, "Ctrl+A"), item("Refresh", Cmd::Refresh, "F5"), item("Open in terminal", Cmd::Terminal, "F4"), item("Properties", Cmd::Properties, "Alt+Enter")]);
            }
        }
        self.show_menu(items, x, y);
        self.menu_was_space = true;
    }
    /// Right-click on a sidebar entry, a breadcrumb or a tab.
    pub(super) fn control_menu(&mut self, h: &str, x: f32, y: f32) {
        let mut folder = None;
        let items = if let Some(p) = h.strip_prefix("place:").or_else(|| h.strip_prefix("pin:")).or_else(|| h.strip_prefix("crumb:")) {
            let p = PathBuf::from(p);
            folder = Some(p.clone());
            let mut v = vec![item("Open in new tab", Cmd::OpenInTab, ""), item("Open in new window", Cmd::OpenWindow, ""), item("Open in terminal", Cmd::Terminal, ""), item("Copy path", Cmd::CopyPath, "")];
            if self.clipboard.has_files() {
                v.push(item("Paste into folder", Cmd::PasteInto(p.clone()), ""));
            }
            if self.pins.contains(&p) {
                v.extend([sep(), item("Unpin from sidebar", Cmd::Unpin(p), "")]);
            }
            v
        } else if h == "trash" {
            vec![unless(trash::list().is_empty(), item("Empty Trash", Cmd::EmptyTrash, ""))]
        } else if let Some(dev) = h.strip_prefix("drive:").or_else(|| h.strip_prefix("eject:")) {
            let Some(d) = self.drives.iter().find(|d| d.device == dev) else { return };
            let mut v = vec![item(if d.mounted.is_some() { "Open" } else { "Mount and open" }, Cmd::OpenDrive(dev.into()), "")];
            if d.removable {
                v.push(item("Eject", Cmd::Eject(dev.into()), ""));
            } else if d.mounted.is_some() {
                v.push(item("Unmount", Cmd::Unmount(dev.into()), ""));
            }
            v
        } else if let Some(k) = h.strip_prefix("tab:").and_then(|k| k.parse::<usize>().ok()) {
            self.tab = k.min(self.tabs.len() - 1);
            vec![item("Duplicate tab", Cmd::NewTab, "Ctrl+T"), item("Close tab", Cmd::CloseTab, "Ctrl+W")]
        } else {
            return;
        };
        self.show_menu(items, x, y);
        self.menu_dir = folder;
    }
    /// A button of the command bar.
    pub(super) fn command_bar(&mut self, label: &str) {
        let at = self.hit(&format!("cmd:{label}")).map(|r| (r.x, r.bottom() + 4.0)).unwrap_or((20.0, 100.0));
        match label {
            "New" => {
                let items = self.new_items();
                self.show_menu(items, at.0, at.1);
            }
            "Sort" => {
                let items = self.sort_items();
                self.show_menu(items, at.0, at.1);
            }
            "View" => {
                let items = self.view_items();
                self.show_menu(items, at.0, at.1);
            }
            "Cut" => self.run(Cmd::Cut),
            "Copy" => self.run(Cmd::Copy),
            "Paste" => self.run(Cmd::Paste),
            "Rename" => self.run(Cmd::Rename),
            "Delete" => self.run(Cmd::Delete),
            "Extract all" => self.run(Cmd::ExtractHere),
            "Compress" => self.run(Cmd::Compress),
            "Restore" => self.run(Cmd::Restore),
            "Restore all" => self.run(Cmd::RestoreAll),
            "Empty Trash" => self.run(Cmd::EmptyTrash),
            "Undo" => self.run(Cmd::Undo),
            _ => {}
        }
    }

    pub(crate) fn run_with(&mut self, app: &str, file: &Path) {
        let Some(a) = self.apps.iter().find(|a| a.id == app).cloned() else { return };
        let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.status = Some(match (self.runner)(&mime::open_with(&a, file)) {
            Ok(()) => format!("Opened {name} with {}", a.name),
            Err(e) => format!("Could not open: {e}"),
        });
    }
    /// A command from a menu.
    pub fn menu_action(&mut self, cmd: Cmd) {
        if self.menu.take().is_none() {
            return;
        }
        // a menu about a sidebar folder or breadcrumb acts on that folder
        if let Some(dir) = self.menu_dir.take() {
            match cmd {
                Cmd::OpenInTab => return self.new_tab(dir),
                Cmd::OpenWindow => return self.new_windows.push(dir),
                Cmd::CopyPath => {
                    let _ = self.clipboard.set_text(&dir.display().to_string());
                    self.status = Some("Copied the path".into());
                    return;
                }
                Cmd::Terminal => {
                    // the terminal command uses the selection or the current folder
                    let (here, tab) = (self.b().dir.clone(), self.tab);
                    self.navigate(dir);
                    self.run(Cmd::Terminal);
                    let status = self.status.clone();
                    self.tab = tab;
                    self.navigate(here);
                    self.status = status;
                    return;
                }
                _ => {}
            }
        }
        if matches!(cmd, Cmd::SortBy(k) if k == self.b().sort.key) && self.menu_was_space {
            // "Sort by…" in the folder menu opens the sorting menu
            let items = self.sort_items();
            let (x, y) = (self.mx, self.my);
            self.menu_was_space = false;
            return self.show_menu(items, x, y);
        }
        self.run(cmd);
    }
    pub fn choose_application(&mut self, always: bool) {
        let Some(p) = self.b().selected_paths().first().cloned().or_else(|| self.b().cursor().map(|e| e.path.clone())) else { return };
        self.choose_application_for(p, always);
    }
    pub(crate) fn choose_application_for(&mut self, target: PathBuf, always: bool) {
        if self.apps.is_empty() {
            self.status = Some("No applications were found".into());
            return;
        }
        let kind = mime::mime_of(&target);
        let current = mime::Associations::load().default_for(&kind, &self.apps, &self.browser_app()).map(|a| a.id.clone());
        let names = self.apps.iter().map(|a| a.name.clone()).collect();
        let at = current.and_then(|c| self.apps.iter().position(|a| a.id == c)).unwrap_or(0);
        let list = Dropdown::new(names, at, Rect::new(0.0, 0.0, 320.0, 1.0)).with_search();
        let ids = self.apps.iter().map(|a| a.id.clone()).collect();
        self.picker = Some(Picker { target, always, list, ids });
        self.picker_input = Input::default();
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
                self.status = Some(format!("{} now opens {}", a.name, kind_name(&p.target)));
            }
        }
    }
    /// Keys while a menu or the application list is open. Returns true if used.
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
        let live: Vec<usize> = (0..m.items.len()).filter(|&i| m.items[i].cmd.is_some()).collect();
        let pos = m.sel.and_then(|s| live.iter().position(|&i| i == s));
        match k {
            Key::Escape => self.menu = None,
            Key::Down if !live.is_empty() => m.sel = Some(live[pos.map(|p| (p + 1) % live.len()).unwrap_or(0)]),
            Key::Up if !live.is_empty() => m.sel = Some(live[pos.map(|p| (p + live.len() - 1) % live.len()).unwrap_or(live.len() - 1)]),
            Key::Enter => {
                if let Some(a) = m.sel.and_then(|s| m.items[s].cmd.clone()) {
                    self.menu_action(a);
                }
            }
            _ => self.menu = None,
        }
        true
    }
    /// A left click while a menu or list is open. Returns true if used.
    pub(super) fn overlay_click(&mut self, x: f32, y: f32) -> bool {
        if self.picker.is_some() {
            self.picker_input.clicked = true;
            return true;
        }
        let Some(m) = &self.menu else { return false };
        let hit = (0..m.items.len()).find(|&i| self.menu_item_rect(i).is_some_and(|r| r.contains(x, y)));
        match hit.and_then(|i| self.menu.as_ref().and_then(|m| m.items[i].cmd.clone())) {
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
                let Some(row) = self.menu_item_rect(i) else { continue };
                if it.label.is_empty() {
                    c.fill_rrect(Rect::new(row.x + 6.0, row.y + SEP / 2.0, row.w - 12.0, 1.0), 0.0, t.wash(30));
                    continue;
                }
                let live = it.cmd.is_some();
                let hot = live && (row.contains(self.mx, self.my) || m.sel == Some(i));
                if hot {
                    c.fill_rrect(row, 7.0, [t.accent[0], t.accent[1], t.accent[2], 225]);
                }
                let col = if hot { [255, 255, 255, 255] } else if live { t.text } else { t.wash(90) };
                let mid = row.y + row.h / 2.0;
                if it.checked {
                    c.polyline(&[(row.x + 8.0, mid), (row.x + 12.0, mid + 4.0), (row.x + 19.0, mid - 5.0)], 1.8, col);
                }
                let sw = if it.shortcut.is_empty() { 0.0 } else { c.text_width(it.shortcut, 11.5, false) + 10.0 };
                let label = c.ellipsize(&it.label, 13.5, false, row.w - 34.0 - sw);
                c.text(row.x + 26.0, mid + 4.8, &label, 13.5, false, col);
                if sw > 0.0 {
                    c.text(row.right() - sw, mid + 4.0, it.shortcut, 11.5, false, if hot { col } else { t.text_dim });
                }
            }
        }
        if self.picker.is_some() {
            c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 90]);
            let title = {
                let p = self.picker.as_ref().unwrap();
                if p.always { format!("Always open {} with", kind_name(&p.target)) } else { format!("Open {} with", p.target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()) }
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

/// Files the print window takes: PDF, pictures and the usual text files.
fn printable(p: &std::path::Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    ["pdf", "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "txt", "md", "markdown", "log", "csv", "json", "toml", "yaml", "yml", "ini", "conf", "sh", "py", "rs", "c", "h", "js", "html", "css", "xml"].contains(&ext.as_str())
}
