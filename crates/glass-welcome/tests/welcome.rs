//! Welcome with stand-ins for nmcli and pacman and a temporary home: nothing of this computer changes.
use glass_app::{Button, Program};
use glass_ui::Canvas;
use glass_ui::edit::{Key, Mods};
use glass_welcome::{App, Page, make_folders, valid_repo};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

#[test]
fn a_new_computer_is_set_up_step_by_step() {
    let d = std::env::temp_dir().join(format!("nacre-welcome-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let (home, bin) = (d.join("home"), d.join("bin"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    let script = |name: &str, body: &str| {
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    };
    let log = d.join("ran");
    script("nmcli", &format!("shift 2; echo \"$*\" >> '{0}'; case \"$*\" in *list*) echo 'no:Home:80:WPA2';; *general) echo disconnected;; --ask*) read p; echo \"$p\" > '{0}.pw';; esac", log.display()));
    // SAFETY: the one test of this program
    unsafe {
        std::env::set_var("GLASS_NMCLI_DIR", &bin);
        std::env::set_var("GLASS_CONFIG_DIR", d.join("config"));
    }
    let mut a = App::new(home.clone(), d.join("no-sys"));
    let mut c = Canvas::new(820, 620);
    let click = |a: &mut App, c: &mut Canvas, r: glass_ui::Rect| {
        a.press(Button::Left, r.x + r.w / 2.0, r.y + r.h / 2.0, Mods::default());
        a.render(c);
    };
    a.render(&mut c);
    let r = a.control("next").unwrap();
    click(&mut a, &mut c, r);
    assert_eq!(a.page, Page::Wifi);
    let end = Instant::now() + Duration::from_secs(10);
    while a.wifi.networks.is_empty() {
        a.tick();
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    a.render(&mut c);
    let r = a.wifi.control("net:Home").unwrap();
    click(&mut a, &mut c, r);
    for ch in "s3cret".chars() {
        a.key(Key::Char(ch), Mods::default());
    }
    a.key(Key::Enter, Mods::default());
    while a.wifi.busy {
        a.tick();
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(std::fs::read_to_string(d.join("ran.pw")).unwrap().trim(), "s3cret");
    assert!(!std::fs::read_to_string(&log).unwrap().contains("s3cret"), "no password on a command line");
    // graphics: multilib first, then the driver and tools
    a.press_on("next");
    a.press_on("kind:1");
    assert_eq!(a.system_steps(), ["multilib", "graphics:nvidia", "tools"]);
    a.render(&mut c);
    a.press_on("next");
    a.press_on("next");
    assert!(a.page == Page::Extras && home.join("Projects").is_dir() && home.join("Pictures/Screenshots").is_dir());
    assert!(std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap().contains("XDG_DOWNLOAD_DIR=\"$HOME/Downloads\""));
    assert_eq!(make_folders(&home, &[true; 8]).unwrap(), 1, "only the missing one");
    a.press_on("github");
    assert!(a.term.is_none() && a.message.contains("address"));
    assert!(valid_repo("https://github.com/a/b.git") && valid_repo("git@github.com:a/b.git") && !valid_repo("https://tok@github.com/a") && !valid_repo("--upload-pack=x") && !valid_repo("https://a b"));
    a.press_on("next");
    a.press_on("finish");
    assert!(d.join("config/welcome-done").is_file());
    for page in glass_welcome::PAGES {
        a.page = page;
        let mut c = Canvas::new(820, 620);
        c.start_audit();
        a.render(&mut c);
        assert!(c.text_faults().is_empty(), "{page:?}: {:?}", c.text_faults());
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            c.save_png(&std::path::Path::new(&shots).join(format!("welcome-{page:?}.png"))).unwrap();
        }
    }
    // the system script knows its steps only
    let conf = d.join("pacman.conf");
    std::fs::write(&conf, "[core]\nInclude = x\n#[multilib]\n#Include = /etc/pacman.d/mirrorlist\n").unwrap();
    let pacman = script("pacman", &format!("echo \"$*\" > '{}.pac'", log.display()));
    let system = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/nacre-welcome-system");
    let run = |args: &[&str]| std::process::Command::new("bash").arg(&system).args(args).env("NACRE_PACMAN", &pacman).env("NACRE_PACMAN_CONF", &conf).output().unwrap().status.success();
    assert!(run(&["multilib", "graphics:amd", "tools"]));
    assert!(std::fs::read_to_string(&conf).unwrap().contains("\n[multilib]\nInclude = "));
    let asked = std::fs::read_to_string(d.join("ran.pac")).unwrap();
    assert!(asked.contains("-Syu --needed") && asked.contains("lib32-vulkan-radeon") && asked.contains("base-devel"));
    assert!(!run(&["tools", "evil-package"]) && !run(&["graphics:$(id)"]) && !run(&[]));
    let _ = std::fs::remove_dir_all(d);
}
