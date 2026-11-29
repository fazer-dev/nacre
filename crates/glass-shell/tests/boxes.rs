//! Text boxes of the desktop: clicks place the cursor, and paths can be chosen in the file picker (a stand-in).
//! Nothing of this computer's settings, files or services is used.
use glass_shell::desktop::{AppKind, Desktop, content_rect};
use glass_ui::{Canvas, Rect, Settings};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

// Settings pages, by number
const P_KEYBOARD: usize = 16;
const P_NET_VPN: usize = 36;

/// A desktop whose settings, data and cache all live in a temporary folder.
fn desktop(tag: &str) -> (Desktop, Canvas, PathBuf) {
    // one folder for all of these tests: they run side by side and share the environment, which is set once and
    // never changed again (this file is its own test program, so nothing else can change it either)
    static SET: std::sync::Once = std::sync::Once::new();
    let root = std::env::temp_dir().join(format!("nacre-boxes-{}", std::process::id()));
    let dir = root.join(tag);
    std::fs::create_dir_all(&dir).unwrap();
    SET.call_once(|| {
        // SAFETY: set before any of these tests has started a desktop; only temporary folders
        unsafe {
            std::env::set_var("HOME", root.join("home"));
            std::env::set_var("GLASS_CONFIG_DIR", root.join("config"));
            std::env::set_var("GLASS_DATA_DIR", root.join("data"));
            std::env::set_var("GLASS_CACHE_DIR", root.join("cache"));
            std::env::set_var("XDG_CONFIG_HOME", root.join("xdg-config"));
            std::env::set_var("XDG_DATA_HOME", root.join("xdg-data"));
            std::env::set_var("GLASS_PICTURE_DIRS", root.join("pictures"));
            // laid out as a system-wide installation is: only your own folder holds your pictures
            std::env::set_var("GLASS_WALLPAPER_DIRS", root.join("data/wallpapers/mine"));
            std::env::set_var("GLASS_SOUNDS", "off");
        }
    });
    let mut d = Desktop::new(1280, 800, Settings { reduced_motion: true, ..Default::default() });
    // nothing of this computer is read or run
    d.net.dir = Some(dir.join("no-programs"));
    d.tasks.fixed = true;
    (d, Canvas::new(1280, 800), dir)
}
fn frames(d: &mut Desktop, c: &mut Canvas) {
    for _ in 0..4 {
        d.frame(40.0, c);
    }
}
fn shot(c: &Canvas, name: &str) {
    if let Some(dir) = std::env::var_os("GLASS_SHOTS").map(PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        c.save_png(&dir.join(name)).unwrap();
    }
}
fn press(d: &mut Desktop, c: &mut Canvas, x: f32, y: f32) {
    d.pointer_move(x, y);
    frames(d, c);
    d.pointer_button(true);
    d.frame(16.0, c);
    d.pointer_button(false);
    frames(d, c);
}
fn typed(d: &mut Desktop, c: &mut Canvas, s: &str) {
    for ch in s.chars() {
        d.key_text(&ch.to_string());
    }
    frames(d, c);
}
/// Press between `before` and what follows it, in a box whose words start `pad` in from its left.
fn press_after(d: &mut Desktop, c: &mut Canvas, r: Rect, pad: f32, size: f32, before: &str) {
    let x = r.x + pad + c.text_width(before, size, false);
    press(d, c, x, r.y + r.h / 2.0);
}
/// A stand-in picker that answers with `chosen`.
fn stand_in(d: &mut Desktop, dir: &Path, chosen: &Path) {
    let p = dir.join("picker");
    std::fs::write(&p, format!("#!/bin/sh\necho '{{\"uris\":[\"{}\"],\"filter\":0}}'\n", glass_ui::mime::uri_of(chosen))).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    d.use_picker(p, vec![]);
}
fn answered(d: &mut Desktop, c: &mut Canvas) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while d.picking() {
        assert!(std::time::Instant::now() < end, "the picker never answered");
        d.poll_services();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    frames(d, c);
}
/// Bring a control of the Settings window into view and say where it is.
fn control(d: &mut Desktop, c: &mut Canvas, name: &str) -> Rect {
    for _ in 0..60 {
        frames(d, c);
        let win = d.windows.last().expect("settings").rect;
        let r = d.srect(name).unwrap_or_else(|| panic!("no control {name}"));
        let area = d.settings_view(win);
        if r.y >= area.y && r.bottom() <= area.bottom() {
            return r;
        }
        d.pointer_move(area.x + area.w / 2.0, area.y + area.h / 2.0);
        d.wheel(if r.y < area.y { -1.0 } else { 1.0 });
    }
    panic!("{name} never came into view")
}

#[test]
fn a_click_moves_the_cursor_in_the_launcher_and_spotlight() {
    let (mut d, mut c, dir) = desktop("launcher");
    d.toggle_launcher();
    for _ in 0..40 {
        d.frame(40.0, &mut c);
    }
    typed(&mut d, &mut c, "abcdef");
    let r = d.launcher_rect();
    press_after(&mut d, &mut c, Rect::new(r.x + 24.0, r.y + 24.0, r.w - 48.0, 44.0), 16.0, 16.0, "abc");
    typed(&mut d, &mut c, "-");
    assert_eq!(d.query, "abc-def");
    d.key_delete();
    frames(&mut d, &mut c);
    assert_eq!(d.query, "abc-ef");
    d.key_chord('a');
    typed(&mut d, &mut c, "z");
    assert_eq!(d.query, "z");
    d.toggle_launcher();
    // Spotlight
    d.toggle_spotlight();
    typed(&mut d, &mut c, "abcdef");
    let card = d.spotlight_rect();
    let x = card.x + 58.0 + c.text_width("abc", 22.0, false);
    press(&mut d, &mut c, x, card.y + 26.0);
    typed(&mut d, &mut c, "-");
    assert_eq!(d.spotlight.open.as_ref().expect("still open").field.text(), "abc-def");
    d.key_left();
    d.key_delete();
    frames(&mut d, &mut c);
    assert_eq!(d.spotlight.open.as_ref().unwrap().field.text(), "abcdef");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn settings_boxes_take_clicks_and_files_are_chosen_in_the_picker() {
    let (mut d, mut c, dir) = desktop("settings");
    d.default_settings_page = P_KEYBOARD;
    d.open_app(AppKind::Settings);
    // the settings search
    frames(&mut d, &mut c);
    // (above the page, so never scrolled)
    let r = d.srect("search").expect("the search box");
    press(&mut d, &mut c, r.x + 100.0, r.y + 16.0);
    typed(&mut d, &mut c, "abcdef");
    press_after(&mut d, &mut c, r, 34.0, 13.5, "abc");
    typed(&mut d, &mut c, "-");
    assert_eq!(d.set_query, "abc-def");
    d.set_query.clear();
    d.set_search_focus = false;
    // the keyboard page's box for trying things
    let r = control(&mut d, &mut c, "layout test");
    press(&mut d, &mut c, r.x + 30.0, r.y + 16.0);
    typed(&mut d, &mut c, "hello");
    let r = control(&mut d, &mut c, "layout test");
    press_after(&mut d, &mut c, r, 12.0, 14.0, "he");
    typed(&mut d, &mut c, "_");
    d.key_home();
    d.key_delete();
    frames(&mut d, &mut c);
    assert_eq!(d.kb_test, "e_llo");
    // the VPN file
    let conf = dir.join("work vpn.conf");
    std::fs::write(&conf, "[Interface]\n").unwrap();
    stand_in(&mut d, &dir, &conf);
    d.windows.last_mut().unwrap().page = P_NET_VPN;
    d.net.enabled = true;
    d.net.info = Some(Default::default());
    let b = control(&mut d, &mut c, "vpn file:0");
    shot(&c, "settings-vpn-choose.png");
    press(&mut d, &mut c, b.x + b.w / 2.0, b.y + b.h / 2.0);
    answered(&mut d, &mut c);
    assert_eq!(d.net.import_path, conf.display().to_string());
    // a startup command
    let script = dir.join("hello.sh");
    std::fs::write(&script, "#!/bin/sh\n").unwrap();
    stand_in(&mut d, &dir, &script);
    d.open_task_manager(2);
    frames(&mut d, &mut c);
    let b = d.crop_rect_of("startup choose").expect("a button beside the command");
    shot(&c, "task-manager-startup-choose.png");
    press(&mut d, &mut c, b.x + b.w / 2.0, b.y + b.h / 2.0);
    answered(&mut d, &mut c);
    assert_eq!((d.tasks.new_command.as_str(), d.tasks.new_name.as_str()), (script.display().to_string().as_str(), "hello"));
    let f = d.crop_rect_of("startup command").unwrap();
    press_after(&mut d, &mut c, f, 10.0, 13.0, "");
    typed(&mut d, &mut c, "x");
    assert!(d.tasks.new_command.starts_with('x'), "{}", d.tasks.new_command);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_wallpaper_dialog_browses_and_a_note_takes_clicks() {
    let (mut d, mut c, dir) = desktop("wallpaper");
    let picture = dir.join("a picture.png");
    let mut pm = tiny_skia::Pixmap::new(64, 36).unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(30, 90, 160, 255));
    pm.save_png(&picture).unwrap();
    // typed path: the cursor goes where it is pressed
    d.open_add_picker();
    // (the thumbnails of this computer's pictures are not wanted here)
    d.add_ui.as_mut().unwrap().files.clear();
    typed(&mut d, &mut c, "/tmp/abc");
    let b = d.crop_rect_of("add browse").unwrap();
    let screen = d.primary();
    let field = Rect::new(screen.x + (screen.w - (screen.w - 60.0).min(800.0)) / 2.0 + 26.0, b.y, 200.0, b.h);
    press_after(&mut d, &mut c, field, 12.0, 14.0, "/tmp/");
    typed(&mut d, &mut c, "_");
    assert_eq!(d.add_ui.as_ref().unwrap().path, "/tmp/_abc");
    // browsing: the dialog steps aside, and the picture chosen goes on to be cropped
    stand_in(&mut d, &dir, &picture);
    shot(&c, "wallpaper-add-browse.png");
    let b = d.crop_rect_of("add browse").unwrap();
    press(&mut d, &mut c, b.x + b.w / 2.0, b.y + b.h / 2.0);
    answered(&mut d, &mut c);
    assert!(d.add_ui.is_none() && d.crop_ui.is_some(), "{:?}", d.add_ui.as_ref().and_then(|a| a.msg.clone()));
    d.crop_ui = None;
    // a note window
    d.open_app(AppKind::Notes);
    frames(&mut d, &mut c);
    typed(&mut d, &mut c, "first line");
    d.key_enter();
    typed(&mut d, &mut c, "second line");
    let w = d.windows.last().unwrap();
    let (rect, text) = (w.rect, w.text.clone());
    assert_eq!(text, "first line\nsecond line");
    // press after "fir" on the first line, whose baseline is 42 down the window's content
    let content = content_rect(rect);
    let x = content.x + 20.0 + 14.0 + c.text_width("fir", 16.0, false);
    press(&mut d, &mut c, x, content.y + 42.0 - 5.0);
    assert_eq!(d.windows.last().unwrap().caret, 3);
    typed(&mut d, &mut c, "_");
    assert_eq!(d.windows.last().unwrap().text, "fir_st line\nsecond line");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn passwords_take_clicks_on_the_lock_screen() {
    let (mut d, mut c, dir) = desktop("lock");
    d.lock.auth = std::sync::Arc::new(glass_auth::pam::FixedPassword("sesame".into()));
    d.lock_now();
    if !d.locked {
        return; // nobody to check a password for on this computer
    }
    for _ in 0..40 {
        d.frame(40.0, &mut c);
    }
    typed(&mut d, &mut c, "sexame");
    d.key_left();
    d.key_left();
    d.key_left();
    d.key_backspace();
    typed(&mut d, &mut c, "s");
    assert_eq!(d.lock.typed_len(), 6);
    d.key_enter();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while d.locked && std::time::Instant::now() < end {
        d.frame(40.0, &mut c);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!d.locked, "the corrected password unlocks");
    let _ = std::fs::remove_dir_all(dir);
}
