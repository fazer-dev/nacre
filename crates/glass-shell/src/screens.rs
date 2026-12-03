//! Several screens: where each one is, which one a thing belongs to, and the area a window may use on it.
//! A child module of `desktop`. With one screen (the default) every function answers "the whole desktop".
use super::*;
use glass_ui::display::{arrange, DisplayInfo, Layout, Screen};

/// The rectangle closest to a point.
fn nearest(rects: impl Iterator<Item = Rect>, x: f32, y: f32) -> Option<Rect> {
    let far = |r: Rect| {
        let dx = (r.x - x).max(x - r.right()).max(0.0);
        let dy = (r.y - y).max(y - r.bottom()).max(0.0);
        dx * dx + dy * dy
    };
    rects.min_by(|a, b| far(*a).total_cmp(&far(*b)))
}

/// A point kept on one of `screens` (any point when there are none): `Desktop::confine_pointer` without the desktop,
/// for the pointer's own thread.
pub fn confine(screens: &[Rect], x: f32, y: f32) -> (f32, f32) {
    if screens.iter().any(|s| s.contains(x, y)) {
        return (x, y);
    }
    nearest(screens.iter().copied(), x, y).map_or((x, y), |r| (x.clamp(r.x, r.right() - 1.0), y.clamp(r.y, r.bottom() - 1.0)))
}

impl Desktop {
    /// The backend reports the connected screens (an empty list: one screen that follows the canvas).
    pub fn set_monitors(&mut self, monitors: Vec<DisplayInfo>) {
        if self.monitors != monitors {
            self.monitors = monitors;
            self.wallpaper = None;
        }
    }
    pub fn monitors(&self) -> &[DisplayInfo] {
        &self.monitors
    }
    /// How the screens are arranged right now, or None with a single screen.
    pub fn screen_layout(&self) -> Option<Layout> {
        (self.monitors.len() > 1).then(|| arrange(&self.monitors, &self.settings))
    }
    /// The screens, in logical units (one covering everything when there is only one).
    pub fn screens(&self) -> Vec<Screen> {
        if self.screens.is_empty() {
            vec![Screen { name: self.display.name.clone(), rect: Rect::new(0.0, 0.0, self.w, self.h), scale: self.scale, phys: self.phys, primary: true }]
        } else {
            self.screens.clone()
        }
    }
    /// The main screen: it has the taskbar, the launcher, notifications and dialogs.
    pub fn primary(&self) -> Rect {
        self.screens.iter().find(|s| s.primary).map(|s| s.rect).unwrap_or_else(|| Rect::new(0.0, 0.0, self.w, self.h))
    }
    /// The screen under a point (the nearest one when it is between screens).
    pub fn screen_at(&self, x: f32, y: f32) -> Rect {
        if let Some(s) = self.screens.iter().find(|s| s.rect.contains(x, y)) {
            return s.rect;
        }
        nearest(self.screens.iter().map(|s| s.rect), x, y).unwrap_or_else(|| Rect::new(0.0, 0.0, self.w, self.h))
    }
    /// The screen a window (by its rectangle's centre) is on.
    pub fn screen_of(&self, r: Rect) -> Rect {
        self.screen_at(r.x + r.w / 2.0, r.y + r.h / 2.0)
    }
    /// The pointer may only be on a screen, not in the gaps between screens of different sizes.
    pub fn confine_pointer(&self, x: f32, y: f32) -> (f32, f32) {
        if self.screens.is_empty() || self.screens.iter().any(|s| s.rect.contains(x, y)) {
            return (x, y);
        }
        let r = self.screen_at(x, y);
        (x.clamp(r.x, r.right() - 1.0), y.clamp(r.y, r.bottom() - 1.0))
    }
    /// Where the screens are, when there are several.
    pub fn pointer_screens(&self) -> Vec<Rect> {
        self.screens.iter().map(|s| s.rect).collect()
    }
    /// The part of a screen windows may use: all of it, minus the taskbar and panel on the main screen.
    pub fn work_bounds_in(&self, screen: Rect) -> Rect {
        if screen != self.primary() {
            return screen;
        }
        let (l, t, r, b) = self.insets();
        Rect::new(screen.x + l, screen.y + t, (screen.w - l - r).max(1.0), (screen.h - t - b).max(1.0))
    }
    /// A box of `w` x `h` at (x, y), moved to lie within the screen that (x, y) is on, `margin` from its edges.
    pub(super) fn keep_on_screen(&self, x: f32, y: f32, w: f32, h: f32, margin: f32) -> (f32, f32) {
        let s = self.screen_at(x, y);
        (x.clamp(s.x + margin, (s.right() - w - margin).max(s.x + margin)), y.clamp(s.y + margin, (s.bottom() - h - margin).max(s.y + margin)))
    }
    /// The topmost visible window on a screen, if it is fullscreen there.
    pub fn fullscreen_on(&self, screen: Rect) -> Option<usize> {
        let i = self.windows.iter().rposition(|w| !w.closing && !w.minimized && self.screen_of(w.rect) == screen)?;
        (self.windows[i].fs_restore.is_some() && matches!(self.windows[i].app, AppKind::External(_))).then_some(i)
    }
    /// Is window `i` completely behind a fullscreen window on its screen?
    pub(super) fn hidden_by_fullscreen(&self, i: usize) -> bool {
        let s = self.screen_of(self.windows[i].rect);
        self.windows.iter().enumerate().skip(i + 1).any(|(_, w)| !w.closing && !w.minimized && w.fs_restore.is_some() && self.screen_of(w.rect) == s)
    }
}
