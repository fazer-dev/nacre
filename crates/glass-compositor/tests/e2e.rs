//! End-to-end: a real compositor (in this process, headless) and real external Wayland client processes.
use glass_compositor::Compositor;
use glass_shell::desktop::{close_rect, grip_rect, AppKind, ext_pad, title_h};
use glass_ui::Settings;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const DT: f32 = 1000.0 / 60.0;

struct Client {
    child: Child,
    rx: Receiver<String>,
    lines: Vec<String>,
}
impl Client {
    fn spawn(mut cmd: Command, socket: &str) -> Client {
        cmd.env("WAYLAND_DISPLAY", socket).env("GLASS_SOUNDS", "off").env_remove("DISPLAY").stdout(Stdio::piped()).stderr(Stdio::inherit());
        let mut child = cmd.spawn().expect("spawn client");
        let out = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        Client { child, rx, lines: vec![] }
    }
    fn drain(&mut self) {
        while let Ok(l) = self.rx.try_recv() {
            self.lines.push(l);
        }
    }
    fn has(&mut self, pat: &str) -> bool {
        self.drain();
        self.lines.iter().any(|l| l.contains(pat))
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Run the compositor loop until `cond` holds (or time out).
fn run_until(c: &mut Compositor, timeout_s: u64, mut cond: impl FnMut(&mut Compositor) -> bool) -> bool {
    c.invalidate();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(timeout_s) {
        c.pump();
        c.render_frame(DT);
        if cond(c) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    false
}
fn frames(c: &mut Compositor, n: usize) {
    c.invalidate(); // tests also poke `desktop` directly
    for _ in 0..n {
        c.pump();
        c.render_frame(DT);
        std::thread::sleep(Duration::from_millis(3));
    }
}
fn setup(tag: &str) -> Compositor {
    let dir = std::env::temp_dir().join(format!("glass-e2e-cfg-{}-{tag}", std::process::id()));
    unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
    // the session writes helpers into its data folder: never the real one
    unsafe { std::env::set_var("GLASS_DATA_DIR", dir.join("data")) };
    unsafe { std::env::set_var("GLASS_CACHE_DIR", dir.join("cache")) };
    unsafe { std::env::set_var("GLASS_SERVICES", "fake") };
    unsafe { std::env::set_var("GLASS_NO_WIDGETS", "1") };
    let mut s = Settings::default();
    s.reduced_motion = true; // deterministic: windows appear instantly
    Compositor::new(1280, 800, s, Some(&format!("glass-e2e-{}-{tag}", std::process::id()))).expect("compositor")
}
fn px(c: &Compositor, x: i32, y: i32) -> [u8; 4] {
    let i = ((y as u32 * c.canvas.pm.width() + x as u32) * 4) as usize;
    c.canvas.pm.data()[i..i + 4].try_into().unwrap()
}
fn save(c: &Compositor, name: &str) {
    if let Ok(dir) = std::env::var("GLASS_E2E_OUT") {
        std::fs::create_dir_all(&dir).ok();
        c.canvas.save_png(&std::path::Path::new(&dir).join(name)).unwrap();
    }
}
fn log_line(s: &str) {
    println!("{s}");
    if let Ok(dir) = std::env::var("GLASS_E2E_OUT") {
        use std::io::Write;
        std::fs::create_dir_all(&dir).ok();
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(std::path::Path::new(&dir).join("e2e.log")).unwrap();
        let _ = writeln!(f, "{s}");
    }
}
fn ext_rect(c: &Compositor) -> glass_ui::Rect {
    c.desktop.windows.iter().rev().find(|w| matches!(w.app, AppKind::External(_)) && !w.closing).unwrap().rect
}

#[test]
fn external_client_end_to_end() {
    let mut c = setup("tc");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cl = Client::spawn(Command::new(bin), &c.socket_name);

    // 1. window appears with the client's title and pixels
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "client window never received a buffer; log={:?} client={:?}", c.state.log, cl.lines);
    let title = c.desktop.externals.values().next().unwrap().title.clone();
    assert_eq!(title, "External Test Client");
    log_line(&format!("[PASS] client connected, window mapped with title '{title}'"));
    frames(&mut c, 6);
    let r = ext_rect(&c);
    let (ox, oy) = (r.x as i32 + ext_pad() as i32, r.y as i32 + title_h() as i32);
    assert_eq!(px(&c, ox + 100, oy + 100), [220, 40, 40, 255], "left half should be the client's red");
    assert_eq!(px(&c, ox + 220, oy + 100), [40, 80, 220, 255], "right half should be the client's blue");
    assert_eq!(px(&c, ox + 5, oy + 5), [40, 220, 80, 255], "top-left square should be green");
    log_line("[PASS] client pixels composited on screen exactly (red / blue / green sampled from the framebuffer)");
    assert!(run_until(&mut c, 5, |c| c.desktop.externals.values().all(|e| e.opaque)), "a picture with no see-through pixel is known to be solid");
    assert!(cl.has("CONFIGURE 0 0") && cl.has("DRAWN 300 200"), "client lines: {:?}", cl.lines);
    let r0 = ext_rect(&c);
    assert_eq!((r0.w as i32, r0.h as i32), (300 + 2 * ext_pad() as i32, 200 + title_h() as i32 + ext_pad() as i32), "the window takes the size of the client's first frame");
    log_line("[PASS] the client chose its own size (300x200) and the window followed its first frame");

    // 2. pointer: surface-local coordinates, enter/motion/button
    c.pointer_move((ox + 100) as f32, (oy + 60) as f32);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER 100.0 60.0")), "lines: {:?}", cl.lines);
    c.pointer_move((ox + 120) as f32, (oy + 70) as f32);
    frames(&mut c, 3);
    c.pointer_button(true);
    frames(&mut c, 3);
    c.pointer_button(false);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER 120.0 70.0") && cl.has("BUTTON 272 pressed at 120.0 70.0") && cl.has("BUTTON 272 released at 120.0 70.0")), "lines: {:?}", cl.lines);
    log_line("[PASS] pointer enter/motion/button delivered with exact surface-local coordinates (100,60) (120,70), BTN_LEFT=272");

    // 3. keyboard goes to the focused client
    assert!(c.keyboard_goes_to_client());
    c.key(30, true);
    c.key(30, false);
    assert!(run_until(&mut c, 5, |_| cl.has("KB_ENTER") && cl.has("KEY 30 pressed") && cl.has("KEY 30 released")), "lines: {:?}", cl.lines);
    log_line("[PASS] keyboard focus entered the client and key 30 (KEY_A) press/release arrived");
    save(&c, "20-external-client.png");

    // 4. resizing the window reconfigures the client, which redraws at the new size
    let g = grip_rect(ext_rect(&c));
    let (gx, gy) = (g.x + g.w / 2.0, g.y + g.h / 2.0);
    c.pointer_move(gx, gy);
    frames(&mut c, 2);
    c.pointer_button(true);
    frames(&mut c, 2);
    for i in 1..=6 {
        c.pointer_move(gx + 10.0 * i as f32, gy + 40.0 / 6.0 * i as f32);
        frames(&mut c, 2);
    }
    c.pointer_button(false);
    frames(&mut c, 2);
    assert!(run_until(&mut c, 8, |_| cl.has("CONFIGURE 360 240") && cl.has("DRAWN 360 240")), "lines: {:?} log: {:?}", cl.lines, c.state.log);
    let pm = c.desktop.externals.values().next().unwrap().pm.as_ref().unwrap();
    assert_eq!((pm.width(), pm.height()), (360, 240));
    log_line("[PASS] dragging the resize grip configured the client to 360x240 and it redrew at that size");
    save(&c, "21-external-client-resized.png");

    // 5. a native app takes keyboard focus away from the client
    c.desktop.open_app(AppKind::Notes);
    frames(&mut c, 4);
    assert!(!c.keyboard_goes_to_client());
    assert!(run_until(&mut c, 5, |_| cl.has("KB_LEAVE")), "lines: {:?}", cl.lines);
    log_line("[PASS] opening a native app moved keyboard focus off the client (KB_LEAVE)");
    save(&c, "22-external-and-native-windows.png");

    // 6. closing the external window asks the client to close; it exits and the window goes away
    let top_ext = c.desktop.windows.iter().position(|w| matches!(w.app, AppKind::External(_))).unwrap();
    let w = c.desktop.windows.remove(top_ext);
    c.desktop.windows.push(w); // raise to top, as a click on its title would
    frames(&mut c, 2);
    let cr = close_rect(ext_rect(&c));
    c.pointer_move(cr.x + 12.0, cr.y + 12.0);
    frames(&mut c, 2);
    c.pointer_button(true);
    frames(&mut c, 2);
    c.pointer_button(false);
    assert!(run_until(&mut c, 8, |_| cl.has("CLOSE") && cl.has("EXIT")), "lines: {:?} log: {:?}", cl.lines, c.state.log);
    assert!(run_until(&mut c, 8, |c| !c.desktop.windows.iter().any(|w| matches!(w.app, AppKind::External(_)))), "external window should be removed after the client exits");
    log_line("[PASS] close button sent xdg close, client exited, window removed");
    for l in &c.state.log {
        log_line(&format!("[compositor log] {l}"));
    }
}

#[test]
fn third_party_wev_receives_input() {
    let Ok(wev) = which("wev") else {
        log_line("[SKIP] wev not installed");
        return;
    };
    let mut c = setup("wev");
    // wev's stdout is block-buffered when piped; stdbuf makes it line-buffered
    let mut cmd = Command::new("stdbuf");
    cmd.args(["-oL", &wev]);
    let mut cl = Client::spawn(cmd, &c.socket_name);
    let ok = run_until(&mut c, 20, |c| !c.desktop.externals.is_empty());
    if !ok {
        cl.drain();
        let status = cl.child.try_wait();
        panic!("wev never created a window; compositor log={:?} wev stdout={:?} wev exit status={:?}", c.state.log, cl.lines, status);
    }
    log_line("[PASS] third-party client 'wev' connected and created a toplevel window");
    // wev draws a blank window (it does not need a buffer to receive events); wait for keyboard focus
    frames(&mut c, 10);
    assert!(c.keyboard_goes_to_client());
    c.key(30, true);
    c.key(30, false);
    assert!(run_until(&mut c, 8, |_| cl.has("key:") ), "wev output: {:?} log={:?}", cl.lines, c.state.log);
    log_line(&format!("[PASS] wev printed key events from our injected KEY_A: {:?}", cl.lines.iter().filter(|l| l.contains("key:")).take(2).collect::<Vec<_>>()));
    if let Some(r) = c.desktop.windows.iter().find(|w| matches!(w.app, AppKind::External(_))).map(|w| w.rect) {
        c.pointer_move(r.x + 60.0, r.y + title_h() + 40.0);
        frames(&mut c, 3);
        c.pointer_move(r.x + 70.0, r.y + title_h() + 50.0);
        frames(&mut c, 3);
        assert!(run_until(&mut c, 8, |_| cl.has("pointer") || cl.has("motion")), "wev output: {:?}", cl.lines);
        log_line("[PASS] wev reported pointer events from our injected motion");
    }
    save(&c, "23-wev-third-party.png");
}

#[test]
fn real_terminal_kitty_accepts_typing() {
    let Ok(kitty) = which("kitty") else {
        log_line("[SKIP] kitty not installed");
        return;
    };
    let mut c = setup("kitty");
    let mut cmd = Command::new(kitty);
    cmd.args(["--config", "NONE", "-o", "linux_display_server=wayland", "sh", "-c", "cd /tmp && PS1='glass$ ' exec sh"])
        .env("LIBGL_ALWAYS_SOFTWARE", "1")
        .env("GALLIUM_DRIVER", "llvmpipe");
    let cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 40, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "kitty window never mapped; log={:?}", c.state.log);
    log_line("[PASS] real application 'kitty' (GPU terminal, software-rendered) mapped a window via wl_shm");
    // let the shell start and draw its prompt, then snapshot the client buffer
    frames(&mut c, 120);
    let snap = |c: &Compositor| c.desktop.externals.values().next().unwrap().pm.as_ref().unwrap().pixmap().unwrap().data().to_vec();
    let before = snap(&c);
    // type: echo hi <Enter>  (evdev: e=18 c=46 h=35 o=24 space=57 i=23 enter=28)
    assert!(c.keyboard_goes_to_client());
    for k in [18, 46, 35, 24, 57, 35, 23, 28] {
        c.key(k, true);
        frames(&mut c, 2);
        c.key(k, false);
        frames(&mut c, 2);
    }
    frames(&mut c, 120);
    let after = snap(&c);
    let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    assert!(changed > 600, "kitty's window content should change after typing; changed bytes = {changed}");
    log_line(&format!("[PASS] typing 'echo hi' + Enter reached kitty and its rendered output changed ({changed} bytes differ)"));
    let title = c.desktop.externals.values().next().unwrap().title.clone();
    log_line(&format!("[INFO] kitty window title as reported over xdg_toplevel: '{title}'"));
    save(&c, "24-kitty-terminal.png");
    drop(cl);
}

#[test]
fn idle_frames_are_skipped_but_input_wakes_the_renderer() {
    let mut c = setup("idle");
    frames(&mut c, 5);
    for _ in 0..30 {
        c.render_frame(DT);
    } // settle any animation
    let drawn = c.frames_drawn;
    for _ in 0..200 {
        c.pump();
        c.render_frame(DT);
    }
    assert_eq!(c.frames_drawn, drawn, "no input and no animation => no frames drawn");
    log_line("[PASS] 200 idle frames drew nothing (CPU stays free when the desktop is at rest)");
    c.pointer_move(300.0, 300.0);
    c.render_frame(DT);
    assert_eq!(c.frames_drawn, drawn + 1, "one pointer move should draw exactly one frame (drawn before = {drawn})");
    c.pointer_move(300.0, 300.0); // same position: not an event
    c.render_frame(DT);
    c.render_frame(DT);
    assert!(c.frames_drawn <= drawn + 2);
    c.desktop.toggle_launcher();
    c.invalidate();
    let before = c.frames_drawn;
    for _ in 0..5 {
        c.render_frame(DT);
    }
    // reduced motion is on in this fixture, so the launcher snaps open: one frame, then idle again
    assert_eq!(c.frames_drawn, before + 1);
    assert!(c.desktop.launcher_open);
    log_line("[PASS] pointer motion and shell changes wake the renderer; repeated identical positions do not; it returns to idle");
}

#[test]
fn files_package_from_the_dock_end_to_end() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bindir = root.join("target/release");
    if !bindir.join("glass-files").exists() {
        let ok = Command::new("cargo").args(["build", "--release", "-p", "glass-files"]).current_dir(&root).status().map(|s| s.success()).unwrap_or(false);
        assert!(ok, "could not build glass-files");
    }
    let home = std::env::temp_dir().join(format!("glass-e2e-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    for d in ["Documents", "Music", "Pictures"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    std::fs::write(home.join("Documents/notes.txt"), "x").unwrap();
    unsafe {
        std::env::set_var("GLASS_FILES_HOME", &home);
        std::env::set_var("GLASS_BINDIR", &bindir);
        std::env::set_var("GLASS_APPS_DIRS", root.join("packaging/applications"));
    }
    let mut c = setup("files");
    c.desktop.refresh_installed();
    let slots = c.desktop.dock_slots();
    let pin = slots.iter().position(|s| matches!(s, glass_shell::desktop::DockSlot::Pinned(_))).expect("Files must be pinned in the dock once installed");
    log_line("[PASS] the installed Files package appears pinned in the dock (from its desktop entry)");
    let see_through = |c: &Compositor| c.desktop.externals.values().all(|e| !e.opaque);
    frames(&mut c, 3);
    // click the pinned icon: the app is started as a separate process and its window maps
    let r = c.desktop.dock_item(pin);
    c.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
    frames(&mut c, 2);
    c.pointer_button(true);
    frames(&mut c, 2);
    c.pointer_button(false);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.app_id == "glass-files")), "Files never mapped; log={:?}", c.state.log);
    let title = c.desktop.externals.values().next().unwrap().title.clone();
    assert!(title.starts_with("Files — glass-e2e-home"), "{title}");
    log_line(&format!("[PASS] clicking the pinned icon started Files as its own process; window title '{title}', app id 'glass-files'"));
    // taskbar toggle: clicking the icon of the front window minimizes it (no second copy is started)...
    let click_pin = |c: &mut Compositor| {
        let r = c.desktop.dock_item(pin);
        c.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        frames(c, 2);
        c.pointer_button(true);
        frames(c, 2);
        c.pointer_button(false);
        frames(c, 30);
    };
    click_pin(&mut c);
    assert_eq!(c.desktop.externals.len(), 1, "a running app is never started twice");
    assert!(c.desktop.windows.iter().any(|w| w.minimized), "the front window's icon minimizes it");
    // ...and clicking again restores it with keyboard focus
    click_pin(&mut c);
    assert!(c.desktop.windows.iter().all(|w| !w.minimized) && c.keyboard_goes_to_client());
    log_line("[PASS] the pinned icon toggles: minimize, then restore (never a second copy), keyboard focus returns");
    assert!(see_through(&c), "Files is a glass window: what is behind it shows");
    // drive it with real key events: Down to Music... then Enter goes in; the title follows the folder
    assert!(c.keyboard_goes_to_client());
    for key in [108u32] {
        c.key(key, true);
        frames(&mut c, 2);
        c.key(key, false);
        frames(&mut c, 2);
    }
    // type "doc" to filter, Enter to open Documents
    for k in [32u32, 24, 46] {
        c.key(k, true);
        frames(&mut c, 2);
        c.key(k, false);
        frames(&mut c, 2);
    }
    c.key(28, true);
    frames(&mut c, 2);
    c.key(28, false);
    assert!(run_until(&mut c, 15, |c| c.desktop.externals.values().next().map(|e| e.title == "Files — Documents").unwrap_or(false)), "title: {:?}", c.desktop.externals.values().next().map(|e| e.title.clone()));
    log_line("[PASS] typing 'doc' + Enter inside Files (real key events through the compositor) opened Documents; the window title followed");
    frames(&mut c, 20);
    save(&c, "41-files-package-in-session.png");
    // minimize: no separate slot, the pinned icon restores it
    let before = c.desktop.dock_slots().len();
    c.desktop.key_minimize_window();
    frames(&mut c, 20);
    assert_eq!(c.desktop.dock_slots().len(), before, "a pinned app's minimized window is restored by its pinned icon");
    assert!(!c.keyboard_goes_to_client());
    let r = c.desktop.dock_item(pin);
    c.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
    frames(&mut c, 2);
    c.pointer_button(true);
    frames(&mut c, 2);
    c.pointer_button(false);
    frames(&mut c, 30);
    assert!(c.keyboard_goes_to_client());
    log_line("[PASS] minimize parks it; the pinned icon restores it and keyboard focus returns");
    // Ctrl+W asks it to close and it exits
    c.desktop.key_close_window();
    assert!(run_until(&mut c, 15, |c| c.desktop.externals.is_empty()), "Files should close; log={:?}", c.state.log);
    log_line("[PASS] Ctrl+W closed Files cleanly");
    let _ = std::fs::remove_dir_all(&home);
    unsafe { std::env::remove_var("GLASS_APPS_DIRS") };
}

#[test]
fn launcher_starts_installed_apps() {
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let fx = std::env::temp_dir().join(format!("glass-apps-fixture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&fx);
    std::fs::create_dir_all(&fx).unwrap();
    let entry = |name: &str, extra: &str, exec: &str| format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n{extra}");
    std::fs::write(fx.join("testclient.desktop"), entry("Glass Test Client", "Comment=fixture\n", &format!("\"{bin}\" %U"))).unwrap();
    std::fs::write(fx.join("hidden.desktop"), entry("Hidden App", "NoDisplay=true\n", "true")).unwrap();
    std::fs::write(fx.join("gnome-only.desktop"), entry("Gnome Only", "OnlyShowIn=GNOME;\n", "true")).unwrap();
    std::fs::write(fx.join("terminal.desktop"), entry("Terminal App", "Terminal=true\n", "true")).unwrap();
    std::fs::write(fx.join("gone.desktop"), entry("Uninstalled", "TryExec=/definitely/not/installed\n", "true")).unwrap();
    unsafe { std::env::set_var("GLASS_APPS_DIRS", &fx) };

    let mut c = setup("launch");
    c.desktop.toggle_launcher();
    frames(&mut c, 8);
    let names: Vec<String> = c.desktop.launcher_entries().into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["Settings", "Notes", "Task Manager", "Clipboard", "Glass Test Client", "Terminal App"], "hidden/unlaunchable entries must be excluded, console apps are listed");
    log_line(&format!("[PASS] launcher lists built-in apps plus installed ones (console apps included), excluding NoDisplay/OnlyShowIn/missing-TryExec entries: {names:?}"));
    for ch in "glass t".chars() {
        c.desktop.key_text(&ch.to_string());
        frames(&mut c, 1);
    }
    let found = c.desktop.launcher_entries();
    assert_eq!(found.len(), 1);
    log_line("[PASS] typing 'glass t' narrows the launcher to the installed app");
    frames(&mut c, 20);
    save(&c, "26-launcher-installed-app.png");
    c.desktop.key_enter();
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "launched app never appeared; log={:?}", c.state.log);
    assert!(!c.desktop.launcher_open);
    assert!(c.state.log.iter().any(|l| l.starts_with("launched")));
    assert_eq!(c.desktop.externals.values().next().unwrap().title, "External Test Client");
    log_line("[PASS] Enter in the launcher started the application, which connected to the compositor and mapped a window");
    // tidy: ask the app to close
    let id = *c.desktop.externals.keys().next().unwrap();
    c.desktop.events.push(glass_shell::desktop::ShellEvent::Close { id });
    assert!(run_until(&mut c, 10, |c| c.desktop.externals.is_empty()), "launched app should close on request");

    // real system applications: scrolling/selection through a long list
    unsafe { std::env::remove_var("GLASS_APPS_DIRS") };
    c.desktop.toggle_launcher();
    c.desktop.toggle_launcher();
    c.desktop.toggle_launcher();
    frames(&mut c, 10);
    let total = c.desktop.launcher_entries().len();
    log_line(&format!("[INFO] real system scan found {total} launcher entries (3 built-in)"));
    assert!(total > 3, "expected installed applications on this machine");
    if total > 15 {
        for _ in 0..4 {
            c.desktop.key_down();
            frames(&mut c, 1);
        }
        assert!(c.desktop.launcher_sel >= 20.min(total - 1) - 5 && c.desktop.launcher_row0 >= 1, "selection should scroll the grid: sel={} row0={}", c.desktop.launcher_sel, c.desktop.launcher_row0);
        log_line(&format!("[PASS] arrow keys move the selection and scroll the grid (sel={}, first visible row={})", c.desktop.launcher_sel, c.desktop.launcher_row0));
    }
    frames(&mut c, 20);
    save(&c, "27-launcher-system-apps.png");
    let _ = std::fs::remove_dir_all(&fx);
}

fn which(name: &str) -> Result<String, ()> {
    std::env::var("PATH").unwrap_or_default().split(':').map(|d| format!("{d}/{name}")).find(|p| std::path::Path::new(p).is_file()).ok_or(())
}


// ---------------------------------------------------------------------------------------------------------------
// Protocol coverage for real apps and games: surface trees, popups, fullscreen, pointer lock, idle inhibit, clipboard.

#[test]
fn subsurfaces_and_popups_are_composited_and_get_input() {
    let mut c = setup("sub");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.args(["--subsurface", "--popup"]);
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && !e.popups.is_empty())), "no popup arrived; client={:?} log={:?}", cl.lines, c.state.log);
    frames(&mut c, 8);
    let r = ext_rect(&c);
    let (ox, oy) = (r.x as i32 + ext_pad() as i32, r.y as i32 + title_h() as i32);
    // the root surface is still red/blue, the subsurface (50x50 magenta at 220,120) sits on top of it
    assert_eq!(px(&c, ox + 20, oy + 150), [220, 40, 40, 255]);
    assert_eq!(px(&c, ox + 245, oy + 145), [200, 0, 200, 255], "subsurface pixels must be composited at their offset");
    log_line("[PASS] a subsurface (magenta, 50x50 at 220,120) is composited into the window at its offset");
    // the popup (orange, 120x80) is anchored at (50,50) of the parent; it may extend past the window
    assert_eq!(px(&c, ox + 50 + 60, oy + 50 + 40), [255, 160, 20, 255], "popup pixels must be drawn at their anchor");
    assert!(cl.has("POPUP_CONFIGURE 50 50 120 80"), "client lines {:?}", cl.lines);
    log_line("[PASS] an xdg_popup is positioned by its positioner (50,50 120x80), configured and drawn over the window");
    save(&c, "popup-and-subsurface.png");
    // pointer focus follows the deepest surface: popup first, then the subsurface, then the root
    c.pointer_move((ox + 50 + 60) as f32, (oy + 50 + 40) as f32);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER 60.0 40.0")), "popup focus; lines {:?}", cl.lines);
    log_line("[PASS] the pointer over the popup is delivered to the popup surface with popup-local coordinates (60,40)");
    c.pointer_move((ox + 220 + 10) as f32, (oy + 120 + 10) as f32);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER 10.0 10.0")), "subsurface focus; lines {:?}", cl.lines);
    log_line("[PASS] the pointer over the subsurface is delivered to the subsurface with its own local coordinates (10,10)");
    c.pointer_move((ox + 20) as f32, (oy + 150) as f32);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER 20.0 150.0")), "root focus; lines {:?}", cl.lines);
    log_line("[PASS] leaving the popup returns pointer focus to the root surface");
}

#[test]
fn fullscreen_request_takes_the_whole_screen_and_uses_the_direct_path() {
    let mut c = setup("fs");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--fullscreen");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.fullscreen_top().is_some() && c.desktop.externals.values().any(|e| e.pm.as_ref().map(|p| p.width() == 1280).unwrap_or(false))), "fullscreen never happened; client={:?} log={:?}", cl.lines, c.state.log);
    frames(&mut c, 6);
    assert!(cl.has("CONFIGURE 1280 800 fullscreen"), "the client must be told it is fullscreen at the output size: {:?}", cl.lines);
    log_line("[PASS] set_fullscreen: the client is configured 1280x800 with the fullscreen state");
    let i = c.desktop.fullscreen_top().unwrap();
    let w = &c.desktop.windows[i];
    assert_eq!((w.rect.x, w.rect.y, w.rect.w, w.rect.h), (0.0, 0.0, 1280.0, 800.0));
    let bar = c.desktop.dock_rect();
    assert!(bar.y >= 800.0 || bar.right() <= 0.0 || bar.x >= 1280.0 || bar.bottom() <= 0.0, "the taskbar must be out of the way: {bar:?}");
    log_line("[PASS] the window covers the output exactly and the taskbar is out of reach");
    // fast path: no composition at all, the client's pixels are what gets presented
    let pm = c.desktop.fullscreen_direct().expect("direct presentation path");
    assert_eq!((pm.width(), pm.height()), (1280, 800));
    let d = pm.data();
    assert_eq!(&d[(100 * 1280 + 300) * 4..(100 * 1280 + 300) * 4 + 4], &[220, 40, 40, 255]);
    assert_eq!(&d[(100 * 1280 + 900) * 4..(100 * 1280 + 900) * 4 + 4], &[40, 80, 220, 255]);
    log_line("[PASS] fullscreen fast path: the screen is presented straight from the client's pixels (no wallpaper/glass/taskbar passes)");
    // notifications must not pop up over a fullscreen game (they wait in the notification centre)
    c.desktop.notify("Update", "should not cover the game");
    frames(&mut c, 3);
    assert!(c.desktop.fullscreen_direct().is_some(), "a notification must not break the direct path");
    assert_eq!(c.desktop.history.len(), 1);
    log_line("[PASS] game mode: notifications are held back during fullscreen and kept in the notification centre");
    // chrome is inert: a click in the old title-bar area belongs to the app
    c.pointer_move(1200.0, 10.0);
    frames(&mut c, 2);
    c.pointer_button(true);
    frames(&mut c, 2);
    c.pointer_button(false);
    frames(&mut c, 4);
    assert!(c.desktop.fullscreen_top().is_some(), "clicking near the top-right must not hit window buttons while fullscreen");
    assert!(run_until(&mut c, 5, |_| cl.has("BUTTON 272 pressed at 1200.0 10.0")), "the click reaches the app with screen coordinates; {:?}", cl.lines);
    log_line("[PASS] fullscreen windows have no title bar or buttons: clicks go to the app at screen coordinates");
    // F11 leaves fullscreen and the client is told its old size
    c.desktop.key_toggle_fullscreen();
    assert!(run_until(&mut c, 5, |c| c.desktop.fullscreen_top().is_none() && cl.has("CONFIGURE 480 320")), "leave fullscreen; {:?}", cl.lines);
    frames(&mut c, 6);
    let bar = c.desktop.dock_rect();
    assert!(bar.y < 800.0 && bar.bottom() > 0.0 && bar.x < 1280.0, "taskbar returns: {bar:?}");
    log_line("[PASS] leaving fullscreen restores the window size, the frame and the taskbar");
}

#[test]
fn a_screen_sized_window_is_treated_as_borderless_fullscreen() {
    let mut c = setup("bfs");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--size=1280x800");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?} {:?}", cl.lines, c.state.log);
    frames(&mut c, 8);
    assert!(c.desktop.fullscreen_top().is_some(), "a 1280x800 buffer on a 1280x800 output is borderless fullscreen; log={:?}", c.state.log);
    assert!(c.desktop.fullscreen_direct().is_some(), "and uses the direct path");
    log_line("[PASS] a window that draws exactly the screen size becomes borderless fullscreen automatically (no request needed)");
    assert!(run_until(&mut c, 5, |_| cl.has("fullscreen")), "the app is told: {:?}", cl.lines);
    log_line("[PASS] ...and is informed through the fullscreen state so it can adapt");
}

#[test]
fn client_side_shadow_margins_are_cropped_to_the_window_geometry() {
    let mut c = setup("shadow");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--shadow");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 8);
    let e = c.desktop.externals.values().next().unwrap();
    let pm = e.pm.as_ref().unwrap();
    assert_eq!((pm.width(), pm.height()), (300, 200), "the 340x240 buffer is shown as its 300x200 window geometry");
    let r = ext_rect(&c);
    assert_eq!((r.w as i32, r.h as i32), (300 + 2 * ext_pad() as i32, 200 + title_h() as i32 + ext_pad() as i32), "the window is sized by its geometry, not by the shadow");
    let (ox, oy) = (r.x as i32 + ext_pad() as i32, r.y as i32 + title_h() as i32);
    assert_eq!(px(&c, ox + 5, oy + 5), [40, 220, 80, 255], "no margin: the first window pixel is the app's own corner");
    assert_eq!(px(&c, ox + 290, oy + 150), [40, 80, 220, 255], "and the far edge is not cut off");
    // pointer coordinates are relative to the window geometry too (the app expects its own surface coordinates + margin)
    c.pointer_move((ox + 100) as f32, (oy + 60) as f32);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER 120.0 80.0")), "surface-local = window-local + the 20 px margin; {:?}", cl.lines);
    log_line("[PASS] an app with client-side shadows (340x240 buffer, 300x200 geometry) is cropped to its window and its pointer coordinates stay correct");
}

#[test]
fn pointer_lock_and_relative_motion_reach_a_client() {
    let mut c = setup("lock");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--lock");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 6);
    let r = ext_rect(&c);
    let (ox, oy) = (r.x as i32 + ext_pad() as i32, r.y as i32 + title_h() as i32);
    // the lock activates once the pointer is over the surface
    c.pointer_move((ox + 100) as f32, (oy + 100) as f32);
    assert!(run_until(&mut c, 8, |c| c.pointer_locked() && cl.has("LOCKED")), "never locked; {:?}", cl.lines);
    log_line("[PASS] zwp_locked_pointer: the lock activates when the pointer is over the client and the client is told (LOCKED)");
    let before = cl.lines.iter().filter(|l| l.starts_with("POINTER ")).count();
    c.pointer_motion_relative(7.0, -3.0);
    c.pointer_motion_relative(2.0, 5.0);
    frames(&mut c, 4);
    assert!(run_until(&mut c, 5, |_| cl.has("RELATIVE 7.0 -3.0") && cl.has("RELATIVE 2.0 5.0")), "relative motion; {:?}", cl.lines);
    cl.drain();
    let after = cl.lines.iter().filter(|l| l.starts_with("POINTER ")).count();
    assert_eq!(before, after, "a locked pointer does not move: no absolute motion events");
    log_line("[PASS] zwp_relative_pointer: raw deltas (7,-3) and (2,5) arrive; the locked pointer itself does not move");
}

#[test]
fn idle_inhibit_is_tracked_while_a_client_holds_it() {
    let mut c = setup("idle");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--inhibit");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.idle_inhibited()), "no inhibitor; {:?}", cl.lines);
    log_line("[PASS] zwp_idle_inhibitor_v1: the compositor knows a client prevents idling (video/game)");
    let _ = cl.child.kill();
    let _ = cl.child.wait();
    assert!(run_until(&mut c, 8, |c| !c.idle_inhibited()), "inhibitor must disappear with the client");
    log_line("[PASS] ...and forgets it when the client goes away");
}

#[test]
fn clipboard_text_and_primary_selection_travel_between_clients() {
    let (Ok(copy), Ok(paste)) = (which("wl-copy"), which("wl-paste")) else {
        eprintln!("skipping: wl-clipboard not installed");
        return;
    };
    let mut c = setup("clip");
    let sock = c.socket_name.clone();
    let mut run_clip = |c: &mut Compositor, args: &[&str], paste_args: &[&str], text: &str| -> String {
        let mut cp = Command::new(&copy);
        cp.args(args).arg(text).env("WAYLAND_DISPLAY", &sock).env_remove("DISPLAY").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut copier = cp.spawn().expect("wl-copy");
        frames(c, 30);
        let mut ps = Command::new(&paste);
        ps.args(paste_args).env("WAYLAND_DISPLAY", &sock).env_remove("DISPLAY").stdout(Stdio::piped()).stderr(Stdio::null());
        let mut pasting = ps.spawn().expect("wl-paste");
        let t = Instant::now();
        while pasting.try_wait().unwrap().is_none() && t.elapsed() < Duration::from_secs(8) {
            c.pump();
            c.render_frame(DT);
            std::thread::sleep(Duration::from_millis(3));
        }
        let mut out = String::new();
        if let Some(mut o) = pasting.stdout.take() {
            use std::io::Read;
            let _ = o.read_to_string(&mut out);
        }
        let _ = pasting.kill();
        let _ = pasting.wait();
        let _ = copier.kill();
        let _ = copier.wait();
        out
    };
    let got = run_clip(&mut c, &["--foreground"], &["--no-newline"], "copied through glass");
    assert_eq!(got, "copied through glass", "log={:?}", c.state.log);
    log_line("[PASS] clipboard: text copied by one client (wl-copy) is pasted by another (wl-paste) through the compositor");
    let got = run_clip(&mut c, &["--foreground", "--primary"], &["--primary", "--no-newline"], "selected text");
    assert_eq!(got, "selected text");
    log_line("[PASS] primary selection (select to copy, middle-click to paste) works between clients too");
}


#[test]
fn x11_apps_run_through_xwayland() {
    if which("Xwayland").is_err() || Command::new("python3").args(["-c", "import tkinter"]).status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("skipping: Xwayland or python3-tk missing");
        return;
    }
    let mut c = setup("x11");
    let display = c.enable_xwayland().expect("Xwayland starts");
    // wait for the X window manager (it starts once Xwayland reports ready)
    assert!(run_until(&mut c, 20, |c| c.state.log.iter().any(|l| l.contains("window manager started"))), "Xwayland never became ready: {:?}", c.state.log);
    log_line(&format!("[PASS] Xwayland started on :{display} and the glass X window manager attached"));
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/x11_client.py");
    let mut cmd = Command::new("python3");
    cmd.arg(script).arg("--menu").env("DISPLAY", format!(":{display}")).env_remove("WAYLAND_DISPLAY").stdout(Stdio::piped()).stderr(Stdio::inherit());
    let mut child = cmd.spawn().expect("python3");
    let out = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(l);
        }
    });
    let mut lines: Vec<String> = vec![];
    let mut drain = |lines: &mut Vec<String>| {
        while let Ok(l) = rx.try_recv() {
            lines.push(l);
        }
    };
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.x11)), "no X11 window arrived; log={:?}", c.state.log);
    frames(&mut c, 10);
    let w = c.desktop.windows.iter().rev().find(|w| matches!(w.app, AppKind::External(_))).unwrap();
    let AppKind::External(id) = w.app else { unreachable!() };
    let e = &c.desktop.externals[&id];
    assert_eq!(e.title, "X11 Test Window");
    assert!(e.x11);
    log_line("[PASS] an X11 window (Tk) is mapped into the glass shell with its title, in a normal glass frame");
    save(&c, "x11-window-early.png");
    let r = ext_rect(&c);
    let (ox, oy) = (r.x as i32 + ext_pad() as i32, r.y as i32 + title_h() as i32);
    assert_eq!(px(&c, ox + 200, oy + 200), [220, 40, 40, 255], "X11 pixels must be composited (window {:?}, pm {:?})", r, c.desktop.externals[&id].pm.as_ref().map(|p| (p.width(), p.height(), p.pixmap().unwrap().data()[(100 * p.width() as usize + 100) * 4..(100 * p.width() as usize + 100) * 4 + 4].to_vec())));
    assert_eq!(px(&c, ox + 10, oy + 10), [40, 220, 80, 255]);
    log_line("[PASS] X11 client pixels reach the screen (red canvas, green square sampled from the framebuffer)");
    save(&c, "x11-window.png");
    // pointer translation: the click arrives at the same position inside the app
    c.pointer_move((ox + 150) as f32, (oy + 120) as f32);
    frames(&mut c, 4);
    c.pointer_button(true);
    frames(&mut c, 3);
    c.pointer_button(false);
    let t = Instant::now();
    while !lines.iter().any(|l| l.starts_with("CLICK")) && t.elapsed() < Duration::from_secs(8) {
        frames(&mut c, 2);
        drain(&mut lines);
    }
    let click = lines.iter().find(|l| l.starts_with("CLICK")).cloned().unwrap_or_default();
    let nums: Vec<i32> = click.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
    assert!(nums.len() == 2 && (nums[0] - 150).abs() <= 2 && (nums[1] - 120).abs() <= 2, "click translated wrongly: {click:?} lines={lines:?} log={:?}", c.state.log);
    log_line(&format!("[PASS] a click at (150,120) of the window arrives in the X11 app at {click}"));
    // the pop-up menu is an override-redirect window drawn at its own screen position
    let t = Instant::now();
    while c.desktop.or_windows.is_empty() && t.elapsed() < Duration::from_secs(10) {
        frames(&mut c, 3);
        drain(&mut lines);
    }
    assert!(!c.desktop.or_windows.is_empty(), "no override-redirect window (menu); lines={lines:?} log={:?}", c.state.log);
    frames(&mut c, 6);
    let m = &c.desktop.or_windows[0];
    assert!((m.x - (ox + 120)).abs() <= 3 && (m.y - (oy + 100)).abs() <= 3, "menu at {:?} expected near {:?}", (m.x, m.y), (ox + 120, oy + 100));
    save(&c, "x11-menu.png");
    log_line(&format!("[PASS] an X11 pop-up menu (override-redirect) appears at its own position ({},{}) over the window", m.x, m.y));
    // moving the window moves the X coordinates too (the compositor is told through Place)
    let before = c.desktop.externals[&id].placed;
    c.desktop.windows.iter_mut().rev().find(|w| matches!(w.app, AppKind::External(_))).unwrap().rect.x += 77.0;
    frames(&mut c, 6);
    let after = c.desktop.externals[&id].placed;
    assert_eq!(after.0, before.0 + 77, "placed: {before:?} -> {after:?}");
    log_line("[PASS] moving the window re-places the X11 window (X coordinates follow the shell)");
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn old_x11_tray_icons_join_the_tray() {
    if which("Xwayland").is_err() || !Command::new("python3").args(["-c", "import gi; gi.require_version('Gtk','3.0'); from gi.repository import Gtk; Gtk.StatusIcon"]).status().is_ok_and(|s| s.success()) {
        eprintln!("skipping: Xwayland or PyGObject with GTK 3 missing");
        return;
    }
    let mut c = setup("xtray");
    let (tray, _bus_requests) = glass_shell::tray::Tray::detached();
    c.desktop.attach_tray(tray);
    let display = c.enable_xwayland().expect("Xwayland starts");
    assert!(run_until(&mut c, 20, |c| c.state.log.iter().any(|l| l.contains("window manager started"))), "{:?}", c.state.log);
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/x11_tray.py");
    let mut cmd = Command::new("python3");
    cmd.arg(script).env("DISPLAY", format!(":{display}")).env("GDK_BACKEND", "x11").env_remove("WAYLAND_DISPLAY").stdout(Stdio::piped()).stderr(Stdio::inherit());
    let mut child = cmd.spawn().expect("python3");
    let out = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(l);
        }
    });
    let mut lines: Vec<String> = vec![];
    let red = |c: &Compositor| c.desktop.tray_ui.items.iter().any(|i| i.key.starts_with("x11:") && i.icon.as_ref().is_some_and(|p| p.pm.pixel(16, 16).is_some_and(|p| p.red() > 200 && p.green() < 80)));
    let got = run_until(&mut c, 25, |c| red(c));
    lines.extend(rx.try_iter());
    assert!(got, "no icon docked; items={:?} lines={lines:?}", c.desktop.tray_ui.items);
    assert_eq!(c.desktop.tray_ui.items.len(), 1);
    assert_eq!(c.desktop.tray_ui.items[0].title, "Legacy tray");
    assert!(c.desktop.or_windows.is_empty() && c.desktop.externals.is_empty(), "the holder window is never shown");
    log_line("[PASS] an X11 (XEmbed) tray icon docks into the Glass tray with its name and picture");
    frames(&mut c, 6);
    let r = c.desktop.tray_slot_rect(0);
    let (x, y) = ((r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32);
    assert!(px(&c, x, y)[0] > 200 && px(&c, x, y)[1] < 80, "drawn on the taskbar: {:?}", px(&c, x, y));
    save(&c, "xembed-tray.png");
    c.pointer_move(x as f32, y as f32);
    frames(&mut c, 3);
    c.pointer_button(true);
    frames(&mut c, 3);
    c.pointer_button(false);
    let heard = run_until(&mut c, 10, |_| {
        lines.extend(rx.try_iter());
        lines.iter().any(|l| l == "ACTIVATE")
    });
    assert!(heard, "the click never arrived: {lines:?}");
    assert!(lines.iter().any(|l| l == &format!("PRESS 1 {x} {y}")), "with the screen position of the icon: {lines:?}");
    log_line("[PASS] a click reaches the program with the icon's place on screen");
    let green = run_until(&mut c, 10, |c| c.desktop.tray_ui.items.first().and_then(|i| i.icon.as_ref()).is_some_and(|p| p.pm.pixel(16, 16).is_some_and(|p| p.green() > 200 && p.red() < 80)));
    assert!(green, "the picture never changed");
    log_line("[PASS] a changed picture is shown");
    c.pointer_button_right(true);
    c.pointer_button_right(false);
    let menu = run_until(&mut c, 10, |_| {
        lines.extend(rx.try_iter());
        lines.iter().any(|l| l == "MENU 3")
    });
    assert!(menu, "no menu request: {lines:?}");
    log_line("[PASS] a right click asks the program for its menu");
    let _ = child.kill();
    let _ = child.wait();
    assert!(run_until(&mut c, 10, |c| c.desktop.tray_ui.items.is_empty()), "the icon stays after the program ended");
    log_line("[PASS] the icon goes away with its program");
}

#[test]
fn raw_evdev_keys_drive_the_shell_like_the_nested_window_does() {
    let mut c = setup("keys");
    let tap = |c: &mut Compositor, code: u32| {
        c.key_event(code, true);
        c.key_event(code, false);
    };
    // F1 = launcher, typed letters reach the search box through the xkb keymap, Esc closes it
    tap(&mut c, 59);
    frames(&mut c, 2);
    assert!(c.desktop.launcher_open);
    tap(&mut c, 31); // KEY_S
    tap(&mut c, 18); // KEY_E
    frames(&mut c, 2);
    assert_eq!(c.desktop.query, "se", "typed text comes from the keymap, not the key code");
    tap(&mut c, 1); // KEY_ESC
    frames(&mut c, 2);
    assert!(!c.desktop.launcher_open);
    log_line("[PASS] raw key events: F1 opens the launcher, letters are typed through the xkb keymap, Esc closes it");
    // tapping Super alone opens the launcher; Super+key does not
    tap(&mut c, 125);
    assert!(c.desktop.launcher_open);
    tap(&mut c, 125);
    assert!(!c.desktop.launcher_open);
    c.key_event(125, true);
    tap(&mut c, 32); // Super+D
    c.key_event(125, false);
    assert!(!c.desktop.launcher_open, "Super used as a modifier must not also open the launcher");
    log_line("[PASS] tapping Super opens the launcher; using it as a modifier does not");
    // Super+Left snaps, Alt+Tab switches
    c.desktop.open_app(AppKind::Notes);
    c.desktop.open_app(AppKind::Settings);
    frames(&mut c, 3);
    let before = c.desktop.windows.last().unwrap().id;
    c.key_event(125, true);
    tap(&mut c, 105); // Left
    c.key_event(125, false);
    let wa = c.desktop.work_area();
    let r = c.desktop.windows.last().unwrap().rect;
    assert!((r.w - wa.w / 2.0).abs() < 12.0, "Super+Left snaps to the left half: {r:?}");
    c.key_event(56, true); // Alt
    tap(&mut c, 15); // Tab
    assert!(c.desktop.switcher.is_some(), "Alt+Tab opens the switcher");
    c.key_event(56, false);
    assert!(c.desktop.switcher.is_none() && c.desktop.windows.last().unwrap().id != before, "releasing Alt switches windows");
    log_line("[PASS] raw key events: Super+Left snaps, Alt+Tab opens the switcher and releasing Alt switches");
    // F11 in a hosted fullscreen-capable window, Alt+F4 closes
    c.key_event(56, true);
    tap(&mut c, 62); // F4
    c.key_event(56, false);
    frames(&mut c, 10);
    assert!(c.desktop.windows.iter().filter(|w| !w.closing).count() < 2, "Alt+F4 closes the top window");
    log_line("[PASS] raw key events: Alt+F4 closes the top window");
}


#[test]
fn launcher_shows_theme_icons_and_runs_console_apps_in_a_terminal() {
    let fx = std::env::temp_dir().join(format!("glass-icon-fixture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&fx);
    let apps = fx.join("apps");
    let icons = fx.join("icons/hicolor/48x48/apps");
    std::fs::create_dir_all(&apps).unwrap();
    std::fs::create_dir_all(&icons).unwrap();
    let mut pm = tiny_skia::Pixmap::new(48, 48).unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(10, 200, 120, 255));
    pm.save_png(icons.join("testicon.png")).unwrap();
    let marker = fx.join("console-ran.txt");
    std::fs::write(apps.join("iconapp.desktop"), "[Desktop Entry]\nType=Application\nName=Icon App\nExec=true\nIcon=testicon\n").unwrap();
    std::fs::write(apps.join("console.desktop"), format!("[Desktop Entry]\nType=Application\nName=Console App\nExec=sh -c \"echo ran > {}\"\nTerminal=true\n", marker.display())).unwrap();
    // a stand-in terminal emulator: `term -e cmd args...` runs the command
    let term = fx.join("fake-term");
    std::fs::write(&term, "#!/bin/sh\n[ \"$1\" = \"-e\" ] && shift\nexec \"$@\"\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&term, std::fs::Permissions::from_mode(0o755)).unwrap();
    unsafe {
        std::env::set_var("GLASS_APPS_DIRS", &apps);
        std::env::set_var("GLASS_ICON_DIRS", fx.join("icons"));
        std::env::set_var("TERMINAL", &term);
    }
    let mut c = setup("icons");
    c.desktop.toggle_launcher();
    frames(&mut c, 14);
    let entries = c.desktop.launcher_entries();
    let k = entries.iter().position(|e| e.name == "Icon App").expect("Icon App listed");
    let vis = 0..entries.len();
    assert!(vis.contains(&k));
    let tile = c.desktop.launcher_tile(k);
    let (cx, cy) = ((tile.x + 22.0 + 32.0) as i32, (tile.y + 8.0 + 32.0) as i32);
    assert_eq!(px(&c, cx, cy), [10, 200, 120, 255], "the tile shows the app's theme icon, not a letter tile");
    save(&c, "launcher-theme-icons.png");
    log_line("[PASS] the launcher draws an application's real icon from the icon theme (hicolor PNG)");
    // Enter on the console app starts it inside the terminal emulator
    for ch in "console".chars() {
        c.desktop.key_text(&ch.to_string());
        frames(&mut c, 1);
    }
    c.desktop.key_enter();
    let t = Instant::now();
    while !marker.exists() && t.elapsed() < Duration::from_secs(10) {
        frames(&mut c, 3);
    }
    assert!(marker.exists(), "console app never ran; log={:?}", c.state.log);
    assert!(c.state.log.iter().any(|l| l.contains("fake-term") && l.contains("-e")), "{:?}", c.state.log);
    log_line("[PASS] a Terminal=true application starts inside the terminal emulator ($TERMINAL -e command)");
    unsafe {
        std::env::remove_var("GLASS_APPS_DIRS");
        std::env::remove_var("GLASS_ICON_DIRS");
        std::env::remove_var("TERMINAL");
    }
}

#[test]
fn fullscreen_fast_path_is_much_cheaper_than_composing_the_desktop() {
    let mut c = setup("perf");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--fullscreen");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.fullscreen_direct().is_some()), "no fullscreen; {:?}", cl.lines);
    let measure = |c: &mut Compositor, n: usize| -> f64 {
        c.invalidate();
        let t = Instant::now();
        for _ in 0..n {
            c.invalidate();
            c.render_frame(DT);
        }
        t.elapsed().as_secs_f64() * 1000.0 / n as f64
    };
    let direct = measure(&mut c, 120);
    // leave fullscreen: the same client is now a normal glass window over the wallpaper, taskbar, shadows, blur
    c.desktop.key_toggle_fullscreen();
    frames(&mut c, 12);
    assert!(c.desktop.fullscreen_direct().is_none());
    let composed = measure(&mut c, 40);
    log_line(&format!("[PERF] 1280x800 CPU frame: fullscreen direct path {direct:.3} ms vs composed desktop {composed:.2} ms ({:.0}x cheaper)", composed / direct.max(0.001)));
    assert!(direct * 5.0 < composed, "direct {direct:.3} ms vs composed {composed:.2} ms");
}

#[test]
fn vulkan_client_renders_through_linear_dmabuf() {
    let Ok(vk) = which("vkcube") else {
        eprintln!("skipping: vkcube not installed");
        return;
    };
    let mut c = setup("vk");
    let mut cmd = Command::new(vk);
    cmd.args(["--wsi", "wayland"]).env("WAYLAND_DISPLAY", &c.socket_name).env_remove("DISPLAY").stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = cmd.spawn().expect("vkcube");
    let ok = run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some()));
    if !ok {
        let _ = child.kill();
        panic!("vkcube never produced a frame; log={:?}", c.state.log);
    }
    frames(&mut c, 30);
    let e = c.desktop.externals.values().next().unwrap();
    let pm = e.pm.as_ref().unwrap();
    // a rotating textured cube on a dark grey background: the frame has real variety and is fully opaque
    let d = pm.pixmap().expect("pixels (CPU compositing)").data();
    let mut distinct = std::collections::HashSet::new();
    for px in d.chunks_exact(4).step_by(97) {
        distinct.insert((px[0] / 16, px[1] / 16, px[2] / 16));
        assert_eq!(px[3], 255);
    }
    assert!(distinct.len() > 6, "frame looks empty: {} colours", distinct.len());
    log_line(&format!("[PASS] a Vulkan Wayland client (vkcube, GPU-rendered) shows its frames through linux-dmabuf ({}x{}, {} colours)", pm.width(), pm.height(), distinct.len()));
    let _ = child.kill();
    let _ = child.wait();
}

fn hidpi_compositor(tag: &str, scale: f32) -> Compositor {
    let dir = std::env::temp_dir().join(format!("glass-e2e-cfg-{}-{tag}", std::process::id()));
    unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
    // the session writes helpers into its data folder: never the real one
    unsafe { std::env::set_var("GLASS_DATA_DIR", dir.join("data")) };
    unsafe { std::env::set_var("GLASS_CACHE_DIR", dir.join("cache")) };
    unsafe { std::env::set_var("GLASS_SERVICES", "fake") };
    unsafe { std::env::set_var("GLASS_NO_WIDGETS", "1") };
    let mut s = Settings::default();
    s.reduced_motion = true;
    s.scale_auto = false;
    s.ui_scale = scale;
    Compositor::new(2560, 1440, s, Some(&format!("glass-e2e-{}-{tag}", std::process::id()))).expect("compositor")
}

#[test]
fn hidpi_aware_apps_render_at_the_output_scale_and_input_stays_in_logical_units() {
    let mut c = hidpi_compositor("hidpi", 2.0);
    frames(&mut c, 3);
    assert_eq!(c.scale(), 2.0);
    assert_eq!((c.desktop.w, c.desktop.h), (1280.0, 720.0), "2560x1440 at 200% is a 1280x720 layout");
    log_line("[PASS] at 200% a 2560x1440 display lays out as 1280x720 logical units");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--hidpi");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?} log={:?}", cl.lines, c.state.log);
    frames(&mut c, 8);
    assert!(cl.has("OUTPUT_SCALE 2") && cl.has("DRAWN 300 200 scale 2"), "the app must see scale 2 and draw 2x: {:?}", cl.lines);
    let e = c.desktop.externals.values().next().unwrap();
    assert_eq!((e.pm.as_ref().unwrap().width(), e.pm.as_ref().unwrap().height(), e.bscale), (600, 400, 2.0), "a 600x400 buffer with buffer scale 2");
    log_line("[PASS] the output advertises scale 2 and a HiDPI-aware app draws a 600x400 buffer for its 300x200 window");
    let r = ext_rect(&c);
    assert_eq!((r.w as i32, r.h as i32), (300 + 2 * ext_pad() as i32, 200 + title_h() as i32 + ext_pad() as i32), "the window is 300x200 in layout units");
    let (ox, oy) = ((r.x + ext_pad()) * 2.0, (r.y + title_h()) * 2.0);
    // physical pixels on screen: the app's own pixels 1:1 (crisp), not stretched
    assert_eq!(px(&c, ox as i32 + 200, oy as i32 + 200), [220, 40, 40, 255]);
    assert_eq!(px(&c, ox as i32 + 400, oy as i32 + 200), [40, 80, 220, 255]);
    assert_eq!(px(&c, ox as i32 + 10, oy as i32 + 10), [40, 220, 80, 255], "the 24-unit green square is 48 physical pixels");
    assert_eq!(px(&c, ox as i32 + 60, oy as i32 + 20), [220, 40, 40, 255], "and ends after 48 pixels, not 24");
    log_line("[PASS] the app's pixels reach the screen 1:1 at 2x density (red/blue/green sampled at physical positions)");
    // the pointer arrives in physical pixels; the app sees logical surface coordinates
    c.pointer_move(ox + 200.0, oy + 120.0);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER 100.0 60.0")), "logical coordinates for the app; {:?}", cl.lines);
    log_line("[PASS] a pointer at physical (+200,+120) in the window is delivered to the app as logical (100,60)");
    save(&c, "hidpi-200-percent.png");
}

#[test]
fn apps_that_ignore_the_output_scale_are_enlarged_to_match() {
    let mut c = hidpi_compositor("hidpi2", 2.0);
    frames(&mut c, 3);
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cl = Client::spawn(Command::new(bin), &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 8);
    let e = c.desktop.externals.values().next().unwrap();
    assert_eq!((e.pm.as_ref().unwrap().width(), e.bscale), (300, 1.0), "a legacy app keeps drawing 300 px and says nothing about scale");
    let r = ext_rect(&c);
    assert_eq!((r.w as i32, r.h as i32), (300 + 2 * ext_pad() as i32, 200 + title_h() as i32 + ext_pad() as i32), "it still gets a 300x200-unit window");
    let (ox, oy) = ((r.x + ext_pad()) * 2.0, (r.y + title_h()) * 2.0);
    assert_eq!(px(&c, ox as i32 + 590, oy as i32 + 200), [40, 80, 220, 255], "its content is enlarged to fill the 600 physical pixels of the window");
    assert_eq!(px(&c, ox as i32 + 40, oy as i32 + 40), [40, 220, 80, 255], "the green square is 48 physical pixels wide (24 units)");
    c.pointer_move(ox + 100.0, oy + 80.0);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER 50.0 40.0")), "coordinates are in the app's own pixels; {:?}", cl.lines);
    log_line("[PASS] an app that ignores the output scale is enlarged to the UI scale and still receives correct coordinates");
}

#[test]
fn the_taskbar_and_launcher_are_laid_out_in_logical_units_at_any_scale() {
    for scale in [1.0f32, 1.5, 2.0] {
        let mut c = hidpi_compositor(&format!("lay{}", (scale * 100.0) as u32), scale);
        frames(&mut c, 3);
        let (lw, lh) = ((2560.0 / scale).floor(), (1440.0 / scale).floor());
        assert_eq!((c.desktop.w, c.desktop.h), (lw, lh), "scale {scale}");
        let bar = c.desktop.dock_rect();
        assert!(bar.right() <= lw && bar.bottom() <= lh && bar.x >= 0.0 && bar.y >= 0.0, "bar on screen at {scale}: {bar:?}");
        // clicking the launcher button by its physical centre opens the launcher
        let item = c.desktop.dock_item(0);
        c.pointer_move((item.x + item.w / 2.0) * scale, (item.y + item.h / 2.0) * scale);
        frames(&mut c, 2);
        c.pointer_button(true);
        frames(&mut c, 2);
        c.pointer_button(false);
        frames(&mut c, 12);
        assert!(c.desktop.launcher_open, "physical click on the logical launcher button at {scale}x");
        // the launcher fills the same share of the screen at every scale
        let lr = c.desktop.launcher_rect();
        assert!(lr.w > 300.0 && lr.right() <= lw, "{lr:?} at {scale}");
        log_line(&format!("[PASS] at {:.0}% the layout is {lw}x{lh} units; a physical click on the launcher button opens it", scale * 100.0));
    }
}

#[test]
fn apps_with_client_side_decorations_get_no_shell_frame() {
    let mut c = hidpi_compositor("csd", 1.0);
    frames(&mut c, 3);
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--csd");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 8);
    let e = c.desktop.externals.values().next().unwrap();
    assert!(e.csd, "an app that never asked for server-side decoration decorates itself");
    log_line("[PASS] a client that does not negotiate decorations is recognised as drawing its own");
    let r = ext_rect(&c);
    assert_eq!((r.w as i32, r.h as i32), (300, 200), "the window is exactly the app's 300x200: no title bar, no padding");
    assert_eq!(px(&c, r.x as i32 + 100, r.y as i32 + 100), [220, 40, 40, 255], "its pixels start at the window corner");
    assert_eq!(px(&c, r.x as i32 + 10, r.y as i32 + 10), [40, 220, 80, 255]);
    log_line("[PASS] the window rect is the app's content; its pixels are drawn at the corner with no shell frame");
    // the shell title bar does not exist: a pointer on the top rows goes to the app
    c.pointer_move(r.x + 100.0, r.y + 5.0);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER 100.0 5.0")), "no title offset for the app; {:?}", cl.lines);
    log_line("[PASS] pointer at the very top of the window reaches the app (the shell has no title bar there)");
    // a normal (negotiating) client right after still gets the Glass frame
    let mut c2 = hidpi_compositor("csd2", 1.0);
    frames(&mut c2, 3);
    let cl2 = Client::spawn(Command::new(bin), &c2.socket_name);
    assert!(run_until(&mut c2, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl2.lines);
    frames(&mut c2, 8);
    assert!(!c2.desktop.externals.values().next().unwrap().csd);
    save(&c, "client-side-decorations.png");
    log_line("[PASS] a client that negotiates server-side decoration keeps the Glass frame");
}

#[test]
fn an_app_that_asks_for_client_side_decorations_gets_them_and_the_default_keeps_the_glass_frame() {
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    // asks for client-side decorations through the protocol, on purpose
    let mut c = hidpi_compositor("csdreq", 1.0);
    frames(&mut c, 3);
    let mut cmd = Command::new(bin);
    cmd.arg("--csd-request");
    let cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 8);
    assert!(c.desktop.externals.values().next().unwrap().csd, "an explicit request for client-side decorations is honoured");
    let r = ext_rect(&c);
    assert_eq!((r.w as i32, r.h as i32), (300, 200), "no shell frame around it");
    log_line("[PASS] an app that explicitly asks for client-side decorations draws its own and gets no Glass frame");
    // the default (asks for server-side, or says nothing about it) keeps the Glass frame
    let mut c2 = hidpi_compositor("csdreq2", 1.0);
    frames(&mut c2, 3);
    let cl2 = Client::spawn(Command::new(bin), &c2.socket_name);
    assert!(run_until(&mut c2, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl2.lines);
    frames(&mut c2, 8);
    assert!(!c2.desktop.externals.values().next().unwrap().csd);
    log_line("[PASS] the default (server-side) keeps the Glass frame");
}

#[test]
fn a_locked_screen_gives_no_input_to_any_client_and_shows_none_of_them() {
    use glass_auth::accounts::Account;
    let mut c = hidpi_compositor("lock", 1.0);
    c.desktop.lock.user = Some(Account { name: "ada".into(), uid: 1000, gid: 1000, full_name: "Ada".into(), home: "/home/ada".into(), shell: "/bin/bash".into(), admin: false, groups: vec![] });
    c.desktop.lock.auth = std::sync::Arc::new(glass_auth::pam::FixedPassword("open sesame".into()));
    frames(&mut c, 3);
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cl = Client::spawn(Command::new(bin), &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 8);
    let r = ext_rect(&c);
    let (ox, oy) = (r.x + ext_pad(), r.y + title_h());
    // the app is focused and gets input before the lock
    c.pointer_move(ox + 100.0, oy + 100.0);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER")) && cl.has("KB_ENTER"), "{:?}", cl.lines);
    c.key_event(30, true); // 'a'
    c.key_event(30, false);
    frames(&mut c, 4);
    assert!(run_until(&mut c, 5, |_| cl.has("KEY 30")), "the unlocked app receives keys: {:?}", cl.lines);
    log_line("[PASS] (setup) before locking the app gets keyboard and pointer input");
    // lock
    c.desktop.lock_now();
    frames(&mut c, 6);
    assert!(c.desktop.locked);
    assert!(run_until(&mut c, 5, |_| cl.has("KB_LEAVE")), "keyboard focus is taken away from the app at once: {:?}", cl.lines);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_LEAVE")), "and so is the pointer: {:?}", cl.lines);
    log_line("[PASS] locking takes keyboard and pointer focus away from the app immediately");
    cl.has("-");
    let n_before = cl.lines.len();
    // type, click, wheel, shortcuts: none of it may reach the app
    for code in [30u32, 48, 46, 28 /* enter */, 14 /* backspace */, 1 /* esc */] {
        c.key_event(code, true);
        c.key_event(code, false);
    }
    c.key_event(125, true); // Super
    c.key_event(38, true); // Super+L
    c.key_event(38, false);
    c.key_event(125, false);
    c.pointer_move(ox + 120.0, oy + 90.0);
    c.pointer_button(true);
    c.pointer_button(false);
    c.pointer_button_code(0x112, true);
    c.pointer_button_code(0x112, false);
    c.wheel(3.0);
    frames(&mut c, 10);
    std::thread::sleep(std::time::Duration::from_millis(200));
    cl.has("-");
    let new: Vec<&String> = cl.lines.iter().skip(n_before).filter(|l| l.starts_with("KEY ") || l.starts_with("BUTTON") || l.starts_with("POINTER") || l.starts_with("KB_ENTER")).collect();
    assert!(new.is_empty(), "a locked screen must not leak input to clients: {new:?}");
    log_line("[PASS] keys, clicks, middle-click, wheel and shortcuts while locked reach no client");
    // what is on screen: no window pixels at all
    let p = px(&c, ox as i32 + 100, oy as i32 + 100);
    assert_ne!(p, [220, 40, 40, 255], "the app's content must not be drawn while locked");
    assert!(c.desktop.windows.iter().all(|w| !w.closing), "the app was not closed by the keys");
    log_line("[PASS] the app's pixels are not on screen while locked");
    // the keys typed above went to the password box (a wrong guess: 'abc' + Enter), which pauses further attempts
    assert!(c.desktop.lock.fails >= 1, "the stray keys were a (wrong) password attempt");
    frames(&mut c, 100); // the retry pause is counted in frames (about 17 ms each)
    for code in [1u32] {
        c.key_event(code, true);
        c.key_event(code, false);
    }
    c.desktop.lock_key_text_for_test("open sesame");
    c.key_event(28, true);
    c.key_event(28, false);
    assert!(run_until(&mut c, 10, |c| !c.desktop.locked), "the right password unlocks");
    frames(&mut c, 6);
    assert!(run_until(&mut c, 5, |_| cl.lines.iter().rev().take(8).any(|l| l == "KB_ENTER")), "focus comes back to the app after unlocking: {:?}", cl.lines);
    log_line("[PASS] after unlocking the app is focused again and nothing it received during the lock");
}

#[test]
fn a_kiosk_session_has_no_shell_ui_and_gives_every_key_and_click_to_the_one_app() {
    let mut c = hidpi_compositor("kiosk", 1.0);
    c.desktop.kiosk = true;
    frames(&mut c, 3);
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--fullscreen");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 10);
    // pointer in the strip where the taskbar would be: it reaches the app (a login screen's buttons live there)
    let (w, h) = (c.desktop.w, c.desktop.h);
    c.pointer_move(w / 2.0, h - 12.0);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER")), "the bottom strip must reach the app in a kiosk: {:?}", cl.lines);
    log_line("[PASS] in a kiosk the pointer reaches the app even where the taskbar would be");
    // Super+L, Super+Tab, Ctrl+W, F1, Alt+Tab: none does anything in the shell
    for (mods, key) in [(vec![125u32], 38u32), (vec![125], 15), (vec![29], 17), (vec![], 59), (vec![56], 15)] {
        for m in &mods {
            c.key_event(*m, true);
        }
        c.key_event(key, true);
        c.key_event(key, false);
        for m in mods.iter().rev() {
            c.key_event(*m, false);
        }
    }
    frames(&mut c, 6);
    assert!(!c.desktop.locked && !c.desktop.overview && !c.desktop.launcher_open && c.desktop.switcher.is_none(), "no shell shortcut may fire in a kiosk");
    assert!(c.desktop.windows.iter().all(|w| !w.closing), "Ctrl+W must not close the login screen");
    assert!(run_until(&mut c, 5, |_| cl.has("KEY 38") && cl.has("KEY 17")), "the keys go to the app instead: {:?}", cl.lines);
    log_line("[PASS] Super+L, Super+Tab, Ctrl+W, F1 and Alt+Tab do nothing in the shell in a kiosk; the app gets the keys");
    // right-click and a click on the (undrawn) taskbar do not open anything
    c.pointer_button_right(true);
    c.pointer_button(true);
    c.pointer_button(false);
    frames(&mut c, 3);
    assert!(c.desktop.ctx.is_none() && !c.desktop.launcher_open);
    log_line("[PASS] no context menu or launcher can be opened in a kiosk");
}

#[test]
fn a_fullscreen_app_gets_the_pointer_over_the_taskbar_strip_too() {
    let mut c = hidpi_compositor("fsbottom", 1.0);
    frames(&mut c, 3);
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--fullscreen");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 10);
    assert!(c.desktop.windows.iter().any(|w| w.fs_restore.is_some()), "the app is fullscreen");
    let (w, h) = (c.desktop.w, c.desktop.h);
    c.pointer_move(w / 2.0, h - 12.0);
    frames(&mut c, 3);
    assert!(run_until(&mut c, 5, |_| cl.has("POINTER_ENTER")), "a fullscreen game must get clicks at the bottom edge: {:?}", cl.lines);
    log_line("[PASS] a fullscreen app receives the pointer along the bottom edge (the hidden taskbar no longer swallows it)");
}

fn notes_text_of(c: &Compositor) -> String {
    c.desktop.windows.iter().find(|w| w.app == AppKind::Notes).map(|w| w.text.clone()).unwrap_or_default()
}
fn tap(c: &mut Compositor, code: u32) {
    c.key_event(code, true);
    c.key_event(code, false);
    frames(c, 2);
}

#[test]
fn keyboard_layout_caps_lock_and_switching_apply_live() {
    let mut c = hidpi_compositor("kbd", 1.0);
    frames(&mut c, 3);
    c.desktop.open_app(AppKind::Notes);
    frames(&mut c, 4);
    const KEY_Y: u32 = 21; // the key labelled Y on a US keyboard (Z on a German one)
    tap(&mut c, KEY_Y);
    assert_eq!(notes_text_of(&c), "y", "US layout");
    // switch the layout in Settings: it applies without a restart
    c.desktop.settings.kb_layouts = vec!["de".into()];
    frames(&mut c, 4);
    tap(&mut c, KEY_Y);
    assert_eq!(notes_text_of(&c), "yz", "the same key now types z (German QWERTZ)");
    log_line("[PASS] changing the layout to German in Settings changes what the keys type, immediately");
    // two layouts and a switching shortcut: Alt+Shift toggles
    c.desktop.settings.kb_layouts = vec!["us".into(), "de".into()];
    c.desktop.settings.kb_switch = 0;
    frames(&mut c, 4);
    tap(&mut c, KEY_Y);
    assert_eq!(notes_text_of(&c), "yzy", "first layout is US");
    c.key_event(56, true); // Alt
    c.key_event(42, true); // Shift
    c.key_event(42, false);
    c.key_event(56, false);
    frames(&mut c, 2);
    tap(&mut c, KEY_Y);
    assert_eq!(notes_text_of(&c), "yzyz", "Alt+Shift switched to the German layout");
    log_line("[PASS] with two layouts, Alt+Shift switches between them");
    // Caps Lock as Escape: on the lock screen Escape clears the password box
    c.desktop.settings.kb_layouts = vec!["us".into()];
    c.desktop.settings.kb_caps = 1;
    frames(&mut c, 4);
    c.desktop.lock.user = Some(glass_auth::accounts::Account { name: "ada".into(), uid: 1000, gid: 1000, full_name: "Ada".into(), home: "/home/ada".into(), shell: "/bin/bash".into(), admin: false, groups: vec![] });
    c.desktop.lock_now();
    frames(&mut c, 3);
    c.desktop.lock_key_text_for_test("abc");
    assert_eq!(c.desktop.lock.typed_len(), 3);
    tap(&mut c, 58); // Caps Lock
    assert_eq!(c.desktop.lock.typed_len(), 0, "Caps Lock acted as Escape");
    log_line("[PASS] 'Caps Lock acts as Escape' works");
    c.desktop.unlock_for_test();
}

#[test]
fn input_method_protocols_are_offered_to_clients() {
    let mut c = hidpi_compositor("ime", 1.0);
    frames(&mut c, 3);
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cmd = Command::new(bin);
    cmd.arg("--list-globals");
    let mut cl = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 20, |_| cl.has("GLOBAL zwp_text_input_manager_v3")), "{:?}", cl.lines);
    for g in ["zwp_text_input_manager_v3", "zwp_input_method_manager_v2", "zwp_virtual_keyboard_manager_v1"] {
        assert!(cl.has(&format!("GLOBAL {g}")), "{g} missing: {:?}", cl.lines);
    }
    log_line("[PASS] apps can use text-input-v3 and an input method (IBus / Fcitx) can bind input-method-v2 and virtual-keyboard");
}

/// A compositor that composes on the GPU, or None (and a note) on machines without one.
fn gpu_setup(tag: &str) -> Option<Compositor> {
    let mut c = setup(tag);
    match glass_compositor::gl::GpuState::open_any(std::env::var_os("GLASS_GPU").is_some()) {
        Ok(g) => {
            log_line(&format!("[INFO] GPU test on {}", g.description));
            c.enable_gpu(g);
            Some(c)
        }
        Err(e) => {
            log_line(&format!("[SKIP] no GPU renderer: {e}"));
            None
        }
    }
}
fn gpu_run_until(c: &mut Compositor, timeout_s: u64, mut cond: impl FnMut(&mut Compositor) -> bool) -> bool {
    c.invalidate();
    let t = Instant::now();
    let mut seq = 0;
    while t.elapsed() < Duration::from_secs(timeout_s) {
        c.pump();
        if c.render_gpu(DT).is_some() {
            seq += 1;
            c.presented(seq);
        }
        if cond(c) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    false
}
fn gpu_px(c: &mut Compositor, x: i32, y: i32) -> [u8; 4] {
    let w = c.canvas.pm.width();
    let f = c.read_gpu_frame().expect("frame");
    let i = ((y as u32 * w + x as u32) * 4) as usize;
    f[i..i + 4].try_into().unwrap()
}
fn gpu_save(c: &mut Compositor, name: &str) {
    if let Ok(dir) = std::env::var("GLASS_E2E_OUT") {
        std::fs::create_dir_all(&dir).ok();
        let (w, h) = (c.canvas.pm.width(), c.canvas.pm.height());
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        pm.data_mut().copy_from_slice(&c.read_gpu_frame().unwrap());
        pm.save_png(std::path::Path::new(&dir).join(name)).unwrap();
    }
}

#[test]
fn gpu_composites_client_pixels_where_the_window_is_and_keeps_input() {
    let Some(mut c) = gpu_setup("gpushm") else { return };
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cl = Client::spawn(Command::new(bin), &c.socket_name);
    assert!(gpu_run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "log={:?}", c.state.log);
    assert!(c.desktop.externals.values().next().unwrap().pm.as_ref().unwrap().pixmap().is_none(), "no pixel copy: the GPU draws the buffer");
    let near = |a: [u8; 4], b: [u8; 3]| (0..3).all(|k| (a[k] as i32 - b[k] as i32).abs() <= 2);
    let mut at = (0, 0);
    assert!(gpu_run_until(&mut c, 10, |c| {
        if !c.desktop.windows.iter().any(|w| matches!(w.app, AppKind::External(_))) {
            return false;
        }
        let r = ext_rect(c);
        at = (r.x as i32 + ext_pad() as i32, r.y as i32 + title_h() as i32);
        near(gpu_px(c, at.0 + 100, at.1 + 100), [220, 40, 40])
    }), "red never appeared");
    gpu_save(&mut c, "gpu-test-client.png");
    assert!(near(gpu_px(&mut c, at.0 + 220, at.1 + 100), [40, 80, 220]), "{:?}", gpu_px(&mut c, at.0 + 220, at.1 + 100));
    assert!(near(gpu_px(&mut c, at.0 + 8, at.1 + 8), [40, 220, 80]), "the top-left square is at the top left: {:?}", gpu_px(&mut c, at.0 + 8, at.1 + 8));
    // outside the window is the desktop, and the rounded bottom corner is not client colour
    assert!(!near(gpu_px(&mut c, at.0 + 302, at.1 + 197), [40, 80, 220]));
    c.pointer_move((at.0 + 100) as f32, (at.1 + 60) as f32);
    assert!(gpu_run_until(&mut c, 5, |_| cl.has("POINTER_ENTER 100.0 60.0")), "lines: {:?}", cl.lines);
    log_line("[PASS] GPU path: shm client composited from its texture (colours and orientation exact), input unchanged");
    drop(cl);
    assert!(gpu_run_until(&mut c, 5, |c| c.desktop.externals.is_empty()), "window leaves when the client ends");
}

#[test]
fn gpu_clients_vulkan_and_x11_opengl_render_zero_copy() {
    let Some(mut c) = gpu_setup("gpuvk") else { return };
    if which("vkcube").is_err() {
        log_line("[SKIP] vkcube not installed");
        return;
    }
    // the colourful part of a frame: pixels that are neither the clear colour nor grey
    let drawn = |c: &mut Compositor| -> bool {
        if !c.desktop.externals.values().any(|e| e.pm.is_some()) {
            return false;
        }
        let r = ext_rect(c);
        let (w, frame) = (c.canvas.pm.width() as usize, c.read_gpu_frame().unwrap());
        let (x0, y0) = (r.x as usize + 20, r.y as usize + title_h() as usize + 20);
        let (x1, y1) = ((r.right() as usize).min(w) - 20, (r.bottom() as usize).min(frame.len() / 4 / w) - 20);
        let mut grey = 0;
        for y in (y0..y1).step_by(4) {
            for x in (x0..x1).step_by(4) {
                let p = &frame[(y * w + x) * 4..(y * w + x) * 4 + 3];
                // vkcube clears to a dark grey (51) and shades its cube in lighter greys
                if p[0] == p[1] && p[1] == p[2] && p[0] >= 45 {
                    grey += 1;
                }
            }
        }
        grey * 16 > (x1 - x0) * (y1 - y0) / 2
    };
    let wl = Client::spawn(
        {
            let mut cmd = Command::new("vkcube");
            cmd.args(["--wsi", "wayland"]);
            cmd
        },
        &c.socket_name,
    );
    assert!(gpu_run_until(&mut c, 30, drawn), "vulkan cube never showed; log={:?}", c.state.log);
    assert!(!c.state.log.iter().any(|l| l.contains("dmabuf rejected")), "{:?}", c.state.log);
    gpu_save(&mut c, "gpu-vkcube.png");
    log_line("[PASS] Vulkan (Wayland) client buffers imported and composited");
    // an app drawing all the time must not make the desktop draw itself again each time (the pointer would wait)
    gpu_run_until(&mut c, 2, |_| false);
    let (drawn_before, composed_before) = (c.frames_drawn, c.frames_composed);
    let picture = c.read_gpu_frame().unwrap();
    gpu_run_until(&mut c, 2, |_| false);
    // (`gpu_run_until` itself asks for one whole drawing)
    let (drawn_now, composed) = (c.frames_drawn - drawn_before, c.frames_composed - composed_before);
    log_line(&format!("[INFO] two seconds of vkcube: {composed} frames composed, {drawn_now} desktop drawings"));
    assert!(composed > 10 && drawn_now <= 12, "{composed} composed, {drawn_now} drawn");
    assert!(picture != c.read_gpu_frame().unwrap(), "the app's new frames reach the screen");
    // with a pointer plane, movement that changes nothing under the pointer draws nothing until it rests
    c.hw_cursor = true;
    let r = ext_rect(&c);
    c.pointer_move(r.x + 120.0, r.y + 12.0);
    gpu_run_until(&mut c, 1, |_| false);
    let before = c.frames_drawn;
    for k in 0..20 {
        c.pointer_move(r.x + 121.0 + k as f32, r.y + 12.0);
        c.pump();
        c.render_gpu(DT);
    }
    assert!(c.frames_drawn <= before + 1, "{} drawings for 20 movements", c.frames_drawn - before);
    std::thread::sleep(Duration::from_millis(70));
    let before = c.frames_drawn;
    c.render_gpu(DT);
    assert_eq!(c.frames_drawn, before + 1, "drawn once the pointer rests");
    log_line("[PASS] app frames and pointer movement leave the desktop's own drawing alone");
    drop(wl);
    assert!(gpu_run_until(&mut c, 10, |c| c.desktop.externals.is_empty()));
}

#[test]
fn gpu_fullscreen_client_is_offered_for_direct_scanout() {
    let Some(mut c) = gpu_setup("gpufs") else { return };
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let _cl = Client::spawn(Command::new(bin), &c.socket_name);
    assert!(gpu_run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())));
    let id = *c.desktop.externals.keys().next().unwrap();
    c.desktop.set_external_fullscreen(id, true);
    c.desktop.events.push(glass_shell::desktop::ShellEvent::Fullscreen { id, on: true, w: 1280, h: 800 });
    let ok = gpu_run_until(&mut c, 10, |c| c.desktop.direct_on(c.desktop.primary()) == Some(id));
    let e = &c.desktop.externals[&id];
    assert!(ok, "not direct: buffer {:?} scale {} popups {} windows {:?} direct_client {:?}", e.pm.as_ref().map(|p| (p.width(), p.height())), e.bscale, e.popups.len(), c.desktop.windows.iter().map(|w| (w.rect, w.fs_restore.is_some())).collect::<Vec<_>>(), c.desktop.fullscreen_direct_client());
    assert!(c.client_surface(id).is_some());
    log_line("[PASS] a fullscreen client is offered to the display for direct scanout");
}

/// A 1440p screen at a fractional scale: the window under test is one of Nacre's own (its pixels carry alpha), drawing at the
/// fractional scale as the installer does.
fn fractional_client(c: &mut Compositor, scale: f32, args: &[&str]) -> Client {
    c.desktop.settings.scale_auto = false;
    c.desktop.settings.ui_scale = scale;
    c.set_display(Default::default());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_glass-test-client"));
    cmd.args(["--fractional", "--app-id=glass-installer", "--size=600x400"]).args(args);
    Client::spawn(cmd, &c.socket_name)
}

#[test]
fn a_fractionally_scaled_fullscreen_window_is_the_screen_pixel_for_pixel() {
    let mut c = hidpi_compositor("frac", 1.25);
    c.desktop.kiosk = true;
    frames(&mut c, 3);
    let mut cl = fractional_client(&mut c, 1.25, &["--fullscreen"]);
    assert!(run_until(&mut c, 20, |c| c.desktop.fullscreen_direct().is_some_and(|p| (p.width(), p.height()) == (2560, 1440))), "client {:?} buffer {:?}", cl.lines, c.desktop.externals.values().next().map(|e| e.pm.as_ref().map(|p| (p.width(), p.height()))));
    assert!(cl.has("PREFERRED 1.25") && cl.has("BUFFER 2560 1440"), "{:?}", cl.lines);
    let e = c.desktop.externals.values().next().unwrap();
    assert_eq!(e.bscale, 1.25);
    let pm = c.desktop.fullscreen_direct().unwrap();
    let at = |x: u32, y: u32| pm.pixel(x, y).map(|p| [p.red(), p.green(), p.blue()]).unwrap();
    assert_eq!((at(10, 10), at(600, 1400), at(2500, 1400)), ([40, 220, 80], [220, 40, 40], [40, 80, 220]), "all of it is there, corner to corner");
    log_line("[PASS] CPU path: a fullscreen window at 125% is presented at the screen's own 2560x1440 pixels");
}

#[test]
fn a_fractionally_scaled_window_is_whole_and_follows_a_new_scale() {
    let mut c = hidpi_compositor("fracwin", 1.5);
    frames(&mut c, 3);
    let mut cl = fractional_client(&mut c, 1.5, &[]);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.as_ref().is_some_and(|p| p.width() == 900))), "{:?}", cl.lines);
    frames(&mut c, 8);
    let r = ext_rect(&c);
    assert_eq!((r.w as i32, r.h as i32), (600 + 2 * ext_pad() as i32, 400 + title_h() as i32 + ext_pad() as i32), "600x400 units, whatever the buffer's size");
    let (ox, oy) = (((r.x + ext_pad()) * 1.5).round() as i32, ((r.y + title_h()) * 1.5).round() as i32);
    assert_eq!(px(&c, ox + 10, oy + 10), [40, 220, 80, 255]);
    assert_eq!(px(&c, ox + 800, oy + 500), [40, 80, 220, 255], "the far side of the window shows");
    c.desktop.settings.ui_scale = 1.25;
    assert!(run_until(&mut c, 10, |c| c.desktop.externals.values().any(|e| e.bscale == 1.25 && e.pm.as_ref().is_some_and(|p| p.width() == 750))), "{:?}", cl.lines);
    assert!(cl.has("PREFERRED 1.25"));
    log_line("[PASS] CPU path: a fractionally scaled window is shown whole, and redraws when the scale changes");
}

#[test]
fn gpu_session_draws_our_own_apps_whole_windowed_and_directly_when_fullscreen() {
    let Some(mut c) = gpu_setup("gpufrac") else { return };
    c.resize(2560, 1440);
    let mut cl = fractional_client(&mut c, 1.5, &[]);
    let near = |a: [u8; 4], b: [u8; 3]| (0..3).all(|k| (a[k] as i32 - b[k] as i32).abs() <= 2);
    assert!(gpu_run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.as_ref().is_some_and(|p| p.width() == 900 && p.pixmap().is_some()))), "windowed: pixels, for the glass; {:?}", cl.lines);
    gpu_run_until(&mut c, 1, |_| false);
    let r = ext_rect(&c);
    let (ox, oy) = (((r.x + ext_pad()) * 1.5).round() as i32, ((r.y + title_h()) * 1.5).round() as i32);
    c.invalidate();
    c.render_gpu(DT);
    assert!(near(gpu_px(&mut c, ox + 10, oy + 10), [40, 220, 80]), "{:?}", gpu_px(&mut c, ox + 10, oy + 10));
    assert!(near(gpu_px(&mut c, ox + 800, oy + 500), [40, 80, 220]), "not just its top-left corner: {:?}", gpu_px(&mut c, ox + 800, oy + 500));
    gpu_save(&mut c, "gpu-glass-app-fractional.png");
    let id = *c.desktop.externals.keys().next().unwrap();
    c.desktop.set_external_fullscreen(id, true);
    c.desktop.events.push(glass_shell::desktop::ShellEvent::Fullscreen { id, on: true, w: c.desktop.w as u32, h: c.desktop.h as u32 });
    assert!(gpu_run_until(&mut c, 10, |c| c.desktop.direct_on(c.desktop.primary()) == Some(id) && c.desktop.externals[&id].pm.as_ref().is_some_and(|p| p.pixmap().is_none())), "fullscreen: the GPU takes the buffer, no copy; {:?}", cl.lines);
    // what the display is given then: the whole screen, not the window's size in units in one corner of it
    gpu_run_until(&mut c, 1, |_| false);
    let shown = c.read_direct_frame(id, (2560, 1440)).expect("direct frame");
    let at = |x: usize, y: usize| -> [u8; 4] { shown[(y * 2560 + x) * 4..][..4].try_into().unwrap() };
    assert!(near(at(10, 10), [40, 220, 80]), "{:?}", at(10, 10));
    assert!(near(at(600, 1400), [220, 40, 40]), "down to the bottom: {:?}", at(600, 1400));
    assert!(near(at(2550, 1430), [40, 80, 220]), "into the far corner: {:?}", at(2550, 1430));
    assert!(near(at(1270, 700), [220, 40, 40]) && near(at(1290, 700), [40, 80, 220]), "the halves meet in the middle");
    if let Ok(dir) = std::env::var("GLASS_E2E_OUT") {
        let mut pm = tiny_skia::Pixmap::new(2560, 1440).unwrap();
        pm.data_mut().copy_from_slice(&shown);
        pm.save_png(std::path::Path::new(&dir).join("gpu-direct-150-percent.png")).unwrap();
    }
    log_line("[PASS] GPU path: our own app is whole at 150% in a window, and fills the screen when fullscreen");
}

/// The real session's keyboard path into a sticky note (evdev codes through xkb), and the clipboard both ways
/// with real programs (wl-copy and wl-paste).
#[test]
fn sticky_note_keyboard_and_clipboard_in_the_session() {
    let mut c = setup("stickies");
    c.desktop.load_stickies();
    let tap = |c: &mut Compositor, code: u32| {
        c.key_event(code, true);
        c.key_event(code, false);
        frames(c, 1);
    };
    let chord = |c: &mut Compositor, modifier: u32, code: u32| {
        c.key_event(modifier, true);
        c.key_event(code, true);
        c.key_event(code, false);
        c.key_event(modifier, false);
        frames(c, 1);
    };
    const SUPER: u32 = 125;
    const CTRL: u32 = 29;
    const SHIFT: u32 = 42;
    frames(&mut c, 3);
    chord(&mut c, SUPER, 31); // Super+S
    frames(&mut c, 3);
    let id = c.desktop.editing_note().expect("Super+S makes a note and edits it");
    assert!(!c.desktop.launcher_open, "releasing Super after a shortcut opens nothing");
    chord(&mut c, SHIFT, 35); // H
    tap(&mut c, 23); // i
    tap(&mut c, 57); // space
    tap(&mut c, 2); // 1
    tap(&mut c, 14); // backspace
    assert_eq!(c.desktop.note_text(id).as_deref(), Some("Hi "));
    log_line("[PASS] keys reach the sticky note through the keymap (Super+S, shift, backspace)");

    // wl-paste reads what the note copied
    chord(&mut c, CTRL, 30); // Ctrl+A
    chord(&mut c, CTRL, 46); // Ctrl+C
    let mut paste = Client::spawn(program("wl-paste", &["--no-newline"]), &c.socket_name);
    assert!(run_until(&mut c, 10, |_| paste.has("Hi ")), "wl-paste got: {:?}", paste.lines);
    log_line("[PASS] text copied in a note is on the session clipboard (read by wl-paste)");

    // and the note pastes what another program copied
    let _copy = Client::spawn(program("wl-copy", &["--foreground", "from another app"]), &c.socket_name);
    chord(&mut c, CTRL, 107); // Ctrl+End
    // until wl-copy owns the clipboard a paste gives the note's own text back: take that back and try again
    let mut pasted = false;
    for _ in 0..40 {
        frames(&mut c, 20);
        chord(&mut c, CTRL, 47); // Ctrl+V
        frames(&mut c, 20);
        pasted = c.desktop.note_text(id).is_some_and(|t| t.contains("from another app"));
        if pasted {
            break;
        }
        chord(&mut c, CTRL, 44); // Ctrl+Z
    }
    assert!(pasted, "note text: {:?}", c.desktop.note_text(id));
    assert_eq!(c.desktop.note_text(id).as_deref(), Some("Hi from another app"));
    log_line("[PASS] Ctrl+V in a note pastes text copied by another program");

    tap(&mut c, 1); // Esc
    assert!(c.desktop.editing_note().is_none() && !c.desktop.note_wants_keys());
    frames(&mut c, 5);
    let saved = std::fs::read_to_string(glass_ui::settings::config_dir().join("notes.json")).expect("saved notes");
    assert!(saved.contains("Hi from another app"), "{saved}");
    save(&c, "sticky-note-session.png");
    log_line("[PASS] Esc finishes the note and it is saved");
}

fn program(name: &str, args: &[&str]) -> Command {
    let mut c = Command::new(name);
    c.args(args);
    c
}

/// The release build of one of Glass's applications (built here if it is missing).
fn glass_binary(name: &str) -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bin = root.join("target/release").join(name);
    if !bin.exists() {
        let ok = Command::new("cargo").args(["build", "--release", "-p", name]).current_dir(&root).status().map(|s| s.success()).unwrap_or(false);
        assert!(ok, "could not build {name}");
    }
    bin
}
/// Press and release a key, or a chord with one modifier.
fn press_keys(c: &mut Compositor, modifier: Option<u32>, code: u32) {
    if let Some(m) = modifier {
        c.key(m, true);
        frames(c, 1);
    }
    c.key(code, true);
    frames(c, 2);
    c.key(code, false);
    if let Some(m) = modifier {
        c.key(m, false);
    }
    frames(c, 2);
}

#[test]
fn reader_in_the_session() {
    let dir = std::env::temp_dir().join(format!("glass-e2e-reader-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let readme = dir.join("README.md");
    let body: String = (1..40).map(|i| format!("Line {i} of the document.\n\n")).collect();
    std::fs::write(&readme, format!("# Reading in Glass\n\nA **formatted** README with `code`, a list and a table.\n\n- [x] headings\n- [ ] more\n\n## Details\n\n{body}")).unwrap();
    let mut c = setup("reader");
    let mut cmd = Command::new(glass_binary("glass-reader"));
    cmd.arg(&readme);
    let _app = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.app_id == "glass-reader")), "Reader never mapped; log={:?}", c.state.log);
    assert!(run_until(&mut c, 10, |c| c.desktop.externals.values().any(|e| e.title == "README.md — Reader")));
    frames(&mut c, 30);
    log_line("[PASS] glass-reader opened the README in the session (app id and title)");
    save(&c, "reader-session.png");
    let r = ext_rect(&c);
    c.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
    frames(&mut c, 4);
    let before = c.canvas.pm.data().to_vec();
    c.wheel(8.0);
    assert!(run_until(&mut c, 10, |c| c.canvas.pm.data() != &before[..]), "the wheel scrolls the document");
    frames(&mut c, 20);
    // Ctrl+F, then type "39": the match is scrolled into view
    assert!(c.keyboard_goes_to_client());
    press_keys(&mut c, Some(29), 33);
    press_keys(&mut c, None, 4);
    press_keys(&mut c, None, 10);
    frames(&mut c, 40);
    save(&c, "reader-session-find.png");
    log_line("[PASS] wheel scrolling and Ctrl+F reach the Reader (screenshot)");
    // Ctrl+W closes the window
    press_keys(&mut c, Some(29), 17);
    assert!(run_until(&mut c, 15, |c| c.desktop.externals.is_empty()), "Ctrl+W closes it");
    log_line("[PASS] Ctrl+W closes the Reader");
}

/// Keys applications need reach the focused application; the desktop keeps working through its other shortcuts.
#[test]
fn application_keys_go_to_the_focused_application() {
    let mut c = setup("appkeys");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cl = Client::spawn(Command::new(bin), &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 10);
    assert!(c.keyboard_goes_to_client());
    let send = |c: &mut Compositor, mods: &[u32], key: u32| {
        for m in mods {
            c.key_event(*m, true);
        }
        c.key_event(key, true);
        c.key_event(key, false);
        for m in mods.iter().rev() {
            c.key_event(*m, false);
        }
        frames(c, 3);
    };
    let before = ext_rect(&c);
    // Ctrl+W, F1, F2, F3, F4, Alt+Left, Alt+Up
    for (mods, key) in [(vec![29u32], 17u32), (vec![], 59), (vec![], 60), (vec![], 61), (vec![], 62), (vec![56], 105), (vec![56], 103)] {
        send(&mut c, &mods, key);
    }
    assert!(run_until(&mut c, 5, |_| [17, 59, 60, 61, 62, 105, 103].iter().all(|k| cl.has(&format!("KEY {k} ")))), "{:?}", cl.lines);
    assert!(!c.desktop.launcher_open && !c.desktop.qs_open && c.desktop.dock_focus.is_none() && c.desktop.windows.iter().all(|w| !w.closing));
    assert_eq!(ext_rect(&c), before, "Alt+arrows no longer move a focused application's window");
    log_line("[PASS] Ctrl+W, F1-F4 and Alt+arrows reach the focused application");
    send(&mut c, &[125, 56], 106); // Super+Alt+Right
    assert!(ext_rect(&c).x > before.x, "Super+Alt+Right moves the window");
    send(&mut c, &[125], 20); // Super+T
    assert!(c.desktop.dock_focus.is_some(), "Super+T focuses the taskbar");
    send(&mut c, &[], 1); // Esc
    send(&mut c, &[56], 62); // Alt+F4
    assert!(run_until(&mut c, 10, |c| c.desktop.windows.iter().all(|w| w.closing) || c.desktop.windows.is_empty()), "Alt+F4 still closes");
    // with no application focused the old keys work again
    send(&mut c, &[], 62);
    assert!(c.desktop.qs_open, "F4 opens Quick Settings on the desktop");
    log_line("[PASS] Super+Alt+arrows, Super+T and Alt+F4 work; F4 still works on the bare desktop");
}

/// The editor as a real program: keys through the session's keymap, saving, VS Code shortcuts that the desktop used to
/// take, and the clipboard both ways.
#[test]
fn editor_in_the_session() {
    let dir = std::env::temp_dir().join(format!("glass-e2e-editor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("project/src")).unwrap();
    let file = dir.join("project/src/main.py");
    std::fs::write(&file, "def greet(name):\n    return name\n\nprint(greet(\"glass\"))\n").unwrap();
    let mut c = setup("editor");
    let mut cmd = Command::new(glass_binary("glass-editor"));
    cmd.arg(dir.join("project")).arg(&file);
    let mut app = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.app_id == "glass-editor")), "Editor never mapped; log={:?}", c.state.log);
    assert!(run_until(&mut c, 10, |c| c.desktop.externals.values().any(|e| e.title == "main.py — Editor")));
    frames(&mut c, 20);
    log_line("[PASS] glass-editor opened a folder and a file in the session");
    let wait_file = |c: &mut Compositor, want: &str| run_until(c, 10, |_| std::fs::read_to_string(&file).unwrap_or_default().contains(want));
    // type "# hi" on a new first line, then save
    press_keys(&mut c, Some(29), 28); // Ctrl+Enter: a line below the first
    for key in [35u32, 23] {
        press_keys(&mut c, None, key); // h i
    }
    press_keys(&mut c, Some(29), 53); // Ctrl+/ comments it out
    press_keys(&mut c, Some(29), 31); // Ctrl+S
    assert!(wait_file(&mut c, "    # hi\n"), "{:?}", std::fs::read_to_string(&file));
    log_line("[PASS] typing, Ctrl+/ and Ctrl+S reach the editor and change the file");
    // Alt+Down moves the line: the desktop no longer takes it
    let before = ext_rect(&c);
    press_keys(&mut c, Some(56), 108);
    press_keys(&mut c, Some(29), 31);
    assert!(wait_file(&mut c, "    return name\n    # hi\n"), "{:?}", std::fs::read_to_string(&file));
    assert_eq!(ext_rect(&c), before);
    log_line("[PASS] Alt+Down moves the line (the window stays put)");
    save(&c, "editor-session.png");
    // copy the line for another program, and paste another program's text
    press_keys(&mut c, Some(29), 46); // Ctrl+C with nothing selected: the line
    let mut paste = Client::spawn(program("wl-paste", &["--no-newline"]), &c.socket_name);
    assert!(run_until(&mut c, 10, |_| paste.has("# hi")), "wl-paste got {:?}", paste.lines);
    let _copy = Client::spawn(program("wl-copy", &["--foreground", "pasted_from_outside"]), &c.socket_name);
    let mut pasted = false;
    for _ in 0..30 {
        frames(&mut c, 20);
        press_keys(&mut c, Some(29), 47); // Ctrl+V
        press_keys(&mut c, Some(29), 31);
        frames(&mut c, 10);
        pasted = std::fs::read_to_string(&file).unwrap().contains("pasted_from_outside");
        if pasted {
            break;
        }
        press_keys(&mut c, Some(29), 44); // Ctrl+Z
    }
    assert!(pasted, "{:?}", std::fs::read_to_string(&file));
    log_line("[PASS] the clipboard works both ways between the editor and other programs");
    // the command palette over the file, for the record
    press_keys(&mut c, None, 59); // F1
    frames(&mut c, 30);
    save(&c, "editor-session-palette.png");
    press_keys(&mut c, None, 1); // Esc
    // Ctrl+W closes the tab, not the window; again (no tabs) closes the window
    press_keys(&mut c, Some(29), 17);
    assert!(run_until(&mut c, 10, |c| c.desktop.externals.values().any(|e| e.title == "project — Editor")), "{:?}", c.desktop.externals.values().map(|e| e.title.clone()).collect::<Vec<_>>());
    press_keys(&mut c, Some(29), 17);
    assert!(run_until(&mut c, 15, |c| c.desktop.externals.is_empty()), "the second Ctrl+W closes the window");
    log_line("[PASS] Ctrl+W closes the tab first, then the window");
    app.drain();
}

/// The calendar as a real program: a new event typed in the session is saved to disk.
#[test]
fn calendar_in_the_session() {
    let mut c = setup("calendar");
    let config = glass_ui::settings::config_dir();
    let cmd = Command::new(glass_binary("glass-calendar"));
    let _app = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.app_id == "glass-calendar")), "Calendar never mapped; log={:?}", c.state.log);
    frames(&mut c, 30);
    log_line("[PASS] glass-calendar opened in the session");
    press_keys(&mut c, None, 49); // N: new event
    for key in [20u32, 18, 31, 20] {
        press_keys(&mut c, None, key); // t e s t
    }
    frames(&mut c, 20);
    save(&c, "calendar-session-new-event.png");
    press_keys(&mut c, None, 28); // Enter
    let file = config.join("calendar/events.json");
    assert!(run_until(&mut c, 10, |_| std::fs::read_to_string(&file).is_ok_and(|t| t.contains("\"test\""))), "{:?}", std::fs::read_to_string(&file));
    frames(&mut c, 30);
    save(&c, "calendar-session.png");
    log_line("[PASS] an event typed in the session is saved");
    // a second copy refuses to run beside the first
    let second = Command::new(glass_binary("glass-calendar")).env("WAYLAND_DISPLAY", &c.socket_name).output().expect("run");
    assert!(second.status.success() && String::from_utf8_lossy(&second.stderr).contains("already open"), "{second:?}");
    press_keys(&mut c, Some(29), 17); // Ctrl+W
    assert!(run_until(&mut c, 15, |c| c.desktop.externals.is_empty()));
    log_line("[PASS] only one calendar runs at a time, and Ctrl+W closes it");
}

/// Many clients coming and going must leave nothing behind. Slow; run by hand:
/// `cargo test --release -p glass-compositor --test e2e -- --ignored soak --nocapture`
#[test]
#[ignore = "soak test"]
fn soak_client_churn() {
    let mut c = setup("soak");
    let count = |dir: &str| std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0);
    let rss_kb = || std::fs::read_to_string("/proc/self/status").unwrap().lines().find_map(|l| l.strip_prefix("VmRSS:")?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0);
    let mut round = |c: &mut Compositor| {
        let mut clients: Vec<Client> = (0..4).map(|_| Client::spawn(Command::new(env!("CARGO_BIN_EXE_glass-test-client")), &c.socket_name)).collect();
        assert!(run_until(c, 20, |c| c.desktop.externals.values().filter(|e| e.pm.is_some()).count() == 4), "clients did not all map");
        c.pointer_move(400.0, 300.0);
        c.pointer_button(true);
        c.pointer_button(false);
        clients.clear(); // killed
        assert!(run_until(c, 20, |c| c.desktop.externals.is_empty() && c.desktop.windows.is_empty()), "windows left over");
    };
    for _ in 0..10 {
        round(&mut c);
    }
    frames(&mut c, 30);
    let before = (count("/proc/self/fd"), count("/proc/self/task"), rss_kb());
    for _ in 0..60 {
        round(&mut c);
    }
    frames(&mut c, 30);
    let after = (count("/proc/self/fd"), count("/proc/self/task"), rss_kb());
    log_line(&format!("soak: 240 clients after warm-up; open files {} -> {}, threads {} -> {}, resident memory {} -> {} KiB, log {} lines", before.0, after.0, before.1, after.1, before.2, after.2, c.state.log.len()));
    assert!(after.0 <= before.0 + 4, "file descriptors leak");
    assert!(after.1 <= before.1 + 4, "threads leak");
    assert!(after.2 < before.2 + 40_000, "memory grows");
    assert!(c.state.log.len() <= glass_compositor::LOG_LINES);
}

/// The Markdown Editor as its own program: opened on a file like Files would, formatting and saving through the session.
#[test]
fn markdown_editor_in_the_session() {
    let dir = std::env::temp_dir().join(format!("glass-e2e-md-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("notes.md");
    std::fs::write(&file, "# Notes\n\nSome **bold** text, a [link](https://example.org) and a list:\n\n- one\n- two\n").unwrap();
    let mut c = setup("markdown");
    let mut cmd = Command::new(glass_binary("glass-markdown"));
    cmd.arg(&file);
    let _app = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.app_id == "glass-markdown")), "never mapped; log={:?}", c.state.log);
    assert!(run_until(&mut c, 10, |c| c.desktop.externals.values().any(|e| e.title == "notes.md — Markdown Editor")));
    frames(&mut c, 20);
    press_keys(&mut c, Some(29), 107); // Ctrl+End
    press_keys(&mut c, Some(29), 48); // Ctrl+B
    for key in [24u32, 49] {
        press_keys(&mut c, None, key); // o n
    }
    press_keys(&mut c, Some(29), 31); // Ctrl+S
    assert!(run_until(&mut c, 10, |_| std::fs::read_to_string(&file).unwrap_or_default().ends_with("**on**")), "{:?}", std::fs::read_to_string(&file));
    frames(&mut c, 30);
    save(&c, "markdown-session.png");
    log_line("[PASS] glass-markdown opened a file, Ctrl+B bolded the typing and Ctrl+S saved it");
}

/// Files as a real program in the session, driven with the pointer: double-click opens a folder; files are dragged onto
/// folders, into another Files window and into the editor.
#[test]
fn files_double_click_and_drag_in_the_session() {
    let root = std::env::temp_dir().join(format!("glass-e2e-clicks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (home, other) = (root.join("here"), root.join("there"));
    for d in ["Alpha", "Beta"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(home.join("move-me.txt"), "moved inside one window").unwrap();
    std::fs::write(home.join("send-me.txt"), "text for the editor").unwrap();
    unsafe { std::env::set_var("GLASS_FILES_HOME", &root) };
    let mut c = setup("clicks");
    c.resize(2300, 900);
    let start = |c: &mut Compositor, dir: &std::path::Path, n: usize| {
        let mut cmd = Command::new(glass_binary("glass-files"));
        cmd.arg(dir);
        let app = Client::spawn(cmd, &c.socket_name);
        assert!(run_until(c, 30, |c| c.desktop.externals.values().filter(|e| e.pm.is_some()).count() == n), "Files never mapped; log={:?}", c.state.log);
        frames(c, 30);
        app
    };
    let _first = start(&mut c, &home, 1);
    let place = |c: &mut Compositor, x: f32| {
        let w = c.desktop.windows.iter_mut().rev().find(|w| matches!(w.app, AppKind::External(_))).unwrap();
        (w.rect.x, w.rect.y) = (x, 40.0);
        frames(c, 20);
        let r = ext_rect(c);
        (r.x + ext_pad(), r.y + title_h())
    };
    let left = place(&mut c, 20.0);
    let _second = start(&mut c, &other, 2);
    let right = place(&mut c, 1180.0);
    // content coordinates of the first four rows, and of the empty part of a list
    let row = |win: (f32, f32), k: usize| (win.0 + 266.0, win.1 + 134.0 + k as f32 * 30.0);
    let (alpha, beta, move_me, send_me) = (0, 1, 2, 3);
    let titles = |c: &Compositor| c.desktop.externals.values().map(|e| e.title.clone()).collect::<Vec<_>>();
    let drag = |c: &mut Compositor, from: (f32, f32), to: (f32, f32), shot: &str| {
        c.pointer_move(from.0, from.1);
        frames(c, 4);
        c.pointer_button(true);
        frames(c, 4);
        for k in 1..=16 {
            let t = k as f32 / 16.0;
            c.pointer_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            frames(c, 3);
        }
        frames(c, 25);
        save(c, shot);
        c.pointer_button(false);
        frames(c, 10);
    };
    save(&c, "files-clicks-start.png");
    drag(&mut c, row(left, move_me), row(left, beta), "files-drag-inside.png");
    assert!(run_until(&mut c, 8, |_| home.join("Beta/move-me.txt").exists()), "drag onto a folder");
    log_line("[PASS] dragging a file onto a folder in the same window moves it");
    frames(&mut c, 40);
    // the list changed: send-me.txt moved up a row
    let empty_right = (right.0 + 600.0, right.1 + 400.0);
    drag(&mut c, row(left, send_me - 1), empty_right, "files-drag-between.png");
    assert!(run_until(&mut c, 10, |_| other.join("send-me.txt").exists() && !home.join("send-me.txt").exists()), "drag into the other window: {:?}", c.state.log);
    log_line("[PASS] dragging a file into another Files window moves it there");
    assert!(!c.desktop.dragging_files, "the drag is over");
    frames(&mut c, 40);
    // quick clicks, as a person double-clicks (each test frame is drawn on the CPU and takes tens of milliseconds)
    let target = row(left, alpha);
    c.pointer_move(target.0, target.1);
    frames(&mut c, 2);
    for _ in 0..2 {
        c.pointer_button(true);
        frames(&mut c, 1);
        c.pointer_button(false);
        frames(&mut c, 1);
    }
    assert!(run_until(&mut c, 8, |c| titles(c).iter().any(|t| t == "Files — Alpha")), "double-click: {:?}", titles(&c));
    log_line("[PASS] double-clicking a folder opens it");
    // and from Files into another application
    let mut editor = Command::new(glass_binary("glass-editor"));
    editor.arg(&root.join("there"));
    let _editor = Client::spawn(editor, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.app_id == "glass-editor")), "no editor");
    frames(&mut c, 30);
    let editor_at = place(&mut c, 1180.0);
    let file = row(left, 0);
    // back to Home in the left window, where Beta holds the moved file
    c.pointer_move(left.0 + 25.0, left.1 + 24.0);
    frames(&mut c, 3);
    c.pointer_button(true);
    frames(&mut c, 2);
    c.pointer_button(false);
    assert!(run_until(&mut c, 8, |c| titles(c).iter().any(|t| t == "Files — here")), "{:?}", titles(&c));
    frames(&mut c, 30);
    for _ in 0..2 {
        let b = row(left, beta);
        c.pointer_move(b.0, b.1);
        c.pointer_button(true);
        frames(&mut c, 1);
        c.pointer_button(false);
        frames(&mut c, 1);
    }
    assert!(run_until(&mut c, 8, |c| titles(c).iter().any(|t| t == "Files — Beta")), "{:?}", titles(&c));
    frames(&mut c, 30);
    drag(&mut c, file, (editor_at.0 + 600.0, editor_at.1 + 300.0), "files-drag-to-editor.png");
    assert!(run_until(&mut c, 10, |c| titles(c).iter().any(|t| t.contains("move-me.txt"))), "the editor opens what was dropped: {:?}", titles(&c));
    frames(&mut c, 30);
    save(&c, "files-drag-editor-opened.png");
    assert!(home.join("Beta/move-me.txt").exists(), "opening a file in another application leaves it where it is");
    log_line("[PASS] dragging a file onto the editor opens it there");
    let _ = std::fs::remove_dir_all(&root);
}

/// Glass run as a window on another desktop (here: this headless compositor), with Files inside it. Every click travels
/// host -> nested window -> Files.
#[test]
fn files_in_a_nested_session() {
    let home = std::env::temp_dir().join(format!("glass-e2e-nested-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    for d in ["Alpha", "Beta"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    std::fs::write(home.join("move-me.txt"), "x").unwrap();
    std::fs::write(home.join("Alpha/inside.txt"), "x").unwrap();
    let mut c = setup("nested");
    c.resize(1920, 1200);
    glass_binary("glass-files");
    let mut cmd = Command::new(glass_binary("glass-session"));
    cmd.args(["--cpu", "--socket", &format!("glass-e2e-inner-{}", std::process::id()), "--spawn"]).arg(glass_binary("glass-files")).arg(&home);
    cmd.env("GLASS_FILES_HOME", &home);
    let _session = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "the nested window never appeared; log={:?}", c.state.log);
    let start = Instant::now();
    run_until(&mut c, 8, |_| start.elapsed() > Duration::from_secs(5));
    let r = ext_rect(&c);
    let (ox, oy) = (r.x + ext_pad(), r.y + title_h());
    // points inside the nested desktop: the same places as in a single session
    let at = |x: f32, y: f32| (ox + x, oy + y);
    let wait = |c: &mut Compositor, ms: u64| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            frames(c, 1);
        }
    };
    let drag = |c: &mut Compositor, from: (f32, f32), to: (f32, f32)| {
        c.pointer_move(from.0, from.1);
        wait(c, 200);
        c.pointer_button(true);
        wait(c, 150);
        for k in 1..=10 {
            let t = k as f32 / 10.0;
            c.pointer_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            wait(c, 40);
        }
        wait(c, 300);
        c.pointer_button(false);
    };
    drag(&mut c, at(430.0, 272.0), at(416.0, 242.0));
    let moved = run_until(&mut c, 8, |_| home.join("Beta/move-me.txt").exists());
    wait(&mut c, 800);
    c.pointer_move(at(420.0, 212.0).0, at(420.0, 212.0).1);
    wait(&mut c, 200);
    for _ in 0..2 {
        c.pointer_button(true);
        wait(&mut c, 70);
        c.pointer_button(false);
        wait(&mut c, 90);
    }
    wait(&mut c, 1500);
    // inside Alpha now (if the double-click arrived): its only file is dragged onto Home in the sidebar
    drag(&mut c, at(430.0, 212.0), at(217.0, 193.0));
    let opened = run_until(&mut c, 8, |_| home.join("inside.txt").exists());
    save(&c, "nested-end.png");
    log_line(&format!("[{}] nested: dragging a file onto a folder moves it", if moved { "PASS" } else { "FAIL" }));
    log_line(&format!("[{}] nested: double-clicking a folder opens it, and dragging onto the sidebar works", if opened { "PASS" } else { "FAIL" }));
    let _ = std::fs::remove_dir_all(&home);
    assert!(moved && opened);
}

/// The mouse's side buttons reach the application under the pointer, and move through Settings on the desktop's own
/// window.
#[test]
fn side_buttons_reach_apps_and_the_desktop() {
    let mut c = setup("sidebuttons");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cl = Client::spawn(Command::new(bin), &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 10);
    let r = ext_rect(&c);
    c.pointer_move(r.x + 60.0, r.y + title_h() + 60.0);
    frames(&mut c, 3);
    for code in [0x113u32, 0x114, 0x116] {
        c.pointer_button_code(code, true);
        c.pointer_button_code(code, false);
        frames(&mut c, 2);
    }
    assert!(run_until(&mut c, 5, |_| [275, 276, 278].iter().all(|k| cl.has(&format!("BUTTON {k} ")))), "{:?}", cl.lines);
    c.desktop.open_app(AppKind::Settings);
    frames(&mut c, 10);
    let first = c.desktop.windows.last().unwrap().page;
    c.desktop.windows.last_mut().unwrap().page = first + 1;
    frames(&mut c, 4);
    let w = c.desktop.windows.last().unwrap().rect;
    c.pointer_move(w.x + w.w * 0.6, w.y + w.h * 0.5);
    let before = { cl.drain(); cl.lines.len() };
    c.pointer_button_code(0x113, true);
    c.pointer_button_code(0x113, false);
    frames(&mut c, 4);
    assert_eq!(c.desktop.windows.last().unwrap().page, first, "back in Settings");
    cl.drain();
    assert!(!cl.lines[before..].iter().any(|l| l.starts_with("BUTTON")), "the application behind is not told");
    log_line("[PASS] side buttons reach the application under the pointer and move through Settings");
}

/// Typing into a sticky note when Nacre runs as a window on another desktop (the way the owner runs it).
#[test]
fn notes_take_typing_in_a_nested_session() {
    let cfg = std::env::temp_dir().join(format!("glass-e2e-nestednotes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cfg);
    std::fs::create_dir_all(&cfg).unwrap();
    let mut c = setup("nestednotes");
    c.resize(1920, 1200);
    let mut cmd = Command::new(glass_binary("glass-session"));
    cmd.args(["--cpu", "--socket", &format!("glass-e2e-inner-notes-{}", std::process::id())]);
    cmd.env("GLASS_CONFIG_DIR", &cfg).env_remove("GLASS_NO_WIDGETS");
    let _session = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "the nested window never appeared");
    let wait = |c: &mut Compositor, ms: u64| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            frames(c, 1);
        }
    };
    wait(&mut c, 3000);
    assert!(c.keyboard_goes_to_client());
    let tap = |c: &mut Compositor, mods: &[u32], code: u32| {
        for m in mods {
            c.key(*m, true);
        }
        c.key(code, true);
        wait(c, 60);
        c.key(code, false);
        for m in mods.iter().rev() {
            c.key(*m, false);
        }
        wait(c, 60);
    };
    tap(&mut c, &[125], 31); // Super+S: a new note, ready for typing
    wait(&mut c, 600);
    tap(&mut c, &[42], 35); // H
    tap(&mut c, &[], 23); // i
    tap(&mut c, &[], 57); // space
    tap(&mut c, &[], 3); // 2
    tap(&mut c, &[], 28); // Enter
    tap(&mut c, &[], 45); // x
    tap(&mut c, &[], 14); // Backspace
    tap(&mut c, &[], 21); // y
    tap(&mut c, &[], 1); // Esc
    wait(&mut c, 800);
    save(&c, "nested-note-typed.png");
    let saved = std::fs::read_to_string(cfg.join("notes.json")).unwrap_or_default();
    assert!(saved.contains(r#""Hi 2\ny""#), "notes: {saved}");
    log_line("[PASS] nested: Super+S, typing, Enter, Backspace and Esc reach the sticky note");
    let _ = std::fs::remove_dir_all(&cfg);
}

/// A dark screen: the key or click that wakes it reaches no application.
#[test]
fn the_key_that_wakes_a_dark_screen_goes_nowhere() {
    let mut c = setup("wake");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let mut cl = Client::spawn(Command::new(bin), &c.socket_name);
    assert!(run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())), "no buffer; {:?}", cl.lines);
    frames(&mut c, 10);
    let r = ext_rect(&c);
    c.pointer_move(r.x + 50.0, r.y + title_h() + 50.0);
    frames(&mut c, 3);
    c.desktop.power.managed = true;
    c.desktop.turn_screen_off();
    frames(&mut c, 3);
    assert!(c.desktop.screen_off());
    assert_eq!(px(&c, 640, 400), [0, 0, 0, 255], "the screen is black");
    cl.drain();
    let before = cl.lines.len();
    c.key_event(30, true); // A
    c.key_event(30, false);
    frames(&mut c, 3);
    assert!(!c.desktop.screen_off(), "a key wakes it");
    cl.drain();
    assert!(!cl.lines[before..].iter().any(|l| l.starts_with("KEY 30 1") || l.starts_with("KEY 30 pressed")), "{:?}", &cl.lines[before..]);
    c.desktop.turn_screen_off();
    frames(&mut c, 3);
    c.pointer_button(true);
    c.pointer_button(false);
    frames(&mut c, 3);
    cl.drain();
    assert!(!c.desktop.screen_off() && !cl.lines[before..].iter().any(|l| l.starts_with("BUTTON 272 1") || l.starts_with("BUTTON 272 pressed")), "{:?}", &cl.lines[before..]);
    // afterwards input goes through as usual
    c.key_event(30, true);
    c.key_event(30, false);
    assert!(run_until(&mut c, 5, |_| cl.has("KEY 30 ")), "{:?}", cl.lines);
    log_line("[PASS] the waking key and click are used up; the next ones reach the application");
}

/// Shortcuts changed in Settings are what the keyboard does, including one recorded from real keys.
#[test]
fn changed_shortcuts_work_in_the_session() {
    use glass_ui::shortcuts::{keys_of, Combo};
    let mut c = setup("rebind");
    frames(&mut c, 3);
    const SUPER: u32 = 125;
    const CTRL: u32 = 29;
    const ALT: u32 = 56;
    const SHIFT: u32 = 42;
    let send = |c: &mut Compositor, mods: &[u32], key: u32| {
        for m in mods {
            c.key_event(*m, true);
        }
        c.key_event(key, true);
        c.key_event(key, false);
        for m in mods.iter().rev() {
            c.key_event(*m, false);
        }
        frames(c, 2);
    };
    // record Super+J for the launcher, as the settings page does
    c.desktop.recording = Some(("launcher".into(), false));
    send(&mut c, &[SUPER], 36);
    assert_eq!(keys_of(&c.desktop.settings.shortcuts, "launcher"), [Combo::parse("Super+J").unwrap()]);
    assert!(!c.desktop.launcher_open, "recording does not run anything");
    send(&mut c, &[SUPER], 36);
    assert!(c.desktop.launcher_open, "the new keys work");
    send(&mut c, &[], 1);
    send(&mut c, &[], 59); // F1 no longer
    assert!(!c.desktop.launcher_open);
    // tapping Super no longer opens it either
    c.key_event(SUPER, true);
    c.key_event(SUPER, false);
    frames(&mut c, 2);
    assert!(!c.desktop.launcher_open);
    // a Shift combination is named by the key, not by what Shift types
    c.desktop.recording = Some(("quick-settings".into(), false));
    send(&mut c, &[CTRL, ALT, SHIFT], 2);
    assert_eq!(keys_of(&c.desktop.settings.shortcuts, "quick-settings")[0].text(), "Ctrl+Alt+Shift+1");
    send(&mut c, &[CTRL, ALT, SHIFT], 2);
    assert!(c.desktop.qs_open);
    log_line("[PASS] recorded shortcuts replace the usual ones in the session");
}

/// The emoji picker's typing reaches a real application, in any script, and the keyboard layout comes back.
#[test]
fn text_from_the_picker_is_typed_into_an_application() {
    let dir = std::env::temp_dir().join(format!("glass-e2e-type-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("note.txt");
    std::fs::write(&file, "").unwrap();
    let mut c = setup("typing");
    let mut cmd = Command::new(glass_binary("glass-editor"));
    cmd.arg(&file);
    let _app = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.app_id == "glass-editor")), "no editor");
    frames(&mut c, 40);
    c.type_text("ok 😀 中é");
    frames(&mut c, 30);
    press_keys(&mut c, None, 30); // a: the usual layout is back
    frames(&mut c, 20);
    save(&c, "typed-emoji.png");
    press_keys(&mut c, Some(29), 31); // Ctrl+S
    assert!(run_until(&mut c, 10, |_| std::fs::read_to_string(&file).is_ok_and(|t| t.starts_with("ok 😀 中éa"))), "saved: {:?}", std::fs::read_to_string(&file));
    log_line("[PASS] emoji and other scripts are typed into a real application; the keyboard layout is restored");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Software window runs in the session (on the AUR tab, which reads nothing until something is typed).
#[test]
fn the_software_app_opens_in_the_session() {
    let mut c = setup("software");
    let mut cmd = Command::new(glass_binary("glass-software"));
    cmd.arg("--aur");
    let _app = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.app_id == "glass-software")), "no Software window");
    frames(&mut c, 40);
    save(&c, "software-session.png");
    log_line("[PASS] glass-software opens as a window in the session");
}

/// The print window opens in the session with a preview of the file it was given.
#[test]
fn the_print_window_opens_in_the_session() {
    let dir = std::env::temp_dir().join(format!("glass-e2e-print-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("letter.txt");
    std::fs::write(&file, "Dear reader,\n\nThis letter is shown in the print window.\n").unwrap();
    let mut c = setup("print");
    let mut cmd = Command::new(glass_binary("glass-print"));
    cmd.arg(&file);
    let _app = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.app_id == "glass-print")), "no print window");
    frames(&mut c, 60);
    save(&c, "print-session.png");
    log_line("[PASS] glass-print opens as a window in the session");
    let _ = std::fs::remove_dir_all(dir);
}

/// Claude Studio runs in the session around a stand-in for the `claude` command.
#[test]
fn claude_studio_opens_in_the_session() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("glass-e2e-claude-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fake = dir.join("stand-in");
    std::fs::write(&fake, "#!/bin/sh\n[ \"$1\" = auth ] && { echo '{\"loggedIn\": true}'; exit; }\necho 'a stand-in session'; exec cat\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut c = setup("claude");
    let mut cmd = Command::new(glass_binary("glass-claude"));
    cmd.arg(&dir).env("GLASS_CLAUDE_COMMAND", &fake).env("CLAUDE_CONFIG_DIR", dir.join("claude")).env("GLASS_CONFIG_DIR", dir.join("config"));
    let _app = Client::spawn(cmd, &c.socket_name);
    assert!(run_until(&mut c, 30, |c| c.desktop.externals.values().any(|e| e.pm.is_some() && e.app_id == "glass-claude")), "no Claude Studio window");
    frames(&mut c, 60);
    save(&c, "claude-session.png");
    log_line("[PASS] glass-claude opens as a window in the session");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_clipboard_keeps_every_form_survives_its_app_and_remembers_ten() {
    use glass_shell::desktop::clip_ui::ClipKind;
    use glass_shell::desktop::ShellEvent;
    use std::io::{Read, Write};
    let (Ok(copy), Ok(paste)) = (which("wl-copy"), which("wl-paste")) else {
        eprintln!("skipping: wl-clipboard not installed");
        return;
    };
    let mut c = setup("history");
    let sock = c.socket_name.clone();
    let copier = |kind: &str, data: &[u8]| {
        let mut child = Command::new(&copy).args(["--foreground", "--type", kind]).env("WAYLAND_DISPLAY", &sock).env_remove("DISPLAY").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("wl-copy");
        // on a thread: wl-copy talks to the compositor (this thread) before it has read everything
        let (mut input, data) = (child.stdin.take().unwrap(), data.to_vec());
        std::thread::spawn(move || {
            let _ = input.write_all(&data);
        });
        child
    };
    let pasted = |c: &mut Compositor, kind: &str| -> Vec<u8> {
        let mut p = Command::new(&paste).args(["--no-newline", "--type", kind]).env("WAYLAND_DISPLAY", &sock).env_remove("DISPLAY").stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("wl-paste");
        let mut out = p.stdout.take().unwrap();
        let reading = std::thread::spawn(move || {
            let mut b = vec![];
            let _ = out.read_to_end(&mut b);
            b
        });
        run_until(c, 8, |_| p.try_wait().unwrap().is_some());
        let _ = p.kill();
        let _ = p.wait();
        reading.join().unwrap()
    };
    // a picture, large enough to need many writes
    let mut pm = tiny_skia::Pixmap::new(900, 600).unwrap();
    let mut seed = 0x1234_5678u32;
    for px in pm.data_mut().chunks_exact_mut(4) {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let b = seed.to_le_bytes();
        px.copy_from_slice(&[b[0], b[1], b[2], 255]);
    }
    let png = pm.encode_png().unwrap();
    assert!(png.len() > 200_000, "{}", png.len());
    let mut app = copier("image/png", &png);
    assert!(run_until(&mut c, 10, |c| c.desktop.clips.len() == 1), "not remembered; log={:?}", c.state.log);
    assert!(matches!(&c.desktop.clips[0].kind, ClipKind::Image(Some(_), 900, 600)), "{:?}", c.desktop.clips[0].kind);
    assert_eq!(pasted(&mut c, "image/png"), png);
    // the application goes away: what it copied can still be pasted
    app.kill().unwrap();
    app.wait().unwrap();
    frames(&mut c, 120);
    assert_eq!(pasted(&mut c, "image/png"), png, "kept after its app closed; log={:?}", c.state.log);
    log_line("[PASS] a copied picture is remembered with a preview, pastes byte for byte, and survives its app closing");
    // an application's own format, as web apps use
    let own: Vec<u8> = (0..5000u32).flat_map(|v| v.to_le_bytes()).collect();
    let mut app = copier("application/x-nacre-test-slides", &own);
    assert!(run_until(&mut c, 10, |c| c.desktop.clips.len() == 2), "{:?}", c.state.log);
    assert!(matches!(&c.desktop.clips[0].kind, ClipKind::Other(_)));
    app.kill().unwrap();
    app.wait().unwrap();
    frames(&mut c, 120);
    assert_eq!(pasted(&mut c, "application/x-nacre-test-slides"), own);
    log_line("[PASS] an application's own clipboard format travels unchanged");
    // twelve copies: the last ten are remembered, newest first
    let mut apps = vec![];
    for k in 0..12 {
        apps.push(copier("text/plain;charset=utf-8", format!("copy number {k}").as_bytes()));
        let want = format!("copy number {k}");
        assert!(run_until(&mut c, 10, |c| matches!(c.desktop.clips.first().map(|x| &x.kind), Some(ClipKind::Text(t)) if *t == want)), "{k}: {:?}", c.state.log);
    }
    assert_eq!(c.desktop.clips.len(), 10);
    // an older one is put back
    let old = c.desktop.clips.iter().find(|x| matches!(&x.kind, ClipKind::Text(t) if t == "copy number 5")).unwrap().id;
    c.desktop.events.push(ShellEvent::UseClip(old));
    frames(&mut c, 30);
    assert_eq!(pasted(&mut c, "text/plain;charset=utf-8"), b"copy number 5");
    assert_eq!(c.desktop.clips[0].id, old);
    // the window shows them
    c.desktop.open_clipboard();
    frames(&mut c, 60);
    assert!(c.desktop.clip_row_rect(0).is_some());
    save(&c, "clipboard-history.png");
    log_line("[PASS] the last ten copies are listed and any of them can be put back");
    // the desktop's own copies join the list
    c.desktop.events.push(ShellEvent::SetClipboard("from the desktop".into()));
    frames(&mut c, 20);
    assert!(matches!(&c.desktop.clips[0].kind, ClipKind::Text(t) if t == "from the desktop") && c.desktop.clips.len() == 10);
    assert_eq!(pasted(&mut c, "text/plain"), b"from the desktop");
    // forgetting all of it empties the clipboard too
    c.desktop.events.push(ShellEvent::ForgetClips(None));
    frames(&mut c, 30);
    assert!(c.desktop.clips.is_empty() && pasted(&mut c, "text/plain").is_empty());
    log_line("[PASS] clearing the history clears the clipboard");
    for mut a in apps {
        let _ = a.kill();
        let _ = a.wait();
    }
}

#[test]
fn x11_and_wayland_apps_paste_from_each_other() {
    let gtk = Command::new("python3").args(["-c", "import gi; gi.require_version('Gtk','3.0'); from gi.repository import Gtk"]).status().is_ok_and(|s| s.success());
    let (Ok(copy), Ok(paste), true) = (which("wl-copy"), which("wl-paste"), gtk && which("Xwayland").is_ok()) else {
        eprintln!("skipping: Xwayland, GTK 3 for Python or wl-clipboard missing");
        return;
    };
    let mut c = setup("xclip");
    let display = c.enable_xwayland().expect("Xwayland starts");
    assert!(run_until(&mut c, 20, |c| c.state.log.iter().any(|l| l.contains("window manager started"))), "{:?}", c.state.log);
    let x11 = |mode: &str| {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/x11_clipboard.py");
        let mut cmd = Command::new("python3");
        cmd.arg(script).arg(mode).env("DISPLAY", format!(":{display}")).env("GDK_BACKEND", "x11").env_remove("WAYLAND_DISPLAY").env("NO_AT_BRIDGE", "1").stdout(Stdio::piped()).stderr(Stdio::inherit());
        let mut child = cmd.spawn().expect("python3");
        let out = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(l);
            }
        });
        (child, rx)
    };
    // X11 copies a picture; a Wayland program pastes it
    let (mut child, rx) = x11("copy");
    let mut said = String::new();
    assert!(run_until(&mut c, 20, |_| { said = rx.try_recv().unwrap_or(said.clone()); said == "COPIED" }), "{:?}", c.state.log);
    assert!(run_until(&mut c, 10, |c| !c.desktop.clips.is_empty()), "the X11 copy is remembered: {:?}", c.state.log);
    let mut p = Command::new(&paste).args(["--type", "image/png"]).env("WAYLAND_DISPLAY", &c.socket_name).env_remove("DISPLAY").stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut out = p.stdout.take().unwrap();
    let reading = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = std::io::Read::read_to_end(&mut out, &mut b);
        b
    });
    run_until(&mut c, 10, |_| p.try_wait().unwrap().is_some());
    let _ = p.kill();
    let got = reading.join().unwrap();
    assert!(got.starts_with(b"\x89PNG"), "{} bytes; {:?}", got.len(), c.state.log);
    log_line("[PASS] a picture copied in an X11 application pastes into a Wayland one");
    let _ = child.kill();
    let _ = child.wait();
    frames(&mut c, 60);
    // Wayland copies text; an X11 program pastes it
    let mut w = Command::new(&copy).args(["--foreground", "from wayland to x11"]).env("WAYLAND_DISPLAY", &c.socket_name).env_remove("DISPLAY").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    frames(&mut c, 40);
    let (mut child, rx) = x11("paste");
    let mut said = String::new();
    assert!(run_until(&mut c, 20, |_| { said = rx.try_recv().unwrap_or(said.clone()); said.starts_with("PASTED") }), "{:?}", c.state.log);
    assert_eq!(said, "PASTED from wayland to x11");
    log_line("[PASS] text copied in a Wayland application pastes into an X11 one");
    let _ = child.kill();
    let _ = child.wait();
    let _ = w.kill();
    let _ = w.wait();
}

#[test]
fn an_x11_app_that_sizes_itself_settles_at_that_size() {
    if which("Xwayland").is_err() || Command::new("python3").args(["-c", "import tkinter"]).status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("skipping: Xwayland or python3-tk missing");
        return;
    }
    let mut c = setup("x11size");
    let display = c.enable_xwayland().expect("Xwayland starts");
    assert!(run_until(&mut c, 20, |c| c.state.log.iter().any(|l| l.contains("window manager started"))), "{:?}", c.state.log);
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/x11_client.py");
    let mut child = Command::new("python3").arg(script).arg("--resize").env("DISPLAY", format!(":{display}")).env_remove("WAYLAND_DISPLAY").stdout(Stdio::null()).spawn().expect("python3");
    let size = |c: &Compositor| c.desktop.windows.iter().rev().find(|w| matches!(w.app, AppKind::External(_))).map(|w| glass_shell::desktop::ext_size(w.rect));
    assert!(run_until(&mut c, 20, |c| size(c) == Some((460, 330))), "never reached the last size: {:?}", size(&c));
    // and stays there: nothing pulls it back and forth
    let mut seen = std::collections::BTreeSet::new();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) {
        frames(&mut c, 3);
        seen.extend(size(&c));
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [(460, 330)]);
    log_line("[PASS] an X11 application that resizes itself (as VLC does) ends at its size and stays there");
    let _ = child.kill();
    let _ = child.wait();
}

/// By hand: what drawing and composing the desktop cost on this computer's graphics card, with Settings open.
#[test]
#[ignore]
fn bench_desktop_frame_cost() {
    let Some(mut c) = gpu_setup("gpubench") else { return };
    if let Some((w, h)) = std::env::var("GLASS_BENCH_SIZE").ok().and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))) {
        c.resize(w, h);
    }
    if let Some(q) = std::env::var("GLASS_BENCH_GLASS").ok().and_then(|v| v.parse().ok()) {
        c.desktop.settings.glass_quality = q;
    }
    if std::env::var_os("GLASS_BENCH_BARE").is_none() {
        c.desktop.open_app(AppKind::Settings);
    }
    gpu_run_until(&mut c, 3, |_| false);
    c.times = Default::default();
    let n: usize = std::env::var("GLASS_BENCH_N").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    for k in 0..n {
        c.invalidate();
        c.pointer_move(400.0 + (k % 40) as f32 * 9.0, 300.0);
        c.pump();
        c.render_gpu(DT);
        c.pointer_shown();
    }
    println!("layers (all, with pixels, MB, client surfaces): {:?}", c.layer_summary());
    let mut t = std::mem::take(&mut c.times);
    t.force_roll();
    println!("{}x{}:\n{}", c.canvas.pm.width(), c.canvas.pm.height(), t.report.join("\n"));
}

#[test]
fn an_idle_compositor_sleeps_until_something_wakes_it() {
    let mut c = setup("sleepy");
    for _ in 0..30 {
        c.pump();
        c.render_frame(16.0);
    }
    let ms = |c: &Compositor, busy| c.sleep_for(busy).as_millis();
    assert_eq!(ms(&c, true), 0, "a screen waiting for drawing does not sleep");
    c.invalidate();
    assert_eq!(ms(&c, false), 3, "something to draw: look again soon");
    for _ in 0..40 {
        c.pump();
        c.render_frame(16.0);
    }
    assert_eq!(ms(&c, false), 25, "nothing to do: sleep until woken (or 25 ms for its own timers)");
    assert_eq!(c.wake_fds().len(), 3, "clients, helpers and new connections wake it");
}

/// By hand: what moving a window costs each frame on this computer's graphics card, with an app's window and Settings.
#[test]
#[ignore]
fn bench_window_drag() {
    let Some(mut c) = gpu_setup("gpudrag") else { return };
    if let Some((w, h)) = std::env::var("GLASS_BENCH_SIZE").ok().and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))) {
        c.resize(w, h);
    }
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let _cl = Client::spawn(Command::new(bin), &c.socket_name);
    assert!(gpu_run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())));
    let only_app = std::env::var_os("GLASS_BENCH_BARE").is_some();
    if !only_app {
        c.desktop.open_app(AppKind::Settings);
    }
    gpu_run_until(&mut c, 3, |_| false);
    for (name, external) in [("an app's window", true), ("the Settings window", false)] {
        if only_app && !external {
            continue;
        }
        let win = c.desktop.windows.iter().rev().find(|w| matches!(w.app, AppKind::External(_)) == external && !w.closing).unwrap().rect;
        let (x, y) = (win.x + win.w / 2.0, win.y + 10.0);
        c.pointer_move(x, y);
        c.pump();
        c.render_gpu(DT);
        c.pointer_button(true);
        c.times = Default::default();
        for k in 0..200 {
            c.pointer_move(x + (k as f32 * 3.0) % 400.0, y + (k as f32 * 2.0) % 200.0);
            c.pump();
            c.render_gpu(DT);
            c.pointer_shown();
        }
        c.pointer_button(false);
        let mut t = std::mem::take(&mut c.times);
        t.force_roll();
        println!("{}x{}, moving {name}:\n{}", c.canvas.pm.width(), c.canvas.pm.height(), t.report.join("\n"));
        c.render_gpu(DT);
    }
}

#[test]
fn print_takes_the_whole_screen_and_super_shift_s_an_area_and_both_are_saved_and_copied() {
    let pictures = std::env::temp_dir().join(format!("nacre-shots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&pictures);
    // SAFETY: the one test that reads this variable
    unsafe { std::env::set_var("XDG_PICTURES_DIR", &pictures) };
    let mut c = setup("snipping");
    let step = |c: &mut Compositor| {
        c.pump();
        c.render_frame(16.0);
        c.invalidate();
        c.render_frame(16.0);
    };
    // (the wallpaper arrives a moment after the first frames)
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(10) {
        step(&mut c);
        if c.canvas.pm.data().iter().step_by(4).filter(|v| **v > 40).count() > 20_000 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let (w, h) = (c.canvas.pm.width(), c.canvas.pm.height());
    let png_size = |dir: &std::path::Path| -> Vec<(u32, u32)> {
        let mut v: Vec<_> = std::fs::read_dir(dir).map(|d| d.flatten().filter_map(|e| tiny_skia::Pixmap::load_png(e.path()).ok().map(|p| (p.width(), p.height()))).collect()).unwrap_or_default();
        v.sort();
        v
    };
    // Print: the whole screen at once
    c.key_event(99, true);
    c.key_event(99, false);
    assert_eq!(c.take_screenshot_request(), Some(glass_compositor::ShotKind::Whole));
    let frame = c.canvas.pm.data().to_vec();
    c.deliver_shot(glass_compositor::ShotKind::Whole, w, h, &frame);
    assert_eq!(png_size(&pictures), [(w, h)], "the whole screen is in Pictures");
    assert!(!c.desktop.clips.is_empty(), "and on the clipboard (Super+V shows it)");
    // Super+Shift+S: the screen freezes and an area is dragged out
    for (code, down) in [(125, true), (42, true), (31, true), (31, false), (42, false), (125, false)] {
        c.key_event(code, down);
    }
    assert_eq!(c.take_screenshot_request(), Some(glass_compositor::ShotKind::Choose));
    c.deliver_shot(glass_compositor::ShotKind::Choose, w, h, &frame);
    step(&mut c);
    assert!(c.desktop.snip_open() && c.desktop.input_captured(), "the overlay owns the keyboard and pointer");
    let k = c.desktop.scale;
    assert!(frame.iter().step_by(4).filter(|v| **v > 40).count() > 20_000, "the frozen screen shows the desktop, not black");
    c.pointer_move(560.0 * k, 180.0 * k);
    step(&mut c);
    c.pointer_button(true);
    step(&mut c);
    c.pointer_move(800.0 * k, 330.0 * k);
    step(&mut c);
    assert!(c.desktop.snip_open(), "still choosing while the button is down");
    {
        // away from the choice the screen is dimmed
        let mean = |d: &[u8]| -> f32 {
            let mut sum = 0u64;
            let mut n = 0u64;
            for y in (420..700).step_by(3) {
                for x in (0..400).step_by(3) {
                    let i = ((y * w + x) * 4) as usize;
                    sum += d[i] as u64 + d[i + 1] as u64 + d[i + 2] as u64;
                    n += 3;
                }
            }
            sum as f32 / n as f32
        };
        let (before, now) = (mean(&frame), mean(c.canvas.pm.data()));
        assert!(now < before * 0.8, "dimmed: {before} -> {now}");
    }
    if let Ok(dir) = std::env::var("GLASS_E2E_OUT") {
        std::fs::create_dir_all(&dir).ok();
        c.canvas.pm.save_png(std::path::Path::new(&dir).join("snip-overlay.png")).ok();
    }
    c.pointer_button(false);
    step(&mut c);
    step(&mut c);
    assert!(!c.desktop.snip_open());
    let want = ((240.0 * k).round() as u32, (150.0 * k).round() as u32);
    assert!(tiny_skia::Pixmap::load_png(std::fs::read_dir(&pictures).unwrap().flatten().map(|e| e.path()).find(|p| tiny_skia::Pixmap::load_png(p).is_ok_and(|m| m.width() == want.0)).unwrap()).unwrap().data().iter().step_by(4).filter(|v| **v > 40).count() > 1000, "the kept area holds the desktop's picture");
    let got = png_size(&pictures);
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.iter().any(|s| s.0.abs_diff(want.0) <= 1 && s.1.abs_diff(want.1) <= 1), "{got:?} has the 240x150 area (scaled {want:?})");
    assert!(c.desktop.clips.len() >= 2, "the area is on the clipboard too");
    // the Window and Screen choices
    c.desktop.open_app(AppKind::Settings);
    for _ in 0..30 {
        step(&mut c);
        std::thread::sleep(Duration::from_millis(10));
    }
    let win = c.desktop.windows.iter().rev().find(|w| w.app == AppKind::Settings).unwrap().rect;
    let frame2 = c.canvas.pm.data().to_vec();
    c.deliver_shot(glass_compositor::ShotKind::Choose, w, h, &frame2);
    step(&mut c);
    c.pointer_move(610.0 * k, 44.0 * k);
    step(&mut c);
    c.pointer_button(true);
    step(&mut c);
    c.pointer_button(false);
    step(&mut c);
    c.pointer_move((win.x + win.w / 2.0) * k, (win.y + win.h / 2.0) * k);
    step(&mut c);
    c.pointer_button(true);
    step(&mut c);
    c.pointer_button(false);
    step(&mut c);
    step(&mut c);
    assert!(!c.desktop.snip_open(), "a click on a window keeps that window");
    let sizes = png_size(&pictures);
    assert_eq!(sizes.len(), 3, "{sizes:?}");
    let (ww, wh) = ((win.w * k).round() as u32, (win.h * k).round() as u32);
    assert!(sizes.iter().any(|s| s.0.abs_diff(ww) <= 1 && s.1.abs_diff(wh) <= 1), "{sizes:?} has the window {ww}x{wh}");
    c.deliver_shot(glass_compositor::ShotKind::Choose, w, h, &frame2);
    step(&mut c);
    c.pointer_move(710.0 * k, 44.0 * k);
    step(&mut c);
    c.pointer_button(true);
    step(&mut c);
    c.pointer_button(false);
    step(&mut c);
    c.pointer_move(500.0 * k, 400.0 * k);
    step(&mut c);
    c.pointer_button(true);
    step(&mut c);
    c.pointer_button(false);
    step(&mut c);
    step(&mut c);
    assert!(!c.desktop.snip_open() && png_size(&pictures).contains(&(w, h)), "a click on Screen keeps the whole screen");
    // Escape leaves without keeping anything
    c.deliver_shot(glass_compositor::ShotKind::Choose, w, h, &frame);
    step(&mut c);
    c.desktop.key_escape();
    step(&mut c);
    assert!(!c.desktop.snip_open() && png_size(&pictures).len() == 4);
    let _ = std::fs::remove_dir_all(&pictures);
}

#[test]
fn gpu_snipping_freezes_the_composed_screen_and_keeps_the_chosen_area() {
    let Some(mut c) = gpu_setup("gpusnip") else { return };
    let pictures = std::env::temp_dir().join(format!("nacre-gpushots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&pictures);
    // SAFETY: tests that read this variable run one at a time
    unsafe { std::env::set_var("XDG_PICTURES_DIR", &pictures) };
    assert!(gpu_run_until(&mut c, 10, |c| c.frames_drawn > 10));
    let (w, h) = (c.canvas.pm.width(), c.canvas.pm.height());
    let frame = c.read_gpu_frame().unwrap();
    let lit = |d: &[u8]| d.iter().step_by(4).filter(|v| **v > 40).count();
    assert!(lit(&frame) > 20_000, "the composed screen is not black");
    c.deliver_shot(glass_compositor::ShotKind::Choose, w, h, &frame);
    let k = c.desktop.scale;
    let run = |c: &mut Compositor| {
        gpu_run_until(c, 1, |_| false);
    };
    run(&mut c);
    assert!(c.desktop.snip_open());
    let before = lit(&frame);
    c.pointer_move(560.0 * k, 180.0 * k);
    run(&mut c);
    c.pointer_button(true);
    run(&mut c);
    c.pointer_move(800.0 * k, 330.0 * k);
    run(&mut c);
    // the GPU's picture shows the dimming over the frozen screen (fewer bright pixels than before) and the toolbar
    assert!(lit(&c.read_gpu_frame().unwrap()) < before, "dimmed on the GPU path too");
    c.pointer_button(false);
    run(&mut c);
    run(&mut c);
    assert!(!c.desktop.snip_open());
    let kept: Vec<_> = std::fs::read_dir(&pictures).unwrap().flatten().filter_map(|e| tiny_skia::Pixmap::load_png(e.path()).ok()).collect();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].width().abs_diff((240.0 * k).round() as u32) <= 1 && lit(kept[0].data()) > 1000, "{}x{}", kept[0].width(), kept[0].height());
    let _ = std::fs::remove_dir_all(&pictures);
}

/// By hand: the same desktop drawn with the blur as first written and with the cheaper one; prints how far apart they are.
#[test]
#[ignore]
fn compare_blurs() {
    let out = std::env::var("GLASS_BLUR_OUT").unwrap_or_default();
    let Some(mut c) = gpu_setup("gpublur") else { return };
    c.desktop.open_app(AppKind::Settings);
    gpu_run_until(&mut c, 3, |_| false);
    let f = c.read_gpu_frame().unwrap();
    if !out.is_empty() {
        let (w, h) = (c.canvas.pm.width(), c.canvas.pm.height());
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        pm.data_mut().copy_from_slice(&f);
        pm.save_png(&out).unwrap();
    }
}

#[test]
fn super_alt_r_records_the_screen_into_a_video_and_again_stops_it() {
    if !glass_compositor::record::available() {
        eprintln!("[SKIP] ffmpeg is not installed");
        return;
    }
    let videos = std::env::temp_dir().join(format!("nacre-videos-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&videos);
    // SAFETY: the one test that reads this variable
    unsafe { std::env::set_var("XDG_VIDEOS_DIR", &videos) };
    let mut c = setup("recording");
    for _ in 0..5 {
        c.pump();
        c.render_frame(16.0);
    }
    let (w, h) = (c.canvas.pm.width(), c.canvas.pm.height());
    let chord = |c: &mut Compositor| {
        for (code, down) in [(125, true), (56, true), (19, true), (19, false), (56, false), (125, false)] {
            c.key_event(code, down);
        }
        c.pump();
    };
    chord(&mut c);
    assert!(c.recording(), "Super+Alt+R starts a recording");
    assert!(c.desktop.recording_secs.is_some(), "and the screen says so");
    let frame = c.canvas.pm.data().to_vec();
    for _ in 0..12 {
        while !c.recording_due() {
            std::thread::sleep(Duration::from_millis(2));
        }
        c.record_frame(w, h, &frame);
    }
    std::thread::sleep(Duration::from_millis(250));
    chord(&mut c);
    assert!(!c.recording() && c.desktop.recording_secs.is_none());
    let files: Vec<_> = std::fs::read_dir(&videos).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].extension().is_some_and(|e| e == "mp4") && std::fs::metadata(&files[0]).unwrap().len() > 1000);
    let _ = std::fs::remove_dir_all(&videos);
}

/// A glass pane over pixels that did not change takes its blur from the frame before, and looks exactly as if it had
/// been blurred again; a pane over something that changed is blurred again.
#[test]
fn gpu_glass_blur_is_reused_only_while_nothing_under_it_changes() {
    let Some(mut c) = gpu_setup("gpublurcache") else { return };
    c.desktop.settings.glass_quality = 1; // Full, whatever the automatic choice would be on this renderer
    c.desktop.open_app(AppKind::Settings);
    gpu_run_until(&mut c, 3, |_| false);
    // every frame composed whole (an unchanged frame would otherwise compose nothing at all)
    c.gpu().unwrap().scene.as_mut().unwrap().damage_on = false;
    let frame = |c: &mut Compositor| {
        c.invalidate();
        c.pump();
        c.render_gpu(DT);
        c.pointer_shown();
        let s = c.gpu().unwrap().scene.as_ref().unwrap();
        (s.glass_ops, s.blur_reused)
    };
    frame(&mut c);
    let (ops, reused) = frame(&mut c);
    assert!(ops > 0, "the desktop has glass");
    assert!(reused > 0, "an unchanged desktop reuses its blurs: {reused} of {ops}");
    let kept = c.read_gpu_frame().unwrap();
    c.gpu().unwrap().scene.as_mut().unwrap().blur_cache_on = false;
    let (_, none) = frame(&mut c);
    assert_eq!(none, 0);
    let fresh = c.read_gpu_frame().unwrap();
    let differ = kept.iter().zip(&fresh).filter(|(a, b)| a != b).count();
    assert_eq!(differ, 0, "reused blurs look exactly like blurring again ({differ} bytes differ)");
    c.gpu().unwrap().scene.as_mut().unwrap().blur_cache_on = true;
    frame(&mut c);
    frame(&mut c);
    // the wallpaper under every pane changes: nothing may be reused
    c.desktop.settings.dark_style = (c.desktop.settings.dark_style + 1) % 4;
    c.desktop.settings.light_style = (c.desktop.settings.light_style + 1) % 4;
    let (ops2, reused2) = frame(&mut c);
    assert_eq!(reused2, 0, "a new wallpaper is blurred again ({reused2} of {ops2} reused)");
    log_line(&format!("[PASS] GPU: {reused} of {ops} glass panes reuse their blur on an unchanged frame, pixel for pixel"));
}

/// Composing only what changed gives exactly the picture of composing everything, through a series of changes (a window
/// opens and moves, an app's window draws, the pointer hovers), and a small change composes a small region.
#[test]
fn gpu_composes_only_what_changed_and_the_picture_is_the_same() {
    let Some(mut c) = gpu_setup("gpudamage") else { return };
    c.desktop.settings.glass_quality = 1;
    let settle = |c: &mut Compositor| {
        // (changes made straight to the desktop's fields do not ask for a frame themselves)
        c.invalidate();
        for _ in 0..400 {
            c.pump();
            let r = c.render_gpu(DT);
            c.pointer_shown();
            if r == Some(false) || r.is_none() {
                // two quiet frames in a row
                c.pump();
                if c.render_gpu(DT).is_none_or(|a| !a) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let damage = |c: &mut Compositor| c.gpu().unwrap().scene.as_ref().unwrap().last_damage;
    let mut check = |c: &mut Compositor, what: &str| {
        settle(c);
        let partial = c.read_gpu_frame().unwrap();
        c.gpu().unwrap().scene.as_mut().unwrap().damage_on = false;
        c.invalidate();
        c.pump();
        c.render_gpu(DT);
        let whole = c.read_gpu_frame().unwrap();
        c.gpu().unwrap().scene.as_mut().unwrap().damage_on = true;
        // the next frame is compared with the whole one
        c.invalidate();
        c.pump();
        c.render_gpu(DT);
        if let Ok(dir) = std::env::var("GLASS_DAMAGE_OUT") {
            let (w, h) = (c.canvas.pm.width(), c.canvas.pm.height());
            for (name, f) in [("partial", &partial), ("whole", &whole)] {
                let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
                pm.data_mut().copy_from_slice(f);
                pm.save_png(format!("{dir}/{}-{name}.png", what.replace(' ', "_"))).unwrap();
            }
        }
        let differ = partial.chunks_exact(4).zip(whole.chunks_exact(4)).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| (*x as i32 - *y as i32).abs() > 1)).count();
        assert_eq!(differ, 0, "{what}: {differ} pixels differ from composing everything");
    };
    gpu_run_until(&mut c, 2, |_| false);
    check(&mut c, "bare desktop");
    c.desktop.open_app(AppKind::Settings);
    check(&mut c, "Settings opened");
    let i = c.desktop.windows.iter().position(|w| matches!(w.app, AppKind::Settings)).unwrap();
    c.desktop.windows[i].rect.x += 37.0;
    c.desktop.windows[i].rect.y += 21.0;
    c.invalidate();
    check(&mut c, "Settings moved");
    let bin = env!("CARGO_BIN_EXE_glass-test-client");
    let _cl = Client::spawn(Command::new(bin), &c.socket_name);
    assert!(gpu_run_until(&mut c, 20, |c| c.desktop.externals.values().any(|e| e.pm.is_some())));
    check(&mut c, "an app's window");
    // nothing changed: nothing is composed
    c.invalidate();
    c.pump();
    c.render_gpu(DT);
    assert_eq!(damage(&mut c), None, "an unchanged frame composes nothing");
    // on a larger screen, a window away from the taskbar: moving it composes about the window, not the screen
    c.resize(1920, 1080);
    let i = c.desktop.windows.iter().position(|w| matches!(w.app, AppKind::Settings)).unwrap();
    c.desktop.windows[i].rect.x = 100.0;
    c.desktop.windows[i].rect.y = 50.0;
    check(&mut c, "a larger screen");
    let (w, h) = (c.canvas.pm.width() as i32, c.canvas.pm.height() as i32);
    c.desktop.windows[i].rect.x += 3.0;
    c.invalidate();
    c.pump();
    c.render_gpu(DT);
    let d = damage(&mut c).expect("a move is composed");
    let area = (d.2 - d.0) as i64 * (d.3 - d.1) as i64;
    log_line(&format!("[INFO] moving Settings 3 px composed {}x{} of {w}x{h}", d.2 - d.0, d.3 - d.1));
    assert!(area < (w as i64 * h as i64) / 2, "moving one window composes less than half the screen: {d:?}");
    check(&mut c, "after the move");
    log_line("[PASS] GPU: composing only what changed matches composing everything through open, move, app window and idle");
}

/// The desktop's own drawing painted on the graphics chip looks like the same drawing painted on the processor.
#[test]
fn gpu_paints_the_desktop_like_the_processor() {
    let Some(mut c) = gpu_setup("gpupaint") else { return };
    c.desktop.settings.glass_quality = 1;
    let settle = |c: &mut Compositor| {
        c.invalidate();
        for _ in 0..400 {
            c.pump();
            let r = c.render_gpu(DT);
            c.pointer_shown();
            if r == Some(false) || r.is_none() {
                c.pump();
                if c.render_gpu(DT).is_none_or(|a| !a) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let out = std::env::var("GLASS_PAINT_OUT").ok();
    let mut worst = (0usize, 0i32, String::new());
    let mut check = |c: &mut Compositor, what: &str| {
        // (the switch takes effect from the next frame drawn)
        let mut shot = |c: &mut Compositor, on: bool| {
            c.gpu_raster = on;
            c.canvas.gpu_paint = on;
            settle(c);
            if on {
                assert!(c.canvas.layers_handed > 0, "{what}: layers are handed to the graphics chip");
            } else {
                assert_eq!(c.canvas.layers_handed, 0, "{what}: GLASS_RASTER=cpu paints on the processor");
            }
            c.read_gpu_frame().unwrap()
        };
        // pictures that load in the background (wallpaper thumbnails) can change the page between the two: compared once
        // the graphics chip painted the same thing before and after
        let (mut gpu, mut cpu) = (vec![], vec![]);
        for _ in 0..20 {
            gpu = shot(c, true);
            cpu = shot(c, false);
            if shot(c, true) == gpu {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        let (w, h) = (c.canvas.pm.width(), c.canvas.pm.height());
        if let Some(dir) = &out {
            for (name, f) in [("gpu", &gpu), ("cpu", &cpu)] {
                let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
                pm.data_mut().copy_from_slice(f);
                pm.save_png(format!("{dir}/{}-{name}.png", what.replace(' ', "_"))).unwrap();
            }
        }
        // anti-aliased edges are worked out a little differently: a few levels on edge pixels are fine, a missing or
        // misplaced shape is not
        let mut off = 0;
        let mut max = 0;
        for (a, b) in gpu.chunks_exact(4).zip(cpu.chunks_exact(4)) {
            let d = a.iter().zip(b.iter()).map(|(x, y)| (*x as i32 - *y as i32).abs()).max().unwrap();
            max = max.max(d);
            if d > 48 {
                off += 1;
            }
        }
        log_line(&format!("[INFO] {what}: {off} of {} pixels differ by more than 48 levels (most {max})", w * h));
        if off > worst.0 {
            worst = (off, max, what.to_string());
        }
        assert!(off * 1000 < (w * h) as usize, "{what}: {off} pixels differ a lot between painting on the graphics chip and on the processor");
    };
    gpu_run_until(&mut c, 2, |_| false);
    check(&mut c, "bare desktop");
    c.desktop.open_app(AppKind::Settings);
    // (GLASS_PAINT_PAGES=n: only the first n pages)
    let pages = std::env::var("GLASS_PAINT_PAGES").ok().and_then(|v| v.parse().ok()).unwrap_or(38);
    for page in 0..pages {
        c.desktop.windows.last_mut().unwrap().page = page;
        check(&mut c, &format!("Settings page {page}"));
    }
    c.desktop.launcher_open = true;
    check(&mut c, "launcher");
    c.desktop.launcher_open = false;
    c.desktop.qs_open = true;
    check(&mut c, "quick settings");
    // what a changed page costs each way (on this machine's graphics, which may be a software stand-in)
    for on in [false, true, false, true] {
        c.gpu_raster = on;
        c.canvas.gpu_paint = on;
        c.desktop.qs_open = false;
        settle(&mut c);
        let (mut drawing, mut composing, mut whole) = (0.0, 0.0, 0.0);
        for k in 0..12 {
            c.desktop.windows.last_mut().unwrap().page = [1, 3][k % 2];
            c.invalidate();
            c.pump();
            let t = Instant::now();
            c.render_gpu(DT);
            let all = t.elapsed().as_secs_f32() * 1000.0;
            let comp = c.compose_ms();
            // (reading the picture back waits for the graphics to finish: the same cost both ways)
            c.read_gpu_frame().unwrap();
            (drawing, composing, whole) = (drawing + all - comp, composing + comp, whole + t.elapsed().as_secs_f32() * 1000.0);
        }
        log_line(&format!("[INFO] switching Settings pages, painted on the {}: drawing {:.1} ms, composing {:.1} ms, with the graphics finished and read back {:.1} ms a frame", if on { "graphics chip" } else { "processor" }, drawing / 12.0, composing / 12.0, whole / 12.0));
    }
    log_line(&format!("[PASS] GPU painting matches processor painting (worst: {} with {} pixels, most {})", worst.2, worst.0, worst.1));
}
