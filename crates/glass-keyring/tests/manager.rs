//! The Passwords and Keys window against the real keyring service, on a private bus and in a temporary folder.
use glass_app::{Button, Program};
use glass_keyring::client::Client;
use glass_keyring::gui::{App, Mode};
use glass_ui::edit::Mods;
use glass_ui::Canvas;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Ends the private bus however the test ends.
struct Bus(std::process::Child);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_window_lists_shows_and_forgets_passwords_and_sets_a_keyring_password() {
    let Ok(mut bus) = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address=1"]).stdout(Stdio::piped()).spawn() else {
        eprintln!("[SKIP] dbus-daemon is not installed");
        return;
    };
    let mut address = String::new();
    BufReader::new(bus.stdout.take().unwrap()).read_line(&mut address).unwrap();
    let _bus = Bus(bus);
    let dir = std::env::temp_dir().join(format!("nacre-keyring-gui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // SAFETY: the one test of this program
    unsafe {
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address.trim());
        std::env::set_var("GLASS_KEYRING_DIR", &dir);
        std::env::set_var("GLASS_CONFIG_DIR", dir.join("config"));
    }
    eprintln!("bus at {address}");
    let service_dir = dir.clone();
    std::thread::spawn(move || {
        let _ = glass_keyring::service::run(&service_dir);
    });
    let end = Instant::now() + Duration::from_secs(10);
    let client = loop {
        if let Ok(c) = Client::connect() {
            break c;
        }
        assert!(Instant::now() < end, "the keyring never came up");
        std::thread::sleep(Duration::from_millis(50));
    };
    eprintln!("connected");
    client.add("Mail", "ada@example.org", "mail-pass").unwrap();
    client.add("Wi-Fi Home", "home", "wifi-pass").unwrap();

    eprintln!("added");
    let mut app = App::new(Mode::Manage);
    let mut c = Canvas::new(780, 640);
    app.render(&mut c);
    assert_eq!(app.items.len(), 2);
    assert!(!app.status.locked && !app.status.has_password);
    if let Ok(shots) = std::env::var("GLASS_SHOTS") {
        c.pm.save_png(std::path::Path::new(&shots).join("keyring-list.png")).ok();
    }
    let click = |app: &mut App, c: &mut Canvas, name: &str| {
        let r = app.control(name).unwrap_or_else(|| panic!("{name} is not on the window"));
        app.press(Button::Left, r.x + r.w / 2.0, r.y + r.h / 2.0, Mods::default());
        app.render(c);
    };
    let id = app.items.iter().find(|e| e.label == "Mail").unwrap().id;
    click(&mut app, &mut c, &format!("row:{id}"));
    assert_eq!(app.selected, Some(id));
    click(&mut app, &mut c, "show");
    if let Ok(shots) = std::env::var("GLASS_SHOTS") {
        c.pm.save_png(std::path::Path::new(&shots).join("keyring-shown.png")).ok();
    }
    assert_eq!(client.reveal(id).unwrap(), "mail-pass");
    // forgetting asks twice
    click(&mut app, &mut c, "forget");
    assert_eq!(app.items.len(), 2, "one click only asks");
    click(&mut app, &mut c, "forget");
    assert_eq!(app.items.len(), 1);
    assert_eq!(client.list().unwrap().len(), 1);
    // a password for the keyring
    click(&mut app, &mut c, "password");
    click(&mut app, &mut c, "focus:pass1");
    app.type_into_focus("open sesame");
    click(&mut app, &mut c, "focus:pass2");
    app.type_into_focus("open sesame");
    if let Ok(shots) = std::env::var("GLASS_SHOTS") {
        c.pm.save_png(std::path::Path::new(&shots).join("keyring-password.png")).ok();
    }
    click(&mut app, &mut c, "form-save");
    assert!(app.status.has_password && !app.status.locked);
    click(&mut app, &mut c, "lock");
    assert!(app.status.locked, "locked until the password is given");
    assert_eq!(client.list().unwrap().len(), 0, "a locked keyring says nothing about what it holds");
    if let Ok(shots) = std::env::var("GLASS_SHOTS") {
        c.pm.save_png(std::path::Path::new(&shots).join("keyring-locked.png")).ok();
    }
    click(&mut app, &mut c, "focus:unlock");
    app.type_into_focus("wrong");
    click(&mut app, &mut c, "unlock");
    assert!(app.status.locked, "a wrong password does not open it");
    click(&mut app, &mut c, "focus:unlock");
    app.type_into_focus("open sesame");
    click(&mut app, &mut c, "unlock");
    app.render(&mut c);
    assert!(!app.status.locked && app.items.len() == 1 && app.items[0].label == "Wi-Fi Home", "{:?} {:?}", app.status, app.items);
    let _ = std::fs::remove_dir_all(&dir);
}
