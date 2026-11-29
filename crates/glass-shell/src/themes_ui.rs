//! Settings > Themes: the presets as little pictures of the desktop, applying one (with its widget layout and font),
//! and the way back to a look you made yourself.
use super::*;
use super::fonts_ui::FontFor;
use super::settings_ui::row_h;
use super::widgets::{Placed, WidgetLayer, preset};
use glass_ui::presets::{self, Preset, Side, Spot};

/// A look of your own, kept when a theme replaces it.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct MyLook {
    pub settings: Settings,
    /// The widget layout, as it is saved.
    pub widgets: String,
}
fn my_look_file() -> std::path::PathBuf {
    glass_ui::settings::config_dir().join("my-look.json")
}
pub fn my_look() -> Option<MyLook> {
    serde_json::from_str(&std::fs::read_to_string(my_look_file()).ok()?).ok()
}

/// Widgets that hold something of yours: a theme never takes them away.
fn mine(p: &Placed) -> bool {
    matches!(p.kind.as_str(), "note" | "shortcut")
}

impl Desktop {
    /// The decorative widgets as lines, order aside: what a theme may replace.
    fn layout_of(items: &[Placed]) -> Vec<String> {
        let mut v: Vec<String> = items.iter().filter(|p| !mine(p)).map(|p| format!("{} {:.0} {:.0} {}", p.kind, p.width, p.height, p.w.config())).collect();
        v.sort();
        v
    }
    /// Where a preset's widget goes on this screen.
    fn theme_widget(&self, spot: &Spot) -> Option<(Placed, (i32, i32))> {
        let mut w = self.widgets.registry.create(spot.kind)?;
        if !spot.config.is_empty() {
            w.set_config(spot.config);
        }
        let sizes = w.sizes();
        let (cw, ch) = sizes[(spot.size as usize).min(sizes.len() - 1)];
        let (width, height) = preset((cw, ch));
        Some((Placed { kind: spot.kind.into(), col: 0, row: 0, width, height, w, letters: Default::default() }, (cw as i32, ch as i32)))
    }
    fn theme_widgets(&mut self, spots: &[Spot]) {
        self.widgets.grab = None;
        self.widgets.items.retain(mine);
        let (cols, rows) = self.widget_grid();
        for spot in spots {
            let Some((mut item, (w, h))) = self.theme_widget(spot) else { continue };
            // cells are counted from the right edge
            let col = match spot.side {
                Side::Right => spot.col as i32,
                Side::Left => cols - w - spot.col as i32,
                Side::Middle => (cols - w) / 2,
            };
            let row = if spot.row < 0 { rows - h + spot.row as i32 + 1 } else { spot.row as i32 };
            let want = (col.clamp(0, (cols - w).max(0)), row.clamp(0, (rows - h).max(0)));
            let spot = if self.widgets.free((want.0, want.1, w, h), None, cols, rows) { Some(want) } else { self.widgets.find_spot(w, h, cols, rows) };
            // a screen too small for it goes without
            if let Some((col, row)) = spot {
                (item.col, item.row) = (col, row);
                self.widgets.items.push(item);
            }
        }
        self.widgets_save();
    }
    /// Is the desktop as some theme left it (so there is nothing of yours to keep)?
    fn wearing_a_theme(&self) -> bool {
        presets::PRESETS.iter().any(|p| {
            if !self.theme_is_on(p) {
                return false;
            }
            let theirs: Vec<Placed> = p.widgets.iter().filter_map(|s| self.theme_widget(s).map(|w| w.0)).collect();
            let theirs = Self::layout_of(&theirs);
            // a small screen may show fewer of them
            Self::layout_of(&self.widgets.items).iter().all(|l| theirs.contains(l))
        })
    }
    /// Does the desktop look like this preset now? (A font still on its way counts.)
    pub fn theme_is_on(&self, p: &Preset) -> bool {
        if self.wanted_font.as_deref() == Some(p.font) || self.font_job.as_ref().is_some_and(|j| j.apply == Some(FontFor::Interface) && j.name == p.font) {
            let mut s = self.settings.clone();
            s.font_family = p.font.into();
            return p.matches(&s);
        }
        p.matches(&self.settings)
    }
    pub fn apply_theme(&mut self, name: &str) {
        let Some(p) = presets::find(name) else { return };
        if !self.wearing_a_theme() {
            let keep = MyLook { settings: self.settings.clone(), widgets: self.widgets.text() };
            let file = my_look_file();
            if let Some(d) = file.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            // without a way back, nothing is changed
            if let Err(e) = serde_json::to_string(&keep).map_err(std::io::Error::other).and_then(|t| std::fs::write(file, t)) {
                self.notify("The theme was not applied", &format!("Your present look could not be saved first: {e}"));
                return;
            }
        }
        p.apply(&mut self.settings);
        self.wallpaper_changed();
        self.want_font(p.font);
        self.theme_widgets(p.widgets);
    }
    /// Back to the look you had before the themes.
    pub fn restore_my_look(&mut self) {
        let Some(old) = my_look() else { return };
        presets::copy_look(&old.settings, &mut self.settings);
        self.settings.sanitize();
        self.wallpaper_changed();
        self.want_font("");
        // the family chosen then, even if it has since gone (text falls back to the built-in one)
        self.settings.font_family = old.settings.font_family.clone();
        let mut then = WidgetLayer::new();
        then.parse(&old.widgets);
        self.widgets.grab = None;
        self.widgets.items.retain(mine);
        self.widgets.items.extend(then.items.into_iter().filter(|p| !mine(p)));
        self.widgets_save();
    }
    fn wallpaper_changed(&mut self) {
        self.wp_src = None;
        self.settings_dirty = true;
    }

    /// A small picture of the desktop as a preset makes it.
    fn theme_preview(&mut self, c: &mut Canvas, p: &Preset, r: Rect, budget: &mut u32) {
        let mut s = self.settings.clone();
        p.apply(&mut s);
        s.opaque = false;
        s.high_contrast = false;
        let k = Tokens::from_settings(&s);
        let key = format!("theme:{}", p.wallpaper);
        if !self.wp_thumbs2.contains_key(&key) && *budget > 0 {
            *budget -= 1;
            let pm = self.library_entry(p.wallpaper).and_then(|e| glass_ui::library::thumbnail(&e.path, (r.w * 2.0) as u32, (r.h * 2.0) as u32)).map(std::sync::Arc::new);
            self.wp_thumbs2.insert(key.clone(), pm);
        }
        match self.wp_thumbs2.get(&key).cloned().flatten() {
            Some(pm) => c.draw_image_k(r.x, r.y, &pm, r.w * c.scale() / pm.width() as f32, 10.0),
            None => c.fill_rrect(r, 10.0, [30, 34, 48, 255]),
        }
        // pictures are read a few per frame: ask for another while some are missing
        self.settings_busy |= !self.wp_thumbs2.contains_key(&key);
        c.push_clip(r);
        // the glass as it will be: its own tone, more solid the more tinted and the less clear
        let solid = 0.25 + 0.45 * s.glass_opacity + 0.3 * (1.0 - s.clarity);
        let g = |boost: f32| [k.opaque_surface[0], k.opaque_surface[1], k.opaque_surface[2], ((solid + boost).clamp(0.2, 0.96) * 255.0) as u8];
        let rim = [255, 255, 255, (30.0 + 150.0 * s.win_border) as u8];
        let topbar = s.bar_style >= 2;
        if topbar {
            c.fill_rrect(Rect::new(r.x, r.y, r.w, 7.0), 0.0, g(0.1));
            c.fill_rrect(Rect::new(r.x + r.w / 2.0 - 9.0, r.y + 2.5, 18.0, 2.5), 1.2, k.text);
        }
        // one window
        let win = Rect::new(r.x + r.w * 0.17, r.y + r.h * 0.2, r.w * 0.5, r.h * 0.48);
        let radius = (s.win_radius * 0.4).min(11.0);
        if s.win_shadow > 0.05 {
            c.soft_shadow(win, radius, 8.0, (s.win_shadow * 0.5).min(1.0));
        }
        c.fill_rrect(win, radius, g(0.15));
        c.stroke_rrect(win.inset(0.5), radius, 1.0, rim);
        for i in 0..3 {
            let x = if s.win_buttons_left { win.x + 8.0 + i as f32 * 7.0 } else { win.right() - 8.0 - i as f32 * 7.0 };
            c.fill_circle(x, win.y + 7.0, 2.2, if i == 0 { k.accent } else { k.text_dim });
        }
        // two lines of text in the theme's inks, and a button in its accent
        c.fill_rrect(Rect::new(win.x + 8.0, win.y + 17.0, win.w * 0.55, 3.5), 1.7, k.text);
        c.fill_rrect(Rect::new(win.x + 8.0, win.y + 25.0, win.w * 0.4, 3.0), 1.5, k.text_dim);
        c.fill_rrect(Rect::new(win.right() - 30.0, win.bottom() - 13.0, 22.0, 7.0), (s.win_radius * 0.15).min(3.5), k.accent);
        // widgets, roughly where they will be (the screen is about 18 cells by 9)
        let cell = (r.w / 18.0, (r.h - 12.0) / 9.0);
        for spot in p.widgets {
            let Some((_, (w, h))) = self.theme_widget(spot) else { continue };
            let x = match spot.side {
                Side::Left => r.x + 3.0 + spot.col as f32 * cell.0,
                Side::Right => r.right() - 3.0 - (spot.col as i32 + w) as f32 * cell.0,
                Side::Middle => r.x + (r.w - w as f32 * cell.0) / 2.0,
            };
            let y = if spot.row < 0 { r.bottom() - 12.0 - h as f32 * cell.1 } else { r.y + 9.0 + spot.row as f32 * cell.1 };
            let wr = Rect::new(x, y, w as f32 * cell.0 - 2.0, h as f32 * cell.1 - 2.0);
            if !spot.config.contains("card=0") {
                c.fill_rrect(wr, (s.win_radius * 0.25).min(6.0), g(-0.05));
            }
            if spot.kind == "visualizer" {
                for i in 0..((wr.w / 4.0) as usize) {
                    let bh = wr.h * (0.2 + 0.6 * ((i * 7 + 3) % 11) as f32 / 11.0);
                    c.fill_rrect(Rect::new(wr.x + i as f32 * 4.0 + 1.0, wr.bottom() - bh, 2.0, bh), 1.0, k.accent);
                }
            } else {
                c.fill_rrect(Rect::new(wr.x + 3.0, wr.y + 3.0, (wr.w * 0.5).max(4.0), 3.0), 1.5, [255, 255, 255, 220]);
            }
        }
        // the taskbar
        if !s.dock_autohide {
            let side = s.dock_pos == 1 || s.dock_pos == 3;
            let thick = (s.dock_icon * 0.3).clamp(9.0, 17.0);
            let along = if side { r.h - if topbar { 7.0 } else { 0.0 } } else { r.w };
            let icons = 6.0;
            let len = if s.bar_fit { icons * thick + 8.0 } else { along * s.bar_length - if s.bar_floating { 10.0 } else { 0.0 } };
            let start = match s.bar_align {
                0 => 0.0,
                2 => along - len,
                _ => (along - len) / 2.0,
            };
            let off = if s.bar_floating { 4.0 } else { 0.0 };
            let bar = match s.dock_pos {
                1 => Rect::new(r.x + off, r.y + if topbar { 7.0 } else { 0.0 } + start, thick, len),
                2 => Rect::new(r.x + start, r.y + off, len, thick),
                3 => Rect::new(r.right() - off - thick, r.y + start, thick, len),
                _ => Rect::new(r.x + start, r.bottom() - off - thick, len, thick),
            };
            let br = (s.bar_radius * 0.35).min(thick / 2.0);
            c.fill_rrect(bar, br, g(0.05));
            c.stroke_rrect(bar.inset(0.5), br, 1.0, rim);
            let d = thick - 4.0;
            let first = if s.dock_center || s.bar_fit { ((if side { bar.h } else { bar.w }) - icons * (d + 3.0)) / 2.0 } else { 4.0 };
            for i in 0..icons as usize {
                let at = first + i as f32 * (d + 3.0);
                let ir = if side { Rect::new(bar.x + 2.0, bar.y + at, d, d) } else { Rect::new(bar.x + at, bar.y + 2.0, d, d) };
                let col = if i == 0 { k.accent } else { [k.text[0], k.text[1], k.text[2], 150] };
                c.fill_rrect(ir, d * 0.28, col);
            }
        }
        c.pop_clip();
    }

    pub(super) fn page_themes(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        if let Some(note) = self.font_job.as_ref().map(|j| format!("Downloading the font {}…", j.name)).or_else(|| self.font_msg.clone()) {
            self.card(c, row_h());
            self.row_begin(c, &note, "Until it arrives the built-in font is used", row_h());
        }
        if my_look_file().is_file() {
            self.card(c, row_h());
            if self.row_button(c, "Your own look", "How the desktop was before you chose a theme", "Restore", false) {
                self.restore_my_look();
            }
        }
        let mut budget = 3;
        let mut choose = None;
        let (cols, gap) = (if self.sp.w >= 560.0 { 3usize } else { 2 }, 12.0f32);
        let tw = ((self.sp.w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let ph = (tw * 9.0 / 16.0).floor();
        let th = ph + 44.0;
        for group in presets::GROUPS {
            self.caption(c, group);
            let list: Vec<&'static Preset> = presets::PRESETS.iter().filter(|p| p.group == group).collect();
            let top = self.sp.y;
            for (i, p) in list.iter().enumerate() {
                let r = Rect::new(self.sp.x + (i % cols) as f32 * (tw + gap), top + (i / cols) as f32 * (th + gap), tw, th);
                let id = self.nid();
                self.ui.ids.push(id);
                self.reg(&format!("theme:{}", p.name), r);
                if !self.visible(r) {
                    continue;
                }
                let picture = Rect::new(r.x, r.y, tw, ph);
                self.theme_preview(c, p, picture, &mut budget);
                let on = self.theme_is_on(p);
                let hov = self.ui.hover(r);
                if on {
                    c.stroke_rrect(picture.inset(-2.0), 12.0, 2.5, t.accent);
                } else if hov {
                    c.stroke_rrect(picture.inset(-1.5), 11.5, 1.5, t.wash(150));
                }
                if self.ui.focus == Some(id) {
                    c.stroke_rrect(picture.inset(-4.0), 14.0, 2.0, t.text);
                }
                let name = c.ellipsize(&if on { format!("✓ {}", p.name) } else { p.name.to_string() }, 13.0, true, tw - 4.0);
                c.text(r.x + 2.0, r.y + ph + 17.0, &name, 13.0, true, t.text);
                let about = c.ellipsize(p.about, 11.5, false, tw - 4.0);
                c.text(r.x + 2.0, r.y + ph + 33.0, &about, 11.5, false, t.text_dim);
                if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                    choose = Some(p.name);
                }
            }
            self.sp.y = top + list.len().div_ceil(cols) as f32 * (th + gap) + 4.0;
        }
        if let Some(name) = choose {
            self.apply_theme(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::canvas::Canvas;

    fn run(d: &mut Desktop, c: &mut Canvas) {
        for _ in 0..8 {
            d.frame(40.0, c);
        }
    }
    fn click(d: &mut Desktop, c: &mut Canvas, name: &str) {
        let r = d.srect(name).unwrap_or_else(|| panic!("no {name}"));
        d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        run(d, c);
        d.pointer_button(true);
        d.frame(16.0, c);
        d.pointer_button(false);
        run(d, c);
    }
    fn shot(c: &Canvas, name: &str) {
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            c.save_png(&std::path::Path::new(&shots).join(name)).unwrap();
        }
    }
    fn kinds(d: &Desktop) -> Vec<&str> {
        d.widgets.items.iter().map(|p| p.kind.as_str()).collect()
    }

    #[test]
    fn every_theme_dresses_the_desktop_keeps_what_is_yours_and_can_be_undone() {
        let dir = std::env::temp_dir().join(format!("nacre-themes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe {
            std::env::set_var("GLASS_CONFIG_DIR", dir.join("config"));
            std::env::set_var("GLASS_CACHE_DIR", dir.join("cache"));
            std::env::set_var("GLASS_DATA_DIR", dir.join("data"));
            std::env::set_var("GLASS_FONT_DIRS", dir.join("fonts"));
        }
        let start = Settings { reduced_motion: true, text_scale: 1, blur: 11.0, wallpaper_id: "colors/00-red.jpg".into(), dock_pins: vec!["glass:settings".into()], ..Default::default() };
        let (w, h) = (1920u32, 1080u32);
        let mut d = Desktop::new(w, h, start.clone());
        let mut c = Canvas::new(w, h);
        // my own widgets: a note and a clock somewhere
        d.add_widget("note");
        d.add_widget("system");
        run(&mut d, &mut c);
        assert_eq!(kinds(&d), ["note", "system"]);
        let note = d.widgets.items[0].w.config();
        // families are never downloaded in this test: a download already "running" holds them off
        d.font_job = Some(fonts_ui::Job::idle("test"));
        for p in presets::PRESETS {
            d.apply_theme(p.name);
            run(&mut d, &mut c);
            assert!(d.theme_is_on(p), "{} is not on", p.name);
            assert_eq!(d.settings.wallpaper_id, p.wallpaper);
            assert!(d.library_entry(p.wallpaper).is_some(), "{}: the wallpaper is missing", p.name);
            // all of its widgets found a place on this screen, nothing lies on anything else, the note stayed
            assert_eq!(d.widgets.items.len(), p.widgets.len() + 1, "{}: {:?}", p.name, kinds(&d));
            assert!(d.widgets.items.iter().any(|i| i.kind == "note" && i.w.config() == note), "{} lost the note", p.name);
            let rects: Vec<Rect> = (0..d.widgets.items.len()).map(|i| d.widget_shown_rect(i).unwrap_or_else(|| panic!("{}: a widget does not fit", p.name))).collect();
            for (i, a) in rects.iter().enumerate() {
                for b in &rects[i + 1..] {
                    assert!(a.x >= b.right() - 0.5 || b.x >= a.right() - 0.5 || a.y >= b.bottom() - 0.5 || b.y >= a.bottom() - 0.5, "{}: widgets overlap", p.name);
                }
            }
            assert!(d.settings.reduced_motion && d.settings.dock_pins == ["glass:settings"]);
            shot(&c, &format!("theme-{}.png", p.name.to_lowercase().replace(' ', "-")));
        }
        // the look kept is the one I made, not one of the themes passed through on the way
        let kept = my_look().expect("kept");
        assert!(kept.settings.wallpaper_id == "colors/00-red.jpg" && kept.widgets.contains("system"));
        // from the Settings page
        d.apply_theme("Nacre");
        d.default_settings_page = P_THEMES;
        d.open_app(AppKind::Settings);
        run(&mut d, &mut c);
        run(&mut d, &mut c);
        shot(&c, "themes-page.png");
        click(&mut d, &mut c, "theme:Aurora");
        assert!(d.theme_is_on(presets::find("Aurora").unwrap()));
        click(&mut d, &mut c, "Your own look");
        assert!(d.settings.wallpaper_id == "colors/00-red.jpg" && d.settings.blur == 11.0 && d.settings.bar_style == start.bar_style, "{:?}", d.settings.wallpaper_id);
        let mut now = kinds(&d);
        now.sort();
        assert_eq!(now, ["note", "system"]);
        // the page fits a small screen too
        let mut small = Desktop::new(1024, 640, Settings { reduced_motion: true, ..Default::default() });
        let mut sc = Canvas::new(1024, 640);
        small.default_settings_page = P_THEMES;
        small.open_app(AppKind::Settings);
        run(&mut small, &mut sc);
        run(&mut small, &mut sc);
        sc.start_audit();
        small.frame(16.0, &mut sc);
        let faults = sc.text_faults();
        assert!(faults.is_empty(), "{faults:?}");
        shot(&sc, "themes-page-small.png");
        for (page, name) in [(P_APPEARANCE, "appearance"), (P_WALLPAPER, "wallpaper")] {
            let mut s = Desktop::new(1280, 800, Settings { reduced_motion: true, ..Default::default() });
            let mut sc = Canvas::new(1280, 800);
            s.default_settings_page = page;
            s.open_app(AppKind::Settings);
            for _ in 0..6 {
                run(&mut s, &mut sc);
            }
            sc.start_audit();
            s.frame(16.0, &mut sc);
            let faults = sc.text_faults();
            assert!(faults.is_empty(), "{name}: {faults:?}");
            if page == P_WALLPAPER {
                assert!(s.srect("wp group:Nacre").is_some() && s.srect("wp:nacre/14-graphite.jpg").is_some(), "the new pictures are listed");
            } else {
                assert!(s.srect("accent:Silver").is_some_and(|r| r.right() <= 1280.0));
            }
            shot(&sc, &format!("{name}-page.png"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
