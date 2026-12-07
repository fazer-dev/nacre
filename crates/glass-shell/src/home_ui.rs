//! Settings > Home: the computer at a glance (what is connected, how it is drawn, how it looks) and the few settings
//! people reach for most. Each tile opens its page.
use super::settings_ui::{glyph_page_icon, row_h};
use super::*;

impl Desktop {
    pub(super) fn page_home(&mut self, c: &mut Canvas, win: usize) {
        let t = self.tokens.clone();
        if self.home_names.is_none() {
            // (tests and screenshots never read the real machine's names)
            let fake = std::env::var("GLASS_SERVICES").is_ok_and(|v| v == "fake");
            let names = if fake {
                ("Nacre".to_string(), "you".to_string())
            } else {
                (std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).ok().filter(|h| !h.is_empty()).unwrap_or_else(|| "This computer".into()), std::env::var("USER").unwrap_or_default())
            };
            self.home_names = Some(names);
        }
        let (host, user) = self.home_names.clone().unwrap_or_default();
        let card = self.card(c, 112.0);
        glass_ui::brand::mark(c, Rect::new(card.x + 20.0, card.y + 20.0, 72.0, 72.0));
        let name = c.ellipsize(&host, 26.0, true, card.w - 112.0 - 200.0);
        c.text(card.x + 112.0, card.y + 52.0, &name, 26.0, true, t.text);
        let who = if user.is_empty() { "Nacre".to_string() } else { format!("{user}  ·  Nacre") };
        c.text(card.x + 112.0, card.y + 76.0, &who, 13.0, false, t.text_dim);
        let about = Rect::new(card.right() - 190.0, card.y + 40.0, 170.0, 32.0);
        self.reg("home:about", about);
        let id = self.nid();
        if self.ui.button(c, &t, id, about, "About this computer", false) {
            self.windows[win].page = P_ABOUT;
        }

        // what is going on
        self.caption(c, "At a glance");
        let s = self.sys.clone();
        let network = match (&s.wifi_active, s.wifi_present, s.wifi_on) {
            (Some(n), _, _) => format!("Connected to {n}"),
            (None, false, _) => "No Wi-Fi adapter".into(),
            (None, true, true) => "Not connected".into(),
            (None, true, false) => "Off".into(),
        };
        let bluetooth = match (s.bt_present, s.bt_on, s.bt_devs.iter().filter(|d| d.connected).count()) {
            (false, _, _) => "Not available".into(),
            (true, false, _) => "Off".into(),
            (true, true, 0) => "On".into(),
            (true, true, n) => format!("{n} connected"),
        };
        let sound = match s.volume {
            None => "No audio service".into(),
            Some((_, true)) => "Muted".into(),
            Some((v, false)) => format!("{v}%"),
        };
        let power = match s.battery {
            None => "Plugged in".into(),
            Some((p, true)) => format!("{p}%  ·  charging"),
            Some((p, false)) => format!("{p}%"),
        };
        let graphics = if self.renderer_info.is_empty() {
            "Unknown".to_string()
        } else if self.renderer_info.contains("CPU") {
            "Drawn by the processor".to_string()
        } else {
            self.renderer_info.split_once('(').and_then(|(_, r)| r.split_once(')')).map(|(n, _)| n.split('/').next().unwrap_or(n).trim().to_string()).unwrap_or_else(|| "Graphics card".into())
        };
        let appearance = ["Light", "Dark", "Automatic"][self.settings.theme.min(2)].to_string();
        let tiles: [(usize, &str, String); 8] = [
            (P_NETWORK, "Wi-Fi", network),
            (P_BLUETOOTH, "Bluetooth", bluetooth),
            (P_SOUND, "Sound", sound),
            (P_DISPLAYS, "Display", format!("{} × {}", self.phys.0, self.phys.1)),
            (P_GRAPHICS, "Graphics", graphics),
            (P_POWER, "Power", power),
            (P_APPEARANCE, "Appearance", appearance),
            (P_UPDATES, "Updates", "New versions".into()),
        ];
        let cols = if self.sp.w >= 500.0 { 4 } else { 2 };
        let (gap, th) = (10.0, 88.0);
        let tw = (self.sp.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let top = self.sp.y;
        for (k, (page, title, value)) in tiles.iter().enumerate() {
            let r = Rect::new(self.sp.x + (k % cols) as f32 * (tw + gap), top + (k / cols) as f32 * (th + gap), tw, th);
            let id = self.nid();
            self.ui.ids.push(id);
            self.reg(&format!("home:{title}"), r);
            let hov = self.ui.hover(r);
            if t.opaque {
                c.fill_rrect(r, 14.0, t.opaque_card);
                c.stroke_rrect(r.inset(0.5), 14.0, 1.0, t.opaque_edge);
            } else {
                c.fill_rrect(r, 14.0, t.wash(if hov { 26 } else { 16 }));
                c.stroke_rrect(r.inset(0.5), 14.0, 1.0, t.wash(22));
            }
            c.cursor_area(r, "pointer");
            if self.ui.focus == Some(id) {
                c.stroke_rrect(r.inset(-1.0), 15.0, 2.0, t.text);
            }
            glyph_page_icon(c, Rect::new(r.x + 14.0, r.y + 14.0, 26.0, 26.0), *page);
            c.text(r.x + 14.0, r.y + 60.0, title, 14.0, true, t.text);
            let v = c.ellipsize(value, 12.0, false, tw - 28.0);
            c.text(r.x + 14.0, r.y + 77.0, &v, 12.0, false, t.text_dim);
            if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                self.windows[win].page = *page;
                self.ui.clicked = false;
            }
        }
        let rows = tiles.len().div_ceil(cols) as f32;
        self.sp.y = top + rows * (th + gap) + 10.0;

        // the few settings people change most
        self.caption(c, "Quick settings");
        self.card(c, row_h() * 3.0);
        let th_i = self.settings.theme.min(2);
        if let Some(k) = self.row_segmented(c, "Mode", ["Light", "Dark", "Follow the time of day"][th_i], &["Light", "Dark", "Auto"], th_i) {
            self.settings.theme = k;
        }
        let v = self.row_toggle(c, "Reduce motion", "Skip animations", self.settings.reduced_motion);
        self.settings.reduced_motion = v;
        let v = self.row_toggle(c, "Opaque windows", "Replace glass with solid surfaces: the lightest on the graphics", self.settings.opaque);
        self.settings.opaque = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A corner of the screen runs its action after the pointer rests there a moment, once.
    #[test]
    fn a_hot_corner_runs_its_action_after_a_moment() {
        let d0 = std::env::temp_dir().join(format!("nacre-corner-{}", std::process::id()));
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe {
            std::env::set_var("GLASS_CONFIG_DIR", d0.join("config"));
            std::env::set_var("GLASS_CACHE_DIR", d0.join("cache"));
            std::env::set_var("GLASS_SERVICES", "fake");
        }
        let mut d = Desktop::new(1280, 800, Settings { corner_tl: 3, corner_br: 1, ..Settings::default() });
        let mut c = Canvas::new(1280, 800);
        for _ in 0..10 {
            d.frame(16.0, &mut c);
        }
        d.pointer_move(1.0, 1.0);
        for _ in 0..8 {
            d.frame(16.0, &mut c);
        }
        assert!(!d.launcher_open, "not at once");
        for _ in 0..30 {
            d.frame(16.0, &mut c);
        }
        assert!(d.launcher_open, "the top left corner opens the launcher");
        d.launcher_open = false;
        for _ in 0..30 {
            d.frame(16.0, &mut c);
        }
        assert!(!d.launcher_open, "once, not again while the pointer stays");
        d.pointer_move(640.0, 400.0);
        for _ in 0..5 {
            d.frame(16.0, &mut c);
        }
        d.pointer_move(1279.0, 799.0);
        for _ in 0..40 {
            d.frame(16.0, &mut c);
        }
        assert!(d.overview, "the bottom right corner shows all windows");
        let _ = std::fs::remove_dir_all(d0);
    }
    /// Settings opens on Home, whose tiles open their pages.
    #[test]
    fn settings_opens_on_home_and_its_tiles_open_their_pages() {
        let d0 = std::env::temp_dir().join(format!("nacre-home-{}", std::process::id()));
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe {
            std::env::set_var("GLASS_CONFIG_DIR", d0.join("config"));
            std::env::set_var("GLASS_CACHE_DIR", d0.join("cache"));
            std::env::set_var("GLASS_SERVICES", "fake");
        }
        let mut d = Desktop::new(1280, 800, Settings::default());
        let mut c = Canvas::new(1280, 800);
        d.open_app(AppKind::Settings);
        for _ in 0..40 {
            d.frame(16.0, &mut c);
        }
        let page = |d: &Desktop| d.windows.iter().find(|w| w.app == AppKind::Settings).unwrap().page;
        assert_eq!(page(&d), P_HOME, "the first page is Home");
        for label in ["home:Wi-Fi", "home:Bluetooth", "home:Sound", "home:Display", "home:Graphics", "home:Power", "home:Appearance", "home:Updates", "home:about"] {
            assert!(d.srect(label).is_some(), "{label} is on the page");
        }
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            c.pm.save_png(std::path::Path::new(&dir).join("settings-home.png")).ok();
        }
        let r = d.srect("home:Display").unwrap();
        d.pointer_move(r.x + 20.0, r.y + 20.0);
        d.frame(16.0, &mut c);
        d.pointer_button(true);
        d.frame(16.0, &mut c);
        d.pointer_button(false);
        d.frame(16.0, &mut c);
        assert_eq!(page(&d), P_DISPLAYS, "a tile opens its page");
        let _ = std::fs::remove_dir_all(d0);
    }
}
