//! The electric border: which applications have it (their title-bar menu, or Settings → Windows), and drawing it.
use super::*;
use super::settings_ui::row_h;
use glass_ui::effects;

pub const COLORS: [&str; 6] = ["Accent colour", "Electric blue", "Violet", "Green", "Gold", "Hot pink"];

impl Desktop {
    /// What an application is known by in the electric-border list.
    pub fn window_app_key(&self, i: usize) -> Option<String> {
        let w = self.windows.get(i)?;
        match w.app {
            AppKind::External(id) => self.externals.get(&id).map(|e| e.app_id.clone()).filter(|a| !a.is_empty()),
            other => Some(format!("glass-desktop:{}", format!("{other:?}").to_lowercase())),
        }
    }
    /// The name to show for a key.
    fn app_label(&self, key: &str) -> String {
        if let Some(own) = key.strip_prefix("glass-desktop:") {
            let mut c = own.chars();
            return c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
        }
        let found = self.installed.iter().find(|a| a.wm_class == key || a.id.strip_suffix(".desktop") == Some(key));
        found.map_or_else(|| key.to_string(), |a| a.name.clone())
    }
    pub fn has_electric(&self, i: usize) -> bool {
        !self.settings.electric_apps.is_empty() && self.window_app_key(i).is_some_and(|k| self.settings.electric_apps.contains(&k))
    }
    pub fn set_electric(&mut self, key: &str, on: bool) {
        self.settings.electric_apps.retain(|k| k != key);
        if on {
            self.settings.electric_apps.push(key.to_string());
        }
        self.settings_dirty = true;
    }
    fn electric_rgb(&self) -> [u8; 4] {
        match self.settings.electric_color {
            1 => [80, 190, 255, 255],
            2 => [170, 120, 255, 255],
            3 => [80, 240, 150, 255],
            4 => [255, 200, 70, 255],
            5 => [255, 90, 190, 255],
            _ => self.tokens.accent,
        }
    }
    /// Draw window `i`'s border, right after the window itself. Returns true while it moves.
    pub(super) fn draw_electric(&mut self, c: &mut Canvas, i: usize) -> bool {
        if !self.has_electric(i) {
            return false;
        }
        let w = &self.windows[i];
        if w.closing || w.minimized || w.fs_restore.is_some() || w.open.x < 0.97 {
            return false;
        }
        // hidden behind a maximized or split window above it: nothing to see, nothing to animate
        if self.windows[i + 1..].iter().any(|o| !o.minimized && !o.closing && o.restore.is_some() && o.rect.x <= w.rect.x && o.rect.y <= w.rect.y && o.rect.right() >= w.rect.right() && o.rect.bottom() >= w.rect.bottom()) {
            return false;
        }
        let snapped = w.restore.is_some();
        // a maximized window may touch the screen's edges: the line runs just inside
        let r = if snapped { w.rect.inset(5.0) } else { w.rect };
        let radius = if snapped && self.settings.win_square_snapped { 0.0 } else { self.tokens.radius_window };
        let moving = !self.settings.reduced_motion;
        let t = if moving { effects::clock() } else { 0.0 };
        let color = self.electric_rgb();
        if c.recording {
            // four thin strips, so the graphics card is not handed the whole window again each frame
            let (reach, deep) = (effects::REACH + 6.0, radius + 12.0);
            let (outer_w, mid_h) = (r.w + 2.0 * reach, r.h - 2.0 * deep);
            for strip in [
                Rect::new(r.x - reach, r.y - reach, outer_w, reach + deep),
                Rect::new(r.x - reach, r.bottom() - deep, outer_w, reach + deep),
                Rect::new(r.x - reach, r.y + deep, reach + 12.0, mid_h),
                Rect::new(r.right() - 12.0, r.y + deep, reach + 12.0, mid_h),
            ] {
                if strip.h > 0.0 {
                    c.begin_layer(strip, 1.0);
                    effects::electric(c, r, radius, color, t);
                    c.end_layer();
                }
            }
        } else {
            effects::electric(c, r, radius, color, t);
        }
        moving
    }
    /// The electric border's part of Settings → Windows.
    pub(super) fn electric_settings(&mut self, c: &mut Canvas) {
        self.caption(c, "Electric border");
        let mut keys = self.settings.electric_apps.clone();
        for i in 0..self.windows.len() {
            if let Some(k) = self.window_app_key(i).filter(|k| !keys.contains(k)) {
                keys.push(k);
            }
        }
        keys.sort_by_key(|k| self.app_label(k).to_lowercase());
        self.card(c, row_h() * (keys.len() + 1) as f32);
        let at = (self.settings.electric_color as usize).min(COLORS.len() - 1);
        if self.row_button(c, "Colour", COLORS[at], "Next", false) {
            self.settings.electric_color = ((at + 1) % COLORS.len()) as u8;
            self.settings_dirty = true;
        }
        for key in keys {
            let on = self.settings.electric_apps.contains(&key);
            let label = self.app_label(&key);
            let v = self.row_toggle(c, &label, "A wavy electric border around its windows", on);
            if v != on {
                self.set_electric(&key, v);
            }
        }
        let t = self.tokens.clone();
        c.text(self.sp.x + 8.0, self.sp.y + 12.0, "Open an app to list it here, or right-click its window's title bar.", 12.0, false, t.text_dim);
        self.sp.y += 26.0;
    }
}
