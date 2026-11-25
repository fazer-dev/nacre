//! Fullscreen and borderless-fullscreen windows, the unredirected fast path, and popups of hosted apps.
//! A child module of `desktop`.
use super::*;

/// A popup (menu, drop-down, tooltip) of a hosted app: its pixels and where its top-left sits relative to the parent
/// window's content area.
#[derive(Clone, Debug)]
pub struct PopupImg {
    pub id: u32,
    /// Buffer pixels per logical unit.
    pub scale: f32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}
pub struct ExtPopup {
    pub id: u32,
    pub bscale: f32,
    pub x: i32,
    pub y: i32,
    pub pm: Pixmap,
}

impl Desktop {
    // ------------------------------------------------------------------ X11 (Xwayland) windows
    /// Mark a hosted window as an X11 client: the shell then tells the compositor where its content sits on screen
    /// (X11 needs global coordinates for pointer translation and its own pop-up menus).
    pub fn set_external_x11(&mut self, id: u32) {
        if let Some(e) = self.externals.get_mut(&id) {
            e.x11 = true;
        }
    }
    /// An override-redirect X11 window (menu, tooltip, combo drop-down, splash): shown at its own screen position.
    pub fn set_override_redirect(&mut self, id: u32, x: i32, y: i32, w: u32, h: u32, rgba: Vec<u8>) {
        let Some(pm) = tiny_skia::IntSize::from_wh(w, h).and_then(|sz| Pixmap::from_vec(rgba, sz)) else { return };
        match self.or_windows.iter_mut().find(|o| o.id == id) {
            Some(o) => {
                o.x = x;
                o.y = y;
                o.pm = pm;
            }
            None => self.or_windows.push(ExtPopup { id, bscale: 1.0, x, y, pm }),
        }
    }
    pub fn move_override_redirect(&mut self, id: u32, x: i32, y: i32) {
        if let Some(o) = self.or_windows.iter_mut().find(|o| o.id == id) {
            o.x = x;
            o.y = y;
        }
    }
    pub fn remove_override_redirect(&mut self, id: u32) {
        self.or_windows.retain(|o| o.id != id);
    }
    /// Emit `ShellEvent::Place` for X11 windows whose content moved or resized.
    pub(super) fn sync_x11_places(&mut self) {
        let mut out = vec![];
        for w in self.windows.iter().filter(|w| !w.closing) {
            let AppKind::External(id) = w.app else { continue };
            let Some(e) = self.externals.get(&id) else { continue };
            // not before the app drew its first frame: until then it keeps the size it asked for
            if !e.x11 || e.pm.is_none() {
                continue;
            }
            let (ox, oy) = self.ext_origin(w);
            let (cw, ch) = if w.fs_restore.is_some() { e.pm.as_ref().map(|p| ((p.width() as f32 / e.bscale) as u32, (p.height() as f32 / e.bscale) as u32)).unwrap_or((self.w as u32, self.h as u32)) } else { ext_size_c(w.rect, e.csd) };
            let now = (ox as i32, oy as i32, cw, ch);
            if e.placed != now {
                out.push((id, now));
            }
        }
        for (id, now) in out {
            if let Some(e) = self.externals.get_mut(&id) {
                e.placed = now;
            }
            self.events.push(ShellEvent::Place { id, x: now.0, y: now.1, w: now.2, h: now.3 });
        }
    }

    // ------------------------------------------------------------------ display
    /// Ask the backend to switch the display mode (physical pixels, Hz).
    pub fn request_mode(&mut self, w: u32, h: u32, hz: u32) {
        self.events.push(ShellEvent::SetMode { w, h, hz });
    }
    /// Physical pixel position -> logical position.
    pub fn to_logical(&self, x: f32, y: f32) -> (f32, f32) {
        (x / self.scale, y / self.scale)
    }

    // ------------------------------------------------------------------ popups
    pub fn set_popups(&mut self, parent: u32, list: Vec<PopupImg>) {
        let Some(e) = self.externals.get_mut(&parent) else { return };
        e.popups = list.into_iter().filter_map(|p| tiny_skia::IntSize::from_wh(p.w, p.h).and_then(|sz| Pixmap::from_vec(p.rgba, sz)).map(|pm| ExtPopup { id: p.id, bscale: p.scale.max(1.0), x: p.x, y: p.y, pm })).collect();
    }
    /// Where a hosted window's surface origin is on screen.
    pub(super) fn ext_origin(&self, w: &Window) -> (f32, f32) {
        if w.fs_restore.is_some() {
            let (cw, ch) = self.fs_content_size(w);
            (((self.w - cw) / 2.0).max(0.0).floor(), ((self.h - ch) / 2.0).max(0.0).floor())
        } else {
            let (pad, th) = match w.app {
                AppKind::External(id) => deco(self.externals.get(&id).is_some_and(|e| e.csd)),
                _ => deco(false),
            };
            (w.rect.x + pad, w.rect.y + th)
        }
    }
    fn fs_content_size(&self, w: &Window) -> (f32, f32) {
        match w.app {
            AppKind::External(id) => self.externals.get(&id).and_then(|e| e.pm.as_ref().map(|p| (p.width() as f32 / e.bscale, p.height() as f32 / e.bscale))).unwrap_or((self.w, self.h)),
            _ => (self.w, self.h),
        }
    }
    /// The popup under the pointer (if any): (popup id, local x, local y).
    pub(super) fn popup_under(&self, x: f32, y: f32) -> Option<(u32, f32, f32)> {
        for w in self.windows.iter().rev().filter(|w| !w.closing && !w.minimized) {
            let AppKind::External(id) = w.app else { continue };
            let Some(e) = self.externals.get(&id) else { continue };
            let (ox, oy) = self.ext_origin(w);
            for p in e.popups.iter().rev() {
                let (px, py) = (ox + p.x as f32, oy + p.y as f32);
                if x >= px && y >= py && x < px + p.pm.width() as f32 / p.bscale && y < py + p.pm.height() as f32 / p.bscale {
                    return Some((p.id, x - px, y - py));
                }
            }
        }
        None
    }
    /// The override-redirect X11 window under the pointer.
    pub(super) fn or_under(&self, x: f32, y: f32) -> Option<(u32, f32, f32)> {
        for o in self.or_windows.iter().rev() {
            let (px, py) = (o.x as f32, o.y as f32);
            if x >= px && y >= py && x < px + o.pm.width() as f32 / o.bscale && y < py + o.pm.height() as f32 / o.bscale {
                return Some((o.id, x - px, y - py));
            }
        }
        None
    }
    pub(super) fn draw_override_redirect(&mut self, c: &mut Canvas) {
        let items: Vec<(i32, i32, Pixmap, f32)> = self.or_windows.iter().map(|o| (o.x, o.y, o.pm.clone(), o.bscale)).collect();
        for (x, y, pm, bs) in items {
            if c.recording {
                c.begin_layer(Rect::new(x as f32, y as f32, pm.width() as f32 / bs, pm.height() as f32 / bs), 1.0);
            }
            let k = c.scale() / bs;
            c.draw_image_k(x as f32, y as f32, &pm, k, 0.0);
            if c.recording {
                c.end_layer();
            }
        }
    }
    pub(super) fn draw_popups(&mut self, c: &mut Canvas) {
        let mut items: Vec<(f32, f32, usize, usize)> = vec![];
        for (wi, w) in self.windows.iter().enumerate().filter(|(_, w)| !w.closing && !w.minimized) {
            let AppKind::External(id) = w.app else { continue };
            let Some(e) = self.externals.get(&id) else { continue };
            let (ox, oy) = self.ext_origin(w);
            for (k, p) in e.popups.iter().enumerate() {
                items.push((ox + p.x as f32, oy + p.y as f32, wi, k));
            }
        }
        for (x, y, wi, k) in items {
            let AppKind::External(id) = self.windows[wi].app else { continue };
            let Some(p) = self.externals.get(&id).and_then(|e| e.popups.get(k)) else { continue };
            let (pm, bs) = (p.pm.clone(), p.bscale);
            if c.recording {
                c.begin_layer(Rect::new(x, y, pm.width() as f32 / bs, pm.height() as f32 / bs), 1.0);
            }
            let k = c.scale() / bs;
            c.draw_image_k(x, y, &pm, k, 0.0);
            if c.recording {
                c.end_layer();
            }
        }
    }

    // ------------------------------------------------------------------ requests from hosted apps
    pub fn set_external_maximized(&mut self, id: u32, on: bool) {
        if let Some(i) = self.windows.iter().position(|w| w.app == AppKind::External(id)) {
            if self.windows[i].restore.is_some() != on && self.windows[i].fs_restore.is_none() {
                self.toggle_maximize_at(i);
            }
        }
    }
    pub fn minimize_external(&mut self, id: u32) {
        if let Some(i) = self.windows.iter().position(|w| w.app == AppKind::External(id)) {
            self.minimize_at(i);
        }
    }
    /// xdg-activation: an app asks to be brought to the front.
    pub fn activate_external(&mut self, id: u32) {
        if let Some(i) = self.windows.iter().position(|w| w.app == AppKind::External(id)) {
            let mut w = self.windows.remove(i);
            w.minimized = false;
            self.windows.push(w);
        }
    }

    // ------------------------------------------------------------------ fullscreen
    /// The topmost visible window if it is fullscreen.
    pub fn fullscreen_top(&self) -> Option<usize> {
        let i = self.windows.iter().rposition(|w| !w.closing && !w.minimized)?;
        (self.windows[i].fs_restore.is_some() && matches!(self.windows[i].app, AppKind::External(_))).then_some(i)
    }
    pub fn is_fullscreen(&self, i: usize) -> bool {
        self.windows.get(i).map(|w| w.fs_restore.is_some()).unwrap_or(false)
    }
    /// Make window `i` fullscreen (or restore it). `from_client`: the client already knows (it asked for it).
    pub fn set_fullscreen_at(&mut self, i: usize, on: bool, from_client: bool) {
        let AppKind::External(id) = self.windows[i].app else { return };
        if on && self.windows[i].fs_restore.is_none() {
            self.windows[i].fs_restore = Some(self.windows[i].rect);
            self.windows[i].rect = Rect::new(0.0, 0.0, self.w, self.h);
            // raise it
            let w = self.windows.remove(i);
            self.windows.push(w);
            self.ui.focus = None;
            if !from_client {
                self.events.push(ShellEvent::Fullscreen { id, on: true, w: self.w as u32, h: self.h as u32 });
            }
            if let Some(e) = self.externals.get_mut(&id) {
                e.configured = (self.w as u32, self.h as u32);
            }
        } else if !on {
            if let Some(prev) = self.windows[i].fs_restore.take() {
                self.windows[i].rect = self.fit_rect(prev);
                let size = ext_size_c(self.windows[i].rect, self.externals.get(&id).is_some_and(|e| e.csd));
                if let Some(e) = self.externals.get_mut(&id) {
                    e.configured = size;
                    e.auto_fs = false;
                }
                self.events.push(ShellEvent::Fullscreen { id, on: false, w: size.0, h: size.1 });
            }
        }
    }
    /// A hosted app asked for fullscreen (xdg_toplevel.set_fullscreen) or left it.
    pub fn set_external_fullscreen(&mut self, id: u32, on: bool) {
        if let Some(i) = self.windows.iter().position(|w| w.app == AppKind::External(id)) {
            self.set_fullscreen_at(i, on, on);
        }
    }
    /// F11 / Super+F: toggle fullscreen of the top window (hosted apps; built-in windows maximize instead).
    pub fn key_toggle_fullscreen(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        let Some(i) = self.top_index() else { return };
        match self.windows[i].app {
            AppKind::External(_) => {
                let on = self.windows[i].fs_restore.is_none();
                self.set_fullscreen_at(i, on, false);
            }
            _ => self.toggle_maximize_at(i),
        }
    }
    /// A hosted app's buffer is as large as the screen: treat it as borderless fullscreen (games that draw a
    /// screen-sized window instead of asking for fullscreen). Leaves again when the buffer shrinks.
    pub(super) fn auto_borderless(&mut self, id: u32, bw: u32, bh: u32) {
        let Some(i) = self.windows.iter().position(|w| w.app == AppKind::External(id)) else { return };
        let (sw, sh) = (self.w as u32, self.h as u32);
        // exactly the output size (a big window that merely does not fit the screen is not a game)
        let full = bw == sw && bh == sh;
        let was_auto = self.externals.get(&id).map(|e| e.auto_fs).unwrap_or(false);
        if full && self.windows[i].fs_restore.is_none() {
            if let Some(e) = self.externals.get_mut(&id) {
                e.auto_fs = true;
            }
            // the app did not ask for it, so it is told (fullscreen state + the output size)
            self.set_fullscreen_at(i, true, false);
            if let Some(e) = self.externals.get_mut(&id) {
                e.auto_fs = true;
            }
        } else if !full && was_auto && self.windows[i].fs_restore.is_some() {
            self.set_fullscreen_at(i, false, false);
        }
    }
    pub(super) fn draw_fullscreen(&mut self, c: &mut Canvas, i: usize) {
        let AppKind::External(id) = self.windows[i].app else { return };
        let (w, h) = (self.w, self.h);
        let (ox, oy) = self.ext_origin(&self.windows[i]);
        if c.recording {
            c.begin_layer(Rect::new(0.0, 0.0, w, h), 1.0);
        }
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, [0, 0, 0, 255]);
        if let Some((pm, bs)) = self.externals.get(&id).and_then(|e| e.pm.clone().map(|p| (p, e.bscale))) {
            let k = c.scale() / bs;
            c.draw_image_k(ox, oy, &pm, k, 0.0);
        }
        if c.recording {
            c.end_layer();
        }
    }
    /// After `frame`: the client's own pixels, when the whole screen can be presented straight from them (a fullscreen
    /// window, nothing drawn over it). Frontends present this instead of the composed canvas: no wallpaper, no glass,
    /// no taskbar passes at all.
    pub fn fullscreen_direct(&self) -> Option<&Pixmap> {
        if !self.direct_ok {
            return None;
        }
        let i = self.fullscreen_top()?;
        let AppKind::External(id) = self.windows[i].app else { return None };
        self.externals.get(&id).and_then(|e| e.pm.as_ref())
    }
    /// Conditions for the fast path, evaluated each frame.
    pub(super) fn compute_direct(&self) -> bool {
        if self.locked {
            return false; // the lock screen must always be drawn
        }
        let Some(i) = self.fullscreen_top() else { return false };
        let AppKind::External(id) = self.windows[i].app else { return false };
        let Some(e) = self.externals.get(&id) else { return false };
        let Some(pm) = e.pm.as_ref() else { return false };
        (pm.width(), pm.height()) == self.phys
            && e.popups.is_empty()
            && !self.launcher_open
            && !self.qs_open
            && !self.calendar_open
            && self.ctx.is_none()
            && self.switcher.is_none()
            && self.osd.is_none()
            && self.snap_win.is_none()
    }
}
