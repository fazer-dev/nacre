//! Small pop-up UI owned by the shell: the right-click menu (pin / unpin / close) and the snap-layout flyout that
//! appears when hovering a window's maximize button. A child module of `desktop`.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub enum CtxAct {
    Pin(String),
    Unpin(String),
    /// Close the window with this window id.
    Close(u32),
    /// Bring the window with this id back and focus it.
    Show(u32),
    Page(usize),
    OpenApp(AppKind),
    ToggleTheme,
    ToggleMax(u32),
    Minimize(u32),
    Snap(u32, usize, usize),
    Logout,
    EditWidgets,
    MoveToDesktop(u32, usize),
    /// Turn the electric border on or off for the application of this window.
    Electric(u32, bool),
    /// Move a pin toward the start (-1) or the end (+1) of the taskbar.
    ShiftPin(String, i32),
    HideStart,
    RemoveWidget(usize),
    AddWidget(&'static str),
    WidgetSize(usize, usize),
    WidgetCard(usize),
    WidgetFont(usize),
    /// One step larger (true) or smaller.
    WidgetText(usize, bool),
    WidgetBold(usize),
    WidgetLettersReset(usize),
    EditShortcut(usize),
    AppIcon(String),
    WidgetStyle(usize, usize),
    /// Start a desktop-entry action ("New Window", ...).
    Launch(Vec<String>),
    /// A new sticky note at this point.
    NewSticky(f32, f32),
    EditSticky(u64),
    StickyColours(u64),
    DuplicateSticky(u64),
    CopySticky(u64),
    DeleteSticky(u64),
}
#[derive(Clone, Debug)]
pub struct CtxMenu {
    pub rect: Rect,
    pub items: Vec<(String, CtxAct)>,
}
const CTX_W: f32 = 232.0;
const CTX_ROW: f32 = 36.0;

/// Snap layouts: each zone is (x, y, w, h) as fractions of the work area.
pub const SNAP_LAYOUTS: [&[(f32, f32, f32, f32)]; 6] = [
    &[(0.0, 0.0, 0.5, 1.0), (0.5, 0.0, 0.5, 1.0)],
    &[(0.0, 0.0, 0.667, 1.0), (0.667, 0.0, 0.333, 1.0)],
    &[(0.0, 0.0, 0.333, 1.0), (0.333, 0.0, 0.667, 1.0)],
    &[(0.0, 0.0, 0.333, 1.0), (0.333, 0.0, 0.334, 1.0), (0.667, 0.0, 0.333, 1.0)],
    &[(0.0, 0.0, 0.5, 1.0), (0.5, 0.0, 0.5, 0.5), (0.5, 0.5, 0.5, 0.5)],
    &[(0.0, 0.0, 0.5, 0.5), (0.5, 0.0, 0.5, 0.5), (0.0, 0.5, 0.5, 0.5), (0.5, 0.5, 0.5, 0.5)],
];
const THUMB_W: f32 = 76.0;
const THUMB_H: f32 = 52.0;
const SNAP_GAP: f32 = 10.0;
const SNAP_PAD: f32 = 14.0;
/// How long the pointer must rest on the maximize button before the flyout opens.
pub const SNAP_DELAY_MS: f32 = 320.0;

impl Desktop {
    // ------------------------------------------------------------------ right-click menu
    pub fn pointer_button_right(&mut self, down: bool) {
        if down {
            self.rclicked = true;
        }
    }
    fn has_two_graphics_cards(&mut self) -> bool {
        *self.two_cards.get_or_insert_with(|| crate::graphics::cards(&crate::graphics::Roots::default()).len() > 1)
    }
    /// The installed-app index behind a launcher/taskbar thing, if it has a desktop entry.
    fn installed_for_window(&self, wid: u32) -> Option<usize> {
        let w = self.windows.iter().find(|w| w.id == wid)?;
        let AppKind::External(eid) = w.app else { return None };
        (0..self.installed.len()).find(|&i| self.app_matches(i, eid))
    }
    fn pin_item(&self, idx: usize) -> (String, CtxAct) {
        let id = self.installed[idx].id.clone();
        if self.settings.dock_pins.contains(&id) {
            ("Unpin from taskbar".into(), CtxAct::Unpin(id))
        } else {
            ("Pin to taskbar".into(), CtxAct::Pin(id))
        }
    }
    fn open_ctx(&mut self, items: Vec<(String, CtxAct)>, anchor: Rect) {
        if items.is_empty() {
            self.ctx = None;
            return;
        }
        let (w, h) = (CTX_W, items.len() as f32 * CTX_ROW + 12.0);
        // open away from the taskbar (toward the middle of the screen)
        let (mut x, mut y) = match self.bar_pos() {
            1 => (anchor.right() + 10.0, anchor.y + anchor.h / 2.0 - h / 2.0),
            3 => (anchor.x - w - 10.0, anchor.y + anchor.h / 2.0 - h / 2.0),
            2 => (anchor.x + anchor.w / 2.0 - w / 2.0, anchor.bottom() + 10.0),
            _ => (anchor.x + anchor.w / 2.0 - w / 2.0, anchor.y - h - 10.0),
        };
        let screen = self.screen_of(anchor);
        x = x.clamp(screen.x + 8.0, (screen.right() - w - 8.0).max(screen.x + 8.0));
        y = y.clamp(screen.y + 8.0, (screen.bottom() - h - 8.0).max(screen.y + 8.0));
        self.ctx = Some(CtxMenu { rect: Rect::new(x, y, w, h), items });
        self.ctx_anim = Spring::new(0.0, SPRING_POP);
        self.ctx_anim.target = 1.0;
    }
    /// Handle a pending right click: open the menu for what is under the pointer (or close it).
    pub(super) fn handle_right_click(&mut self) {
        if !std::mem::take(&mut self.rclicked) {
            return;
        }
        let (mx, my) = (self.ui.mx, self.ui.my);
        if self.tray_pointer(crate::tray::Click::Context) {
            self.ctx = None;
            return;
        }
        let screen = self.screen_at(mx, my);
        let had_menu = self.ctx.take().is_some();
        if self.widgets.edit {
            // in the widget editor: a widget's menu, else the editor's own; never the desktop's
            if self.widget_gallery_rect().contains(mx, my) {
                return;
            }
            match self.widget_at(mx, my) {
                Some(i) => self.widget_menu(i, mx, my),
                None if !had_menu => self.widget_editor_menu(mx, my),
                None => {}
            }
            return;
        }
        if self.overview {
            return;
        }
        if self.launcher_open {
            let entries = self.launcher_entries();
            let vis = self.launcher_visible(entries.len());
            if let Some(slot) = (0..vis.len()).find(|&s| self.launcher_tile(s).contains(mx, my)) {
                if let LaunchTarget::Installed(argv) = &entries[vis.start + slot].target {
                    if let Some(idx) = self.installed.iter().position(|a| &crate::apps::launch_argv(a) == argv) {
                        let anchor = Rect::new(mx - 4.0, my - 4.0, 8.0, 8.0);
                        let mut items: Vec<(String, CtxAct)> = self.installed[idx].actions.iter().map(|a| (a.name.clone(), CtxAct::Launch(a.argv.clone()))).collect();
                        if self.has_two_graphics_cards() {
                            items.push(("Run on the other graphics card".into(), CtxAct::Launch(crate::graphics::on_other_card(&crate::apps::launch_argv(&self.installed[idx])))));
                        }
                        items.push(("Change icon…".into(), CtxAct::AppIcon(self.installed[idx].id.clone())));
                        items.push(self.pin_item(idx));
                        self.open_ctx(items, Rect::new(anchor.x, anchor.y - 12.0, anchor.w, anchor.h));
                        if let Some(m) = self.ctx.as_mut() {
                            m.rect.y = (my + 6.0).min(screen.bottom() - m.rect.h - 8.0);
                            m.rect.x = (mx + 6.0).min(screen.right() - m.rect.w - 8.0);
                        }
                    }
                }
            }
            return;
        }
        if self.qs_open || self.power_open || self.calendar_open {
            self.qs_open = false;
            self.calendar_open = false;
            self.power_open = false;
            return;
        }
        if !self.bar_contains(mx, my) {
            match self.topmost_at(mx, my) {
                Some(i) if my < self.windows[i].rect.y + self.title_height_of(i) => {
                    let wid = self.windows[i].id;
                    self.title_menu(wid, mx, my);
                }
                Some(_) => {}
                None => match self.widget_at(mx, my) {
                    Some(i) => self.widget_menu(i, mx, my),
                    None => self.desktop_menu(mx, my),
                },
            }
            return;
        }
        let slots = self.dock_slots();
        for (i, slot) in slots.iter().enumerate() {
            let r = self.dock_item(i);
            if !r.contains(mx, my) {
                continue;
            }
            let mut items: Vec<(String, CtxAct)> = vec![];
            let wins: Vec<usize> = match slot {
                DockSlot::Launcher => {
                    items.push(("Taskbar settings…".into(), CtxAct::Page(P_TASKBAR)));
                    items.push(("Hide this button".into(), CtxAct::HideStart));
                    vec![]
                }
                DockSlot::App(a) => {
                    items.push(("Change icon…".into(), CtxAct::AppIcon(bar_items::builtin_key(APPS[*a].kind).into())));
                    items.push(("Unpin from taskbar".into(), CtxAct::Unpin(bar_items::builtin_key(APPS[*a].kind).into())));
                    (0..self.windows.len()).filter(|&k| self.windows[k].app == APPS[*a].kind && !self.windows[k].closing).collect()
                }
                DockSlot::Pinned(p) => {
                    // the app's own actions first (New Window, ...), then pin/unpin
                    items.extend(self.installed[*p].actions.iter().map(|a| (a.name.clone(), CtxAct::Launch(a.argv.clone()))));
                    items.push(("Change icon…".into(), CtxAct::AppIcon(self.installed[*p].id.clone())));
                    items.push(self.pin_item(*p));
                    self.windows_of(*p)
                }
                DockSlot::Window(id) => {
                    if let Some(idx) = self.installed_for_window(*id) {
                        items.push(self.pin_item(idx));
                    } else if let Some(key) = self.slot_key(*slot) {
                        items.push(("Pin to taskbar".into(), CtxAct::Pin(key)));
                    }
                    self.windows.iter().position(|w| w.id == *id).into_iter().collect()
                }
            };
            if matches!(slot, DockSlot::App(_) | DockSlot::Pinned(_)) {
                if let Some(key) = self.slot_key(*slot) {
                    let shown = self.shown_pins();
                    let at = shown.iter().position(|p| *p == key).unwrap_or(0);
                    let (back, on) = if self.bar_vertical() { ("Move up", "Move down") } else { ("Move left", "Move right") };
                    if at > 0 {
                        items.push((back.into(), CtxAct::ShiftPin(key.clone(), -1)));
                    }
                    if at + 1 < shown.len() {
                        items.push((on.into(), CtxAct::ShiftPin(key, 1)));
                    }
                }
            }
            if let Some(&k) = wins.last() {
                if self.windows[k].minimized {
                    items.push(("Restore window".into(), CtxAct::Show(self.windows[k].id)));
                }
                items.push((if wins.len() > 1 { "Close newest window".into() } else { "Close window".into() }, CtxAct::Close(self.windows[k].id)));
            }
            self.open_ctx(items, r);
            return;
        }
        self.bar_menu(mx, my);
    }
    pub fn ctx_item_rect(&self, k: usize) -> Option<Rect> {
        let m = self.ctx.as_ref()?;
        (k < m.items.len()).then(|| Rect::new(m.rect.x + 6.0, m.rect.y + 6.0 + k as f32 * CTX_ROW, m.rect.w - 12.0, CTX_ROW))
    }
    pub fn apply_ctx(&mut self, act: CtxAct) {
        match act {
            CtxAct::Pin(id) => self.pin(&id),
            CtxAct::Unpin(id) => self.unpin(&id),
            CtxAct::ShiftPin(id, by) => self.shift_pin(&id, by),
            CtxAct::HideStart => {
                self.settings.bar_launcher = false;
                self.settings_dirty = true;
                self.notify("Start button hidden", "The Super key still opens the start menu. Bring it back in Settings → Desktop & Taskbar.");
            }
            CtxAct::Close(wid) => {
                if let Some(i) = self.windows.iter().position(|w| w.id == wid) {
                    match self.windows[i].app {
                        AppKind::External(eid) => self.events.push(ShellEvent::Close { id: eid }),
                        _ => self.windows[i].closing = true,
                    }
                }
            }
            CtxAct::Electric(wid, on) => {
                if let Some(key) = self.windows.iter().position(|w| w.id == wid).and_then(|i| self.window_app_key(i)) {
                    self.set_electric(&key, on);
                }
            }
            CtxAct::Logout => self.events.push(ShellEvent::Quit),
            CtxAct::EditWidgets => self.toggle_widget_edit(),
            CtxAct::NewSticky(x, y) => {
                self.new_note(x, y);
            }
            CtxAct::EditSticky(id) => self.edit_note(id),
            CtxAct::StickyColours(id) => self.show_note_colours(id),
            CtxAct::DuplicateSticky(id) => self.duplicate_note(id),
            CtxAct::CopySticky(id) => self.copy_note(id),
            CtxAct::DeleteSticky(id) => self.ask_delete_note(id),
            CtxAct::MoveToDesktop(wid, d) => self.move_window_to_desktop(wid, d),
            CtxAct::RemoveWidget(i) => self.remove_widget(i),
            CtxAct::AddWidget(kind) => {
                self.add_widget(kind);
            }
            CtxAct::WidgetSize(i, s) => self.set_widget_size(i, s),
            CtxAct::WidgetCard(i) => self.toggle_widget_card(i),
            CtxAct::WidgetFont(i) => self.open_widget_font_picker(i),
            CtxAct::WidgetText(i, larger) => self.step_widget_text(i, larger),
            CtxAct::WidgetBold(i) => self.toggle_widget_bold(i),
            CtxAct::WidgetLettersReset(i) => self.reset_widget_letters(i),
            CtxAct::EditShortcut(i) => self.edit_shortcut(i, false),
            CtxAct::AppIcon(id) => self.choose_app_icon(&id),
            CtxAct::WidgetStyle(i, k) => self.set_widget_style(i, k),
            CtxAct::Launch(argv) => self.events.push(ShellEvent::Launch { argv }),
            CtxAct::Page(p) => self.open_settings_page(p),
            CtxAct::OpenApp(k) => self.open_app(k),
            CtxAct::ToggleTheme => {
                self.settings.theme = if self.tokens.dark { 0 } else { 1 };
                self.settings_dirty = true;
            }
            CtxAct::ToggleMax(wid) => {
                if let Some(i) = self.windows.iter().position(|w| w.id == wid) {
                    self.toggle_maximize_at(i);
                }
            }
            CtxAct::Minimize(wid) => {
                if let Some(i) = self.windows.iter().position(|w| w.id == wid) {
                    self.minimize_at(i);
                }
            }
            CtxAct::Snap(wid, l, z) => {
                if let Some(i) = self.windows.iter().position(|w| w.id == wid) {
                    self.snap_window(i, l, z);
                }
            }
            CtxAct::Show(wid) => {
                if let Some(i) = self.windows.iter().position(|w| w.id == wid) {
                    let mut w = self.windows.remove(i);
                    w.minimized = false;
                    self.windows.push(w);
                }
            }
        }
    }
    /// A left click while a menu is open: run the item under the pointer; any click closes the menu. Returns true if consumed.
    pub(super) fn ctx_click(&mut self) -> bool {
        let Some(m) = self.ctx.clone() else { return false };
        let (mx, my) = (self.ui.mx, self.ui.my);
        self.ctx = None;
        self.ui.clicked = false;
        if let Some(k) = (0..m.items.len()).find(|&k| Rect::new(m.rect.x + 6.0, m.rect.y + 6.0 + k as f32 * CTX_ROW, m.rect.w - 12.0, CTX_ROW).contains(mx, my)) {
            self.apply_ctx(m.items[k].1.clone());
        }
        true
    }
    pub(super) fn draw_ctx_menu(&mut self, c: &mut Canvas, dt: f32, instant: bool) -> bool {
        let Some(m) = self.ctx.clone() else { return false };
        self.ctx_anim.step(dt, instant);
        let t = self.tokens.clone();
        let e = self.ctx_anim.unit();
        c.begin_layer(Rect::new(m.rect.x - 30.0, m.rect.y - 30.0, m.rect.w + 60.0, m.rect.h + 60.0), e);
        c.set_layer_transform(glass_ui::anim::popup_scale(self.settings.anim_window, 0.94, self.ctx_anim.x), (m.rect.x + m.rect.w / 2.0, m.rect.y + m.rect.h / 2.0));
        c.soft_shadow(m.rect, 16.0, 18.0, 0.6);
        c.glass(m.rect, t.rad(16.0), &t);
        for (k, (label, act)) in m.items.iter().enumerate() {
            let r = Rect::new(m.rect.x + 6.0, m.rect.y + 6.0 + k as f32 * CTX_ROW, m.rect.w - 12.0, CTX_ROW);
            c.cursor_area(r, "pointer");
            let hov = r.contains(self.ui.mx, self.ui.my);
            if hov {
                c.fill_rrect(r, 10.0, [t.accent[0], t.accent[1], t.accent[2], 190]);
            }
            let col = if hov { [255, 255, 255, 255] } else if matches!(act, CtxAct::Close(_)) { t.danger } else { t.text };
            c.text(r.x + 14.0, r.y + 23.0, label, 14.0, false, col);
        }
        c.end_layer();
        self.ctx_anim.animating()
    }

    // ------------------------------------------------------------------ snap layouts
    pub fn snap_flyout_rect(&self, win: Rect) -> Rect {
        let b = maximize_rect(win);
        let (cols, rows) = (3.0, 2.0);
        let w = SNAP_PAD * 2.0 + cols * THUMB_W + (cols - 1.0) * SNAP_GAP;
        let h = SNAP_PAD * 2.0 + rows * THUMB_H + (rows - 1.0) * SNAP_GAP;
        let s = self.screen_of(win);
        let x = (b.x + b.w / 2.0 - w / 2.0).clamp(s.x + 8.0, (s.right() - w - 8.0).max(s.x + 8.0));
        Rect::new(x, (b.bottom() + 8.0).min(s.bottom() - h - 8.0), w, h)
    }
    /// Rect of thumbnail `layout` inside the flyout.
    pub fn snap_thumb_rect(&self, fly: Rect, layout: usize) -> Rect {
        let (col, row) = (layout % 3, layout / 3);
        Rect::new(fly.x + SNAP_PAD + col as f32 * (THUMB_W + SNAP_GAP), fly.y + SNAP_PAD + row as f32 * (THUMB_H + SNAP_GAP), THUMB_W, THUMB_H)
    }
    /// Rect of zone `zone` of `layout` inside its thumbnail.
    pub fn snap_zone_in_thumb(&self, thumb: Rect, layout: usize, zone: usize) -> Rect {
        let (fx, fy, fw, fh) = SNAP_LAYOUTS[layout][zone];
        Rect::new(thumb.x + fx * thumb.w + 2.0, thumb.y + fy * thumb.h + 2.0, fw * thumb.w - 4.0, fh * thumb.h - 4.0)
    }
    /// The real window rect a zone maps to (work area with a small margin and gutter).
    /// The zone's rectangle on the screen where windows are being snapped (under the pointer while dragging, else the
    /// top window's).
    pub fn snap_target(&self, layout: usize, zone: usize) -> Rect {
        let screen = if matches!(&self.drag, Some(d) if matches!(d.kind, DragKind::Move { .. })) { self.screen_at(self.ui.mx, self.ui.my) } else { self.top_index().map(|i| self.screen_of(self.windows[i].rect)).unwrap_or_else(|| self.primary()) };
        self.snap_target_in(layout, zone, screen)
    }
    pub fn snap_target_in(&self, layout: usize, zone: usize, screen: Rect) -> Rect {
        let wa = self.work_area_in(screen);
        let (fx, fy, fw, fh) = SNAP_LAYOUTS[layout][zone];
        // neighbouring zones are exactly the chosen gap apart; outer edges line up with a maximized window's
        let g = self.settings.win_gap_split;
        let (w, h) = (wa.w + g, wa.h + g);
        Rect::new(wa.x + fx * w, wa.y + fy * h, (fw * w - g).max(60.0), (fh * h - g).max(60.0))
    }
    /// Move a window into a zone of a layout (it counts as "maximized-like": the restore button returns it).
    pub fn snap_window(&mut self, i: usize, layout: usize, zone: usize) {
        let screen = self.screen_of(self.windows[i].rect);
        self.snap_window_on(i, layout, zone, screen);
    }
    pub fn snap_window_on(&mut self, i: usize, layout: usize, zone: usize, screen: Rect) {
        let target = self.snap_target_in(layout, zone, screen);
        if self.windows[i].restore.is_none() {
            self.windows[i].restore = Some(self.windows[i].rect);
        }
        self.windows[i].rect = target;
        self.snapped.insert(self.windows[i].id, (layout, zone));
        self.notify_resized(i);
    }
    /// Track hovering the maximize button; opens/closes the flyout. Returns true while something is animating.
    pub(super) fn update_snap(&mut self, dt: f32, instant: bool) -> bool {
        let (mx, my) = (self.ui.mx, self.ui.my);
        let blocked = self.launcher_open || self.qs_open || self.power_open || self.ctx.is_some() || self.drag.is_some();
        let hovered = if blocked { None } else { self.topmost_at(mx, my).filter(|&i| self.windows[i].fs_restore.is_none() && my < self.windows[i].rect.y + self.title_height_of(i) && maximize_rect(self.windows[i].rect).contains(mx, my)) };
        match (hovered, self.snap_win) {
            (Some(i), _) => {
                let id = self.windows[i].id;
                if self.snap_hover.0 != id {
                    self.snap_hover = (id, 0.0);
                    self.snap_win = None;
                }
                self.snap_hover.1 += dt;
                if self.snap_win.is_none() && (instant || self.snap_hover.1 >= SNAP_DELAY_MS) {
                    self.snap_win = Some(id);
                    self.snap_anim = Spring::new(0.0, SPRING_POP);
                }
            }
            (None, Some(id)) => {
                // stay open while the pointer travels from the button into the flyout
                let keep = self.windows.iter().find(|w| w.id == id).map(|w| {
                    let b = maximize_rect(w.rect);
                    let f = self.snap_flyout_rect(w.rect);
                    let u = Rect::new(b.x.min(f.x), b.y.min(f.y), b.right().max(f.right()) - b.x.min(f.x), f.bottom() - b.y.min(f.y));
                    f.contains(mx, my) || (u.contains(mx, my) && mx >= f.x - 1.0 && mx < f.right() + 1.0 && my < f.y)
                });
                if keep != Some(true) {
                    self.snap_win = None;
                    self.snap_hover = (0, 0.0);
                }
            }
            (None, None) => self.snap_hover = (0, 0.0),
        }
        self.snap_anim.target = if self.snap_win.is_some() { 1.0 } else { 0.0 };
        self.snap_anim.step(dt, instant);
        self.snap_win.is_some() || self.snap_anim.animating()
    }
    /// A click while the flyout is open: snap to the zone under the pointer. Returns true if consumed.
    pub(super) fn snap_click(&mut self) -> bool {
        let Some(id) = self.snap_win else { return false };
        let Some(i) = self.windows.iter().position(|w| w.id == id) else { return false };
        let (mx, my) = (self.ui.mx, self.ui.my);
        let fly = self.snap_flyout_rect(self.windows[i].rect);
        if !fly.contains(mx, my) {
            return false;
        }
        for l in 0..SNAP_LAYOUTS.len() {
            let th = self.snap_thumb_rect(fly, l);
            for z in 0..SNAP_LAYOUTS[l].len() {
                if self.snap_zone_in_thumb(th, l, z).inset(-2.0).contains(mx, my) {
                    self.snap_window(i, l, z);
                    self.snap_win = None;
                    self.snap_hover = (0, 0.0);
                    self.ui.clicked = false;
                    return true;
                }
            }
        }
        self.ui.clicked = false;
        true
    }
    pub(super) fn draw_snap_flyout(&mut self, c: &mut Canvas) {
        let Some(id) = self.snap_win.or(if self.snap_anim.x > 0.01 { Some(self.snap_hover.0) } else { None }) else { return };
        let Some(i) = self.windows.iter().position(|w| w.id == id) else { return };
        let t = self.tokens.clone();
        let fly = self.snap_flyout_rect(self.windows[i].rect);
        let e = self.snap_anim.unit();
        c.begin_layer(Rect::new(fly.x - 30.0, fly.y - 30.0, fly.w + 60.0, fly.h + 60.0), e);
        let btn = maximize_rect(self.windows[i].rect);
        c.set_layer_transform(glass_ui::anim::popup_scale(self.settings.anim_window, 0.9, self.snap_anim.x), (btn.x + btn.w / 2.0, btn.bottom()));
        c.soft_shadow(fly, 16.0, 18.0, 0.6);
        c.glass(fly, t.rad(16.0), &t);
        for l in 0..SNAP_LAYOUTS.len() {
            let th = self.snap_thumb_rect(fly, l);
            c.fill_rrect(th, 7.0, t.wash(14));
            for z in 0..SNAP_LAYOUTS[l].len() {
                let zr = self.snap_zone_in_thumb(th, l, z);
                let hov = zr.inset(-2.0).contains(self.ui.mx, self.ui.my);
                c.fill_rrect(zr, 4.0, if hov { [t.accent[0], t.accent[1], t.accent[2], 230] } else { t.wash(58) });
                c.stroke_rrect(zr.inset(0.5), 4.0, 1.0, t.wash(60));
            }
        }
        c.end_layer();
    }
}

// ---------------------------------------------------------------------- edge snapping (drag a window to a screen edge)
impl Desktop {
    /// Which snap zone the pointer selects while dragging a window: screen edges and corners, as on Windows/macOS.
    /// Returns (layout, zone) or None; the top edge means "maximize".
    pub(super) fn edge_snap_zone(&self, mx: f32, my: f32) -> Option<(usize, usize, bool)> {
        let s = self.screen_at(mx, my);
        let (e, corner) = (5.0, 70.0);
        // an edge shared with another screen lets the window pass through; only outer edges snap
        let open = |x: f32, y: f32| self.screens().iter().any(|k| k.rect != s && k.rect.contains(x, y));
        let (l, r) = (mx <= s.x + e && !open(s.x - 1.0, my), mx >= s.right() - e - 1.0 && !open(s.right() + 1.0, my));
        let (t, b) = (my <= s.y + e && !open(mx, s.y - 1.0), my >= s.bottom() - e - 1.0 && !open(mx, s.bottom() + 1.0));
        let near_top = my <= s.y + corner;
        let near_bot = my >= s.bottom() - corner;
        let near_l = mx <= s.x + corner;
        let near_r = mx >= s.right() - corner;
        match (l, r, t, b) {
            (_, _, true, _) if near_l => Some((5, 0, false)),
            (_, _, true, _) if near_r => Some((5, 1, false)),
            (_, _, true, _) => Some((0, 0, true)),
            (true, _, _, _) if near_top => Some((5, 0, false)),
            (true, _, _, _) if near_bot => Some((5, 2, false)),
            (true, _, _, _) => Some((0, 0, false)),
            (_, true, _, _) if near_top => Some((5, 1, false)),
            (_, true, _, _) if near_bot => Some((5, 3, false)),
            (_, true, _, _) => Some((0, 1, false)),
            _ => None,
        }
    }
    /// Called every frame while a window is being moved.
    pub(super) fn update_edge_snap(&mut self) {
        let moving = matches!(&self.drag, Some(d) if matches!(d.kind, DragKind::Move { .. }));
        if !moving {
            if self.drag.is_none() {
                self.snap_preview = None;
            }
            return;
        }
        match self.edge_snap_zone(self.ui.mx, self.ui.my) {
            Some((l, z, max)) => {
                self.snap_preview = Some((l, z));
                self.snap_preview_max = max;
            }
            None => {
                self.snap_preview = None;
                self.snap_preview_max = false;
            }
        }
    }
    /// The rectangle the previewed snap would fill.
    pub fn snap_preview_rect(&self) -> Option<Rect> {
        let (l, z) = self.snap_preview?;
        Some(if self.snap_preview_max { self.work_area_in(self.screen_at(self.ui.mx, self.ui.my)) } else { self.snap_target(l, z) })
    }
    pub(super) fn draw_snap_preview(&mut self, c: &mut Canvas) {
        let Some(r) = self.snap_preview_rect() else { return };
        let t = self.tokens.clone();
        c.fill_rrect(r, t.radius_window, [t.accent[0], t.accent[1], t.accent[2], 46]);
        c.stroke_rrect(r.inset(1.0), t.radius_window, 2.0, [t.accent[0], t.accent[1], t.accent[2], 200]);
    }
}
