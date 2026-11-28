//! Settings > Displays with several screens: drag them into place, pick the main one, mirror or switch screens off, and
//! set each one's resolution, refresh rate and scale. A child module of `desktop`.
use super::*;
use super::settings_ui::{hz_of, row_h};
use glass_ui::display::{arrange, Screen};
use glass_ui::settings::MonitorSetting;

/// Snap `moved` against the edge of one of the `others` (screens never overlap and always touch), nearest to where it
/// was dropped. Positions that nearly line up with the neighbour's top or left edge are lined up.
pub fn snap_screen(moved: Rect, others: &[Rect]) -> (f32, f32) {
    let mut best: Option<(f32, f32, f32)> = None;
    let overlap = |x: f32, y: f32| others.iter().any(|o| x < o.right() - 0.5 && x + moved.w > o.x + 0.5 && y < o.bottom() - 0.5 && y + moved.h > o.y + 0.5);
    let align = |v: f32, to: [f32; 2]| to.into_iter().find(|t| (v - t).abs() < 80.0).unwrap_or(v);
    for o in others {
        // beside it (sharing part of the edge), or above / below it
        let y = align(moved.y.clamp(o.y - moved.h + 100.0, o.bottom() - 100.0), [o.y, o.bottom() - moved.h]);
        let x = align(moved.x.clamp(o.x - moved.w + 100.0, o.right() - 100.0), [o.x, o.right() - moved.w]);
        for (cx, cy) in [(o.right(), y), (o.x - moved.w, y), (x, o.bottom()), (x, o.y - moved.h)] {
            if overlap(cx, cy) {
                continue;
            }
            let d = (cx - moved.x).powi(2) + (cy - moved.y).powi(2);
            if best.is_none_or(|b| d < b.2) {
                best = Some((cx, cy, d));
            }
        }
    }
    best.map(|b| (b.0.round(), b.1.round())).unwrap_or((moved.x, moved.y))
}

impl Desktop {
    /// The saved setup for a screen, created from the current arrangement the first time something is changed.
    fn monitor_setting(&mut self, name: &str) -> &mut MonitorSetting {
        // remember every screen's present position, so changing one does not rearrange the others
        let layout = arrange(&self.monitors.clone(), &self.settings);
        for s in &layout.screens {
            if !self.settings.monitors.iter().any(|m| m.name == s.name) {
                self.settings.monitors.push(MonitorSetting { name: s.name.clone(), primary: s.primary, ..Default::default() });
            }
            if let Some(m) = self.settings.monitors.iter_mut().find(|m| m.name == s.name) {
                if !m.placed && !m.mirror {
                    (m.x, m.y, m.placed) = (s.rect.x as i32, s.rect.y as i32, true);
                }
            }
        }
        if !self.settings.monitors.iter().any(|m| m.name == name) {
            self.settings.monitors.push(MonitorSetting { name: name.into(), ..Default::default() });
        }
        self.settings.monitors.iter_mut().find(|m| m.name == name).unwrap()
    }

    pub(super) fn page_monitors(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let displays = self.monitors.clone();
        let layout = arrange(&displays, &self.settings);
        if !displays.iter().any(|d| d.name == self.monitor_selected) {
            self.monitor_selected = layout.screens.get(layout.primary()).map(|s| s.name.clone()).unwrap_or_default();
        }
        self.mode_confirm_card(c);
        // ---- the arrangement
        self.caption(c, "Arrangement");
        let card = self.card(c, 230.0);
        let area = card.inset(20.0);
        let bounds = layout.screens.iter().fold((0.0f32, 0.0f32), |a, s| (a.0.max(s.rect.right()), a.1.max(s.rect.bottom())));
        // room around the screens to drag one to any side
        let k = (area.w / (bounds.0 * 1.7).max(1.0)).min(area.h / (bounds.1 * 1.4).max(1.0));
        let origin = (area.x + (area.w - bounds.0 * k) / 2.0, area.y + (area.h - bounds.1 * k) / 2.0);
        let view = |r: Rect| Rect::new(origin.0 + r.x * k, origin.1 + r.y * k, r.w * k, r.h * k);
        let (mx, my) = (self.ui.mx, self.ui.my);
        let mut drawn: Vec<&Screen> = layout.screens.iter().collect();
        // the chosen one on top
        drawn.sort_by_key(|s| s.name == self.monitor_selected);
        for s in &drawn {
            let mirrored = !s.primary && s.rect == layout.screens[layout.primary()].rect;
            let mut r = view(s.rect);
            if mirrored {
                r = Rect::new(r.x + 10.0, r.y + 10.0, r.w - 20.0, r.h - 20.0);
            }
            if let Some((name, ox, oy)) = &self.monitor_drag {
                if *name == s.name {
                    r.x = mx - ox;
                    r.y = my - oy;
                }
            }
            let sel = s.name == self.monitor_selected;
            self.reg(&format!("screen:{}", s.name), r);
            c.fill_rrect(r, 8.0, if sel { [t.accent[0], t.accent[1], t.accent[2], 150] } else { t.wash(40) });
            c.stroke_rrect(r.inset(0.5), 8.0, if sel { 2.0 } else { 1.0 }, if sel { t.accent } else { t.wash(90) });
            if s.primary {
                // the main screen carries the taskbar
                c.fill_rrect(Rect::new(r.x + r.w * 0.2, r.bottom() - 9.0, r.w * 0.6, 4.0), 2.0, t.text);
            }
            let label = c.ellipsize(&s.name, 12.0, true, r.w - 8.0);
            let lw = c.text_width(&label, 12.0, true);
            c.text(r.x + (r.w - lw) / 2.0, r.y + r.h / 2.0, &label, 12.0, true, t.text);
            let size = format!("{}×{}", s.phys.0, s.phys.1);
            let sw = c.text_width(&size, 10.5, false);
            if sw < r.w - 6.0 {
                c.text(r.x + (r.w - sw) / 2.0, r.y + r.h / 2.0 + 15.0, &size, 10.5, false, t.text_dim);
            }
        }
        // press to choose, drag to move
        if self.ui.clicked && card.contains(mx, my) {
            if let Some(s) = drawn.iter().rev().find(|s| view(s.rect).contains(mx, my)) {
                self.monitor_selected = s.name.clone();
                let r = view(s.rect);
                if s.primary || s.rect != layout.screens[layout.primary()].rect {
                    self.monitor_drag = Some((s.name.clone(), mx - r.x, my - r.y));
                }
                self.ui.clicked = false;
            }
        }
        if let Some((name, ox, oy)) = self.monitor_drag.clone() {
            if !self.ui.down {
                self.monitor_drag = None;
                if let Some(s) = layout.screens.iter().find(|s| s.name == name) {
                    let dropped = Rect::new((mx - ox - origin.0) / k, (my - oy - origin.1) / k, s.rect.w, s.rect.h);
                    let was = view(s.rect);
                    // a click without moving leaves things as they are
                    if (mx - ox - was.x).abs() + (my - oy - was.y).abs() > 4.0 {
                        let others: Vec<Rect> = layout.screens.iter().filter(|o| o.name != name && o.rect != s.rect).map(|o| o.rect).collect();
                        let at = snap_screen(dropped, &others);
                        let m = self.monitor_setting(&name);
                        (m.x, m.y, m.placed) = (at.0 as i32, at.1 as i32, true);
                    }
                }
            }
        }
        c.text(card.x + 16.0, card.bottom() - 12.0, "Drag the screens to match where they stand. The bar marks the main screen.", 11.0, false, t.text_dim);
        // ---- the chosen screen
        let name = self.monitor_selected.clone();
        let Some(d) = displays.iter().find(|d| d.name == name).cloned() else { return };
        let on = layout.screens.iter().find(|s| s.name == name).cloned();
        let saved = self.settings.monitors.iter().find(|m| m.name == name).cloned().unwrap_or_default();
        let is_primary = on.as_ref().is_some_and(|s| s.primary);
        self.caption(c, &format!("Screen {name}"));
        let screens_on = layout.screens.len();
        // exactly the rows drawn below (information rows are a little shorter)
        let info = row_h() - 6.0;
        let enabled_row = if on.is_some() && screens_on == 1 { info } else { row_h() };
        let main_rows = if on.is_some() && !is_primary { 2.0 * row_h() } else if is_primary { info } else { 0.0 };
        let mode_rows = if d.resolutions().is_empty() { info } else if d.refresh_rates(d.width, d.height).len() > 1 { 2.0 * row_h() } else { row_h() };
        self.card(c, enabled_row + main_rows + mode_rows + row_h());
        let enabled = on.is_some();
        // the last screen cannot be switched off
        if enabled && screens_on == 1 {
            self.row_info(c, "Use this screen", "On (the only one)");
        } else if self.row_toggle(c, "Use this screen", "", enabled) != enabled {
            self.monitor_setting(&name).enabled = !enabled;
            if enabled {
                self.monitor_setting(&name).primary = false;
            }
        }
        if on.is_some() && !is_primary {
            if self.row_button(c, "Main screen", "Taskbar, launcher and notifications", "Use as main", false) {
                self.monitor_setting(&name);
                for m in self.settings.monitors.iter_mut() {
                    m.primary = m.name == name;
                    m.mirror &= m.name != name;
                }
            }
            let v = self.row_toggle(c, "Mirror the main screen", "Show the same picture", saved.mirror);
            if v != saved.mirror {
                let m = self.monitor_setting(&name);
                m.mirror = v;
                m.placed &= v;
            }
        } else if is_primary {
            self.row_info(c, "Main screen", "Yes");
        }
        // resolution and refresh rate
        let modes = d.resolutions();
        if modes.is_empty() {
            self.row_info(c, "Resolution", &format!("{} × {}", d.width, d.height));
        } else {
            let names: Vec<String> = modes.iter().map(|m| format!("{} × {}", m.w, m.h)).collect();
            let cur = modes.iter().position(|m| (m.w, m.h) == (d.width, d.height)).unwrap_or(0);
            if let Some(i) = self.row_dropdown(c, "Screen resolution", "", names, cur) {
                let m = modes[i];
                self.monitor_setting(&name);
                self.try_mode(&name, (m.w, m.h, m.hz), (d.width, d.height, hz_of(&d)));
            }
            let rates = d.refresh_rates(d.width, d.height);
            if rates.len() > 1 {
                let names: Vec<String> = rates.iter().map(|h| format!("{h} Hz")).collect();
                let cur = rates.iter().position(|h| (*h as f32 * 1000.0 - d.refresh_mhz as f32).abs() < 1500.0).unwrap_or(0);
                if let Some(k) = self.row_dropdown(c, "Refresh rate", "Higher is smoother", names, cur) {
                    self.monitor_setting(&name);
                    self.try_mode(&name, (d.width, d.height, rates[k]), (d.width, d.height, hz_of(&d)));
                }
            }
        }
        let steps = [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
        let mut names = vec![format!("Automatic ({:.0}%)", d.effective_scale(&self.settings) * 100.0)];
        names.extend(steps.iter().map(|s| format!("{:.0}%", s * 100.0)));
        let cur = saved.scale.and_then(|v| steps.iter().position(|s| (*s - v).abs() < 0.01)).map(|k| k + 1).unwrap_or(0);
        if let Some(k) = self.row_dropdown(c, "Scale", "Size of text and controls", names, cur) {
            self.monitor_setting(&name).scale = (k > 0).then(|| steps[k - 1]);
        }
        self.night_rows(c);
        self.vrr_row(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_dropped_screen_snaps_beside_or_above_its_neighbour() {
        let main = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let m = |x, y| Rect::new(x, y, 1280.0, 1024.0);
        assert_eq!(snap_screen(m(2100.0, 30.0), &[main]), (1920.0, 0.0), "right of it, tops lined up");
        assert_eq!(snap_screen(m(-1500.0, 400.0), &[main]), (-1280.0, 400.0), "left, kept lower");
        assert_eq!(snap_screen(m(300.0, 900.0), &[main]).1, 1080.0, "below");
        assert_eq!(snap_screen(m(310.0, -1300.0), &[main]).1, -1024.0, "above");
        // never overlapping another screen
        let right = Rect::new(1920.0, 0.0, 1280.0, 1024.0);
        let at = snap_screen(m(1900.0, 10.0), &[main, right]);
        assert!([main, right].iter().all(|o| !(at.0 < o.right() - 1.0 && at.0 + 1280.0 > o.x + 1.0 && at.1 < o.bottom() - 1.0 && at.1 + 1024.0 > o.y + 1.0)), "{at:?}");
    }
}
