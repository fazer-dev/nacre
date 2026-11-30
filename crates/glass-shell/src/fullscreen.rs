//! Fullscreen and borderless-fullscreen windows, the unredirected fast path, and popups of hosted apps.
//! A child module of `desktop`.
use super::*;
use std::sync::Arc;

/// What a hosted window (or one of its pop-ups) shows.
#[derive(Clone)]
pub struct ClientImage {
    /// Size in buffer pixels (logical size × buffer scale).
    pub w: u32,
    pub h: u32,
    pub src: ImageSrc,
}
#[derive(Clone)]
pub enum ImageSrc {
    /// Pixels the shell draws itself (CPU compositing, and Glass's own apps).
    Pixels(Arc<Pixmap>),
    /// Surfaces the GPU compositor draws from the client's textures, named by a key.
    Gpu(u64),
}
impl ClientImage {
    pub fn pixels(pm: Pixmap) -> ClientImage {
        ClientImage { w: pm.width(), h: pm.height(), src: ImageSrc::Pixels(Arc::new(pm)) }
    }
    pub fn gpu(key: u64, w: u32, h: u32) -> ClientImage {
        ClientImage { w, h, src: ImageSrc::Gpu(key) }
    }
    pub fn from_rgba(w: u32, h: u32, rgba: Vec<u8>) -> Option<ClientImage> {
        tiny_skia::IntSize::from_wh(w, h).and_then(|s| Pixmap::from_vec(rgba, s)).map(ClientImage::pixels)
    }
    pub fn width(&self) -> u32 {
        self.w
    }
    pub fn height(&self) -> u32 {
        self.h
    }
    pub fn pixmap(&self) -> Option<&Pixmap> {
        match &self.src {
            ImageSrc::Pixels(p) => Some(p),
            ImageSrc::Gpu(_) => None,
        }
    }
    /// Draw at logical (x, y), `k` physical pixels per buffer pixel, corners rounded by `rad`.
    pub fn draw(&self, c: &mut Canvas, x: f32, y: f32, k: f32, rad: f32) {
        match &self.src {
            ImageSrc::Pixels(p) => c.draw_image_k(x, y, p, k, rad),
            ImageSrc::Gpu(key) => {
                let s = c.scale();
                c.external(*key, Rect::new(x, y, self.w as f32 * k / s, self.h as f32 * k / s), rad);
            }
        }
    }
}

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
    /// Premultiplied pixels, or empty when `gpu` names the surface instead.
    pub rgba: Vec<u8>,
    pub gpu: Option<u64>,
}
impl PopupImg {
    fn image(self) -> Option<ClientImage> {
        match self.gpu {
            Some(k) => (self.w > 0 && self.h > 0).then(|| ClientImage::gpu(k, self.w, self.h)),
            None => ClientImage::from_rgba(self.w, self.h, self.rgba),
        }
    }
}
pub struct ExtPopup {
    pub id: u32,
    pub bscale: f32,
    pub x: i32,
    pub y: i32,
    pub pm: ClientImage,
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
        let Some(pm) = ClientImage::from_rgba(w, h, rgba) else { return };
        self.set_override_redirect_image(id, x, y, pm)
    }
    pub fn set_override_redirect_image(&mut self, id: u32, x: i32, y: i32, pm: ClientImage) {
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
    /// An X11 application asked for another size. The frame follows; a maximized, split or fullscreen window keeps the
    /// size the desktop gave it, and the application is told again.
    pub fn x11_resize_requested(&mut self, id: u32, w: u32, h: u32) {
        let Some(i) = self.windows.iter().position(|x| x.app == AppKind::External(id)) else { return };
        let busy = matches!(&self.drag, Some(d) if d.id == self.windows[i].id);
        let free = !busy && self.windows[i].restore.is_none() && self.windows[i].fs_restore.is_none();
        let drawn = self.externals.get(&id).is_some_and(|e| e.pm.is_some());
        let csd = self.externals.get(&id).is_some_and(|e| e.csd);
        if free && drawn {
            let (pad, th) = deco(csd);
            let r = self.windows[i].rect;
            let want = Rect::new(r.x, r.y, w as f32 + 2.0 * pad, h as f32 + th + pad);
            let screen = self.screen_of(r);
            // unchanged frames stay exactly where they are
            if (want.w - r.w).abs() >= 1.0 || (want.h - r.h).abs() >= 1.0 {
                self.windows[i].rect = self.fit_rect(want);
                self.keep_window_clear(i, screen);
            }
        }
        let size = ext_size_c(self.windows[i].rect, csd);
        if let Some(e) = self.externals.get_mut(&id) {
            if drawn {
                e.configured = size;
                // said again if it differs from what was asked
                if size != (w, h) {
                    e.placed = (0, 0, 0, 0);
                }
            }
        }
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
            let (cw, ch) = if w.fs_restore.is_some() { e.pm.as_ref().map(|p| ((p.width() as f32 / e.bscale) as u32, (p.height() as f32 / e.bscale) as u32)).unwrap_or((w.rect.w as u32, w.rect.h as u32)) } else { ext_size_c(w.rect, e.csd) };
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
    /// Change a screen's resolution or refresh rate, and ask to keep it: nobody answering (a black screen) puts the old
    /// one back.
    pub fn try_mode(&mut self, screen: &str, new: (u32, u32, u32), old: (u32, u32, u32)) {
        if new == old {
            return;
        }
        // an unanswered earlier change goes back to what was last kept
        let before = self.mode_confirm.take().filter(|c| c.screen == screen).map(|c| c.old).unwrap_or(old);
        self.set_screen_mode(screen, new);
        self.mode_confirm = Some(ModeConfirm { screen: screen.to_string(), old: before, left_ms: KEEP_MS });
    }
    fn set_screen_mode(&mut self, screen: &str, mode: (u32, u32, u32)) {
        if !screen.is_empty() {
            match self.settings.monitors.iter_mut().find(|m| m.name == screen) {
                Some(m) => m.mode = Some(mode),
                None => self.settings.monitors.push(glass_ui::settings::MonitorSetting { name: screen.into(), mode: Some(mode), ..Default::default() }),
            }
        }
        if self.monitors().len() <= 1 {
            self.request_mode(mode.0, mode.1, mode.2);
        }
    }
    pub fn keep_mode(&mut self) {
        self.mode_confirm = None;
    }
    pub fn revert_mode(&mut self) {
        if let Some(c) = self.mode_confirm.take() {
            self.set_screen_mode(&c.screen, c.old);
        }
    }
    pub(crate) fn tick_mode_confirm(&mut self, dt_ms: f32) {
        if let Some(c) = self.mode_confirm.as_mut() {
            c.left_ms -= dt_ms;
            if c.left_ms <= 0.0 {
                self.revert_mode();
            }
        }
    }
    /// The night light's colour factors right now (the display session applies them to the screens).
    pub fn night_now(&self) -> Option<[f32; 3]> {
        use chrono::Timelike;
        glass_ui::display::night_factors(&self.settings, chrono::Local::now().hour())
    }

    /// Physical pixel position -> logical position.
    pub fn to_logical(&self, x: f32, y: f32) -> (f32, f32) {
        (x / self.scale, y / self.scale)
    }

    // ------------------------------------------------------------------ popups
    pub fn set_popups(&mut self, parent: u32, list: Vec<PopupImg>) {
        let Some(e) = self.externals.get_mut(&parent) else { return };
        e.popups = list.into_iter().filter_map(|p| { let (id, bscale, x, y) = (p.id, p.scale.max(1.0), p.x, p.y); p.image().map(|pm| ExtPopup { id, bscale, x, y, pm }) }).collect();
    }
    pub fn has_popups(&self, parent: u32) -> bool {
        self.externals.get(&parent).is_some_and(|e| !e.popups.is_empty())
    }
    /// Where a hosted window's surface origin is on screen.
    pub(super) fn ext_origin(&self, w: &Window) -> (f32, f32) {
        if w.fs_restore.is_some() {
            let (cw, ch) = self.fs_content_size(w);
            let s = self.screen_of(w.rect);
            ((s.x + ((s.w - cw) / 2.0).max(0.0)).floor(), (s.y + ((s.h - ch) / 2.0).max(0.0)).floor())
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
            AppKind::External(id) => self.externals.get(&id).and_then(|e| e.pm.as_ref().map(|p| (p.width() as f32 / e.bscale, p.height() as f32 / e.bscale))).unwrap_or((w.rect.w, w.rect.h)),
            _ => (w.rect.w, w.rect.h),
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
        let items: Vec<(i32, i32, ClientImage, f32)> = self.or_windows.iter().map(|o| (o.x, o.y, o.pm.clone(), o.bscale)).collect();
        for (x, y, pm, bs) in items {
            if c.recording {
                c.begin_layer(Rect::new(x as f32, y as f32, pm.width() as f32 / bs, pm.height() as f32 / bs), 1.0);
            }
            let k = c.scale() / bs;
            pm.draw(c, x as f32, y as f32, k, 0.0);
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
            pm.draw(c, x, y, k, 0.0);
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
        self.fullscreen_on(self.primary())
    }
    pub fn is_fullscreen(&self, i: usize) -> bool {
        self.windows.get(i).map(|w| w.fs_restore.is_some()).unwrap_or(false)
    }
    /// Make window `i` fullscreen (or restore it). `from_client`: the client already knows (it asked for it).
    pub fn set_fullscreen_at(&mut self, i: usize, on: bool, from_client: bool) {
        let AppKind::External(id) = self.windows[i].app else { return };
        if on && self.windows[i].fs_restore.is_none() {
            let screen = self.screen_of(self.windows[i].rect);
            self.windows[i].fs_restore = Some(self.windows[i].rect);
            self.windows[i].rect = screen;
            // raise it
            let w = self.windows.remove(i);
            self.windows.push(w);
            self.ui.focus = None;
            // with several screens the app must be told this screen's size (its own request does not know it)
            if !from_client || self.screens.len() > 1 {
                self.events.push(ShellEvent::Fullscreen { id, on: true, w: screen.w as u32, h: screen.h as u32 });
            }
            if let Some(e) = self.externals.get_mut(&id) {
                e.configured = (screen.w as u32, screen.h as u32);
            }
        } else if !on {
            if let Some(prev) = self.windows[i].fs_restore.take() {
                self.windows[i].rect = self.fit_rect(prev);
                let size = ext_size_c(self.windows[i].rect, self.externals.get(&id).is_some_and(|e| e.csd));
                if let Some(e) = self.externals.get_mut(&id) {
                    e.configured = size;
                    e.auto_fs = false;
                    e.left_fs = true;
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
    /// A game chose the screen it wants to fill.
    pub fn set_external_fullscreen_on(&mut self, id: u32, screen: &str) {
        let Some(target) = self.screens.iter().find(|s| s.name == screen).map(|s| s.rect) else {
            return self.set_external_fullscreen(id, true);
        };
        let Some(i) = self.windows.iter().position(|w| w.app == AppKind::External(id)) else { return };
        if self.screen_of(self.windows[i].rect) == target {
            return self.set_external_fullscreen(id, true);
        }
        // move it there first (leaving fullscreen keeps it on that screen)
        let was = self.windows[i].fs_restore.take().unwrap_or(self.windows[i].rect);
        let (w, h) = (was.w.min(target.w), was.h.min(target.h));
        self.windows[i].rect = Rect::new(target.x + (target.w - w) / 2.0, target.y + (target.h - h) / 2.0, w, h);
        self.set_external_fullscreen(id, true);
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
        let screen = self.screen_of(self.windows[i].rect);
        let (sw, sh) = (screen.w as u32, screen.h as u32);
        // exactly the output size (a big window that merely does not fit the screen is not a game)
        let full = bw == sw && bh == sh;
        // frames drawn before the app heard that fullscreen ended are still screen-sized
        if let Some(e) = self.externals.get_mut(&id) {
            if full && e.left_fs {
                return;
            }
            e.left_fs &= full;
        }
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
        let screen = self.screen_of(self.windows[i].rect);
        let (ox, oy) = self.ext_origin(&self.windows[i]);
        if c.recording {
            c.begin_layer(screen, 1.0);
        }
        c.fill_rrect(screen, 0.0, [0, 0, 0, 255]);
        if let Some((pm, bs)) = self.externals.get(&id).and_then(|e| e.pm.clone().map(|p| (p, e.bscale))) {
            let k = c.scale() / bs;
            pm.draw(c, ox, oy, k, 0.0);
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
        self.externals.get(&id).and_then(|e| e.pm.as_ref()).and_then(|p| p.pixmap())
    }
    /// The same fast path for the GPU compositor: the fullscreen window whose surfaces can go straight to the display.
    pub fn fullscreen_direct_client(&self) -> Option<u32> {
        if !self.direct_ok {
            return None;
        }
        match self.windows[self.fullscreen_top()?].app {
            AppKind::External(id) => Some(id),
            _ => None,
        }
    }
    /// For the display backend: the client whose surfaces may be shown directly on `screen` (a fullscreen window there
    /// with nothing of the shell's drawn over it).
    pub fn direct_on(&self, screen: Rect) -> Option<u32> {
        if self.locked || self.screen_wanted() {
            return None;
        }
        let i = self.fullscreen_on(screen)?;
        let AppKind::External(id) = self.windows[i].app else { return None };
        let e = self.externals.get(&id)?;
        let pm = e.pm.as_ref()?;
        let covers = matches!(pm.src, ImageSrc::Gpu(_)) && (pm.width() as f32 / e.bscale - screen.w).abs() < 1.0 && (pm.height() as f32 / e.bscale - screen.h).abs() < 1.0;
        let on_primary = screen == self.primary();
        let shell_over = (on_primary && (self.launcher_open || self.qs_open || self.power_open || self.calendar_open)) || self.ctx.is_some() || self.tray_popup_open() || self.bt_ui.popup || !self.bt_ui.prompts.is_empty() || self.switcher.is_some() || self.osd.is_some() || self.snap_win.is_some() || self.polkit_dialog.is_some() || self.overview || self.widgets.edit;
        (covers && e.popups.is_empty() && !shell_over).then_some(id)
    }
    /// Conditions for the fast path, evaluated each frame.
    pub(super) fn compute_direct(&self) -> bool {
        if self.locked || self.screens.len() > 1 {
            return false; // the lock screen must always be drawn; several screens are composed (see `direct_on`)
        }
        let Some(i) = self.fullscreen_top() else { return false };
        let AppKind::External(id) = self.windows[i].app else { return false };
        let Some(e) = self.externals.get(&id) else { return false };
        let Some(pm) = e.pm.as_ref() else { return false };
        // pixels must match the screen exactly; a GPU surface only has to cover it (the display hardware may scale)
        let covers = match pm.src {
            ImageSrc::Pixels(_) => (pm.width(), pm.height()) == self.phys,
            ImageSrc::Gpu(_) => (pm.width() as f32 / e.bscale - self.w).abs() < 1.0 && (pm.height() as f32 / e.bscale - self.h).abs() < 1.0,
        };
        covers
            && e.popups.is_empty()
            && !self.launcher_open
            && !self.qs_open
            && !self.power_open
            && !self.calendar_open
            && self.ctx.is_none()
            && self.switcher.is_none()
            && self.osd.is_none()
            && self.snap_win.is_none()
    }
}
