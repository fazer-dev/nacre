//! Settings > Lock Screen: the pictures behind the lock screen and the login screen.
use super::settings_ui::row_h;
use super::*;
use glass_ui::library::Kind;
use glass_ui::picker;

impl Desktop {
    /// The wallpaper to show now: the lock screen may have its own.
    pub(crate) fn shown_wallpaper(&self) -> (usize, String) {
        if self.locked && !self.settings.lock_wallpaper.is_empty() {
            (3, self.settings.lock_wallpaper.clone())
        } else {
            (self.settings.wallpaper, self.settings.wallpaper_id.clone())
        }
    }
    /// (id, name) of every still picture in the library.
    fn still_pictures(&mut self) -> Vec<(String, String)> {
        self.ensure_library();
        self.library.iter().filter(|e| e.kind == Kind::Still && !e.id.starts_with("art/")).map(|e| (e.id.clone(), format!("{}: {}", e.group, e.name))).collect()
    }
    /// Draw the chosen picture and hand it to the helper that may change the login screen.
    pub fn set_login_wallpaper(&mut self, id: Option<&str>) {
        let helper = glass_ui::beside_program("nacre-login-wallpaper");
        let arg = match id {
            None => "--default".to_string(),
            Some(id) => {
                let before = std::mem::replace(&mut self.settings.wallpaper_id, id.to_string());
                let kind = std::mem::replace(&mut self.settings.wallpaper, 3);
                let (w, h) = (self.phys.0.clamp(1280, 3840), self.phys.1.clamp(720, 2160));
                let picture = self.wallpaper_picture(w, h);
                (self.settings.wallpaper_id, self.settings.wallpaper) = (before, kind);
                self.wp_src = None;
                let file = glass_ui::settings::cache_dir().join("login-wallpaper.png");
                let saved = file.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && picture.save_png(&file).is_ok();
                if !saved {
                    self.notify("The login screen was not changed", "The picture could not be prepared.");
                    return;
                }
                file.display().to_string()
            }
        };
        self.events.push(ShellEvent::Launch { argv: vec!["pkexec".into(), helper, arg] });
    }
    pub(super) fn screen_pictures_ui(&mut self, c: &mut Canvas) {
        let pictures = self.still_pictures();
        self.caption(c, "Pictures");
        self.card(c, row_h() * 4.0);
        let mut names = vec!["Same as the desktop".to_string()];
        names.extend(pictures.iter().map(|p| p.1.clone()));
        let at = pictures.iter().position(|p| p.0 == self.settings.lock_wallpaper).map_or(0, |i| i + 1);
        if let Some(k) = self.row_dropdown(c, "Lock screen picture", "", names.clone(), at) {
            self.settings.lock_wallpaper = if k == 0 { String::new() } else { pictures[k - 1].0.clone() };
            self.settings_dirty = true;
        }
        if self.row_button(c, "A lock screen picture of your own", "Added to your wallpapers", "Choose…", false) {
            let r = picker::Request::open("Choose a lock screen picture").with_filter("Pictures", &["*.png", "*.jpg", "*.jpeg", "*.webp"]);
            self.browse_for(boxes::Asked::LockPicture, r);
        }
        names[0] = "Choose a picture…".into();
        if let Some(k) = self.row_dropdown(c, "Login screen picture", "For everyone; asks for the administrator password", names, 0) {
            if k > 0 {
                let id = pictures[k - 1].0.clone();
                self.set_login_wallpaper(Some(&id));
            }
        }
        if self.row_button(c, "Usual login picture", "Back to the one Nacre came with", "Restore", false) {
            self.set_login_wallpaper(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_lock_and_login_screens_can_have_their_own_pictures() {
        let d = std::env::temp_dir().join(format!("nacre-login-{}", std::process::id()));
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe {
            std::env::set_var("GLASS_CONFIG_DIR", d.join("config"));
            std::env::set_var("GLASS_CACHE_DIR", d.join("cache"));
        }
        let mut desk = Desktop::new(1280, 800, Settings { lock_wallpaper: "colors/00-red.jpg".into(), ..Default::default() });
        let mut c = Canvas::new(1280, 800);
        desk.frame(16.0, &mut c);
        assert_eq!(desk.shown_wallpaper().1, desk.settings.wallpaper_id);
        desk.locked = true;
        assert_eq!(desk.shown_wallpaper().1, "colors/00-red.jpg");
        desk.locked = false;
        desk.set_login_wallpaper(Some("colors/08-blue.jpg"));
        let argv = desk.events.iter().find_map(|e| match e { ShellEvent::Launch { argv } => Some(argv.clone()), _ => None }).expect("the helper is asked");
        assert!(argv[0] == "pkexec" && argv[2].ends_with("login-wallpaper.png"), "{argv:?}");
        assert_eq!(desk.settings.wallpaper_id, glass_ui::library::DEFAULT, "the desktop keeps its own");
        // the helper, in folders of the test's own
        let (etc, theme) = (d.join("etc"), d.join("theme"));
        std::fs::create_dir_all(&theme).unwrap();
        let helper = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/nacre-login-wallpaper");
        let run = |arg: &str| std::process::Command::new("bash").arg(&helper).arg(arg).env("NACRE_ETC", &etc).env("NACRE_SDDM_THEME", &theme).output().unwrap().status.success();
        assert!(run(&argv[2]));
        assert!(etc.join("login-wallpaper.png").is_file() && std::fs::read_to_string(theme.join("theme.conf.user")).unwrap().contains("login-wallpaper.png"));
        assert!(!run("/etc/hostname") && !run("--other"), "only pictures");
        assert!(run("--default") && !etc.join("login-wallpaper.png").exists() && !theme.join("theme.conf.user").exists());
        let _ = std::fs::remove_dir_all(d);
    }
}
