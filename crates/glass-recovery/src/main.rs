//! glass-recovery: Nacre's recovery screens. It lives in the start-up image; holding Esc while the computer starts
//! brings it up.
//!   glass-recovery --held            exit 0 if Esc is held (or the start options ask for recovery), else 1
//!   glass-recovery                   show the recovery screens; exits 0 to carry on starting
//!   glass-recovery --theme DIR       write the pictures of the loading screen theme
mod app;
mod display;
mod input;
mod system;
mod theme;

use app::{App, Outcome};
use glass_ui::Canvas;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn cmdline() -> String {
    std::fs::read_to_string("/proc/cmdline").unwrap_or_default()
}
/// `nacre.recovery` (or `nacre.recovery=1`) in the start options, as the boot menu's recovery entry does.
fn asked(cmdline: &str) -> bool {
    cmdline.split_whitespace().any(|w| w == "nacre.recovery" || w == "nacre.recovery=1")
}
fn held() -> bool {
    if asked(&cmdline()) {
        return true;
    }
    let mut input = input::Input::new("");
    input.set_grab(false);
    // Keyboards on USB turn up after everything else, even on computers that also have another kind. Look until no new
    // device has appeared for a moment.
    let start = Instant::now();
    let (mut count, mut since) = (input.count(), Instant::now());
    loop {
        if input.escape_held(Duration::from_millis(40)) {
            return true;
        }
        input.scan();
        if input.count() != count {
            (count, since) = (input.count(), Instant::now());
        }
        let no_keyboard_yet = !input.has_keyboard() && start.elapsed() < Duration::from_millis(700);
        if (!no_keyboard_yet && since.elapsed() >= Duration::from_millis(250)) || start.elapsed() >= Duration::from_millis(1300) {
            return false;
        }
    }
}

/// An Arch shell inside the installed system (or the start-up image's own shell when there is none), on the console.
fn terminal(system: &mut system::System) {
    use std::os::unix::process::CommandExt;
    let root = system.open();
    let Ok(tty) = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty1").or_else(|_| std::fs::OpenOptions::new().read(true).write(true).open("/dev/console")) else { return };
    let mut say = tty.try_clone().ok();
    if let Some(t) = say.as_mut() {
        use std::io::Write;
        let _ = write!(t, "\x1b[2J\x1b[H\r\n  Nacre recovery terminal\r\n\r\n");
        let _ = match &root {
            Ok(_) => write!(t, "  You are inside the installed system, as its administrator.\r\n  pacman, journalctl -b -1, mkinitcpio -P and grub-mkconfig work as usual.\r\n  Type  exit  to return to the recovery screens.\r\n\r\n"),
            Err(e) => write!(t, "  {e}\r\n  This is the small shell of the start-up image. Type  exit  to return.\r\n\r\n"),
        };
    }
    let mut cmd = match &root {
        Ok(r) => {
            let mut c = std::process::Command::new("chroot");
            c.arg(r).args(["/bin/bash", "-l"]);
            c
        }
        Err(_) => std::process::Command::new("sh"),
    };
    cmd.env("HOME", "/root").env("TERM", "linux").env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/bin:/usr/sbin:/bin:/sbin");
    if let (Ok(i), Ok(o), Ok(e)) = (tty.try_clone(), tty.try_clone(), tty.try_clone()) {
        cmd.stdin(i).stdout(o).stderr(e);
    }
    // SAFETY: only async-signal-safe calls between fork and exec
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY, 1);
            libc::tcflush(0, libc::TCIFLUSH);
            Ok(())
        });
    }
    if let Err(e) = cmd.status() {
        eprintln!("glass-recovery: terminal: {e}");
    }
    system.unmount();
}

/// Switch the console between pictures and text, so that nothing is written over the screens.
fn console_graphics(on: bool) {
    use std::os::fd::AsRawFd;
    if let Ok(tty) = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty0") {
        // SAFETY: KDSETMODE (0x4B3A) takes the mode by value: 1 graphics, 0 text
        unsafe { libc::ioctl(tty.as_raw_fd(), 0x4B3A as _, libc::c_int::from(on)) };
    }
}

fn screens() -> Result<Outcome, String> {
    let mut display = display::Display::open()?;
    let vconsole = std::fs::read_to_string("/etc/vconsole.conf").unwrap_or_default();
    let mut input = input::Input::new(&vconsole);
    let mut app = App::new(glass_installer::disks::list);
    app.layout = input::layout_of(&vconsole).0;
    let system = Arc::new(Mutex::new(system::System::new(cmdline())));
    let mut canvases: Vec<Canvas> = display.screens.iter().map(|s| Canvas::new(s.size.0, s.size.1)).collect();
    let size = display.screens[0].size;
    let mut pointer = (size.0 as f32 / 2.0, size.1 as f32 / 2.0);
    let mut waiting: Option<Receiver<Result<app::Answer, String>>> = None;
    console_graphics(true);
    let (mut dirty, mut first, mut drawn) = (true, true, Instant::now());
    let outcome = loop {
        if dirty || (app.animating() && drawn.elapsed() > Duration::from_millis(30)) {
            for (i, c) in canvases.iter_mut().enumerate() {
                // the pointer lives on the first screen; the others mirror the rest
                let keep = app.pointer;
                if i > 0 {
                    app.pointer = None;
                }
                app.render(c);
                app.pointer = keep;
                display.show(i, c.pm.data(), first)?;
            }
            // clicks are measured on the first screen
            if canvases.len() > 1 {
                let keep = app.pointer;
                app.render(&mut canvases[0]);
                app.pointer = keep;
            }
            (dirty, first, drawn) = (false, false, Instant::now());
        }
        for e in input.read(if app.animating() { 15 } else { 100 }) {
            dirty = true;
            match e {
                input::Event::Key(k, text) => app.key(k, &text),
                input::Event::Move(dx, dy) => {
                    pointer = ((pointer.0 + dx).clamp(0.0, size.0 as f32 - 1.0), (pointer.1 + dy).clamp(0.0, size.1 as f32 - 1.0));
                    app.pointer = Some(pointer);
                }
                input::Event::Place(x, y) => {
                    pointer = (x.map_or(pointer.0, |f| f * (size.0 as f32 - 1.0)), y.map_or(pointer.1, |f| f * (size.1 as f32 - 1.0)));
                    app.pointer = Some(pointer);
                }
                input::Event::Click => {
                    app.pointer = Some(pointer);
                    app.click(pointer.0, pointer.1);
                }
            }
        }
        dirty |= app.tick();
        if let Some(job) = app.take_job() {
            let (tx, rx) = channel();
            let system = system.clone();
            std::thread::spawn(move || {
                let r = system.lock().map_err(|_| "internal error".to_string()).and_then(|mut s| s.run(job));
                let _ = tx.send(r);
            });
            waiting = Some(rx);
        }
        if let Some(r) = waiting.as_ref().and_then(|rx| rx.try_recv().ok()) {
            waiting = None;
            app.finished(r);
            dirty = true;
        }
        match app.outcome.take() {
            Some(Outcome::Terminal) => {
                input.set_grab(false);
                console_graphics(false);
                display.release();
                if let Ok(mut s) = system.lock() {
                    terminal(&mut s);
                }
                display.take();
                console_graphics(true);
                input.set_grab(true);
                (dirty, first) = (true, true);
            }
            Some(o) => break o,
            None => {}
        }
    };
    if let Ok(mut s) = system.lock() {
        s.close();
    }
    // the mark and its bar stay on screen until the system takes over
    for (i, c) in canvases.iter_mut().enumerate() {
        let k = (c.height() as f32 / 800.0).clamp(0.5, 3.0);
        c.set_scale(1.0);
        c.clear();
        let (w, h) = (c.width() as f32, c.height() as f32);
        c.fill_rrect(glass_ui::Rect::new(0.0, 0.0, w, h), 0.0, [0, 0, 0, 255]);
        c.set_scale(k);
        let (lw, lh) = c.logical_size();
        app::loading(c, lw, lh, if outcome == Outcome::Continue { 0.35 } else { 1.0 }, "");
        display.show(i, c.pm.data(), false)?;
    }
    console_graphics(false);
    Ok(outcome)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--help" | "-h") => println!("{}", include_str!("main.rs").lines().take_while(|l| l.starts_with("//!")).map(|l| l.trim_start_matches("//!").trim_start_matches(' ')).collect::<Vec<_>>().join("\n")),
        Some("--held") => std::process::exit(i32::from(!held())),
        Some("--theme") => {
            let dir = args.get(1).cloned().unwrap_or_else(|| ".".into());
            if let Err(e) = theme::write(std::path::Path::new(&dir)) {
                eprintln!("glass-recovery: {e}");
                std::process::exit(1);
            }
        }
        Some(other) => {
            eprintln!("glass-recovery: unknown option {other}");
            std::process::exit(2);
        }
        None => match screens() {
            Ok(Outcome::Restart) => power(libc::RB_AUTOBOOT),
            Ok(Outcome::Shutdown) => power(libc::RB_POWER_OFF),
            Ok(_) => {}
            Err(e) => {
                console_graphics(false);
                eprintln!("glass-recovery: {e}");
                // the start-up script offers its text menu instead
                std::process::exit(3);
            }
        },
    }
}

/// Restart or switch off from the start-up image: the disks are already closed, so the kernel can be asked directly.
fn power(how: libc::c_int) {
    // SAFETY: sync and reboot take no pointers
    unsafe {
        libc::sync();
        libc::reboot(how);
    }
    eprintln!("glass-recovery: the computer would not restart");
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_boot_menu_can_ask_for_recovery() {
        assert!(super::asked("root=x quiet nacre.recovery") && super::asked("nacre.recovery=1"));
        assert!(!super::asked("root=x nacre.recovery=0") && !super::asked("quiet"));
    }
}
