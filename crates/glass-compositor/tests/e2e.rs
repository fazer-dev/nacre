//! End-to-end: a real compositor (in this process, headless) and real external Wayland client processes.
use glass_compositor::Compositor;
use glass_shell::desktop::{close_rect, grip_rect, AppKind, EXT_PAD_X, TITLE_H};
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
        cmd.env("WAYLAND_DISPLAY", socket).env_remove("DISPLAY").stdout(Stdio::piped()).stderr(Stdio::inherit());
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
    unsafe { std::env::set_var("GLASS_SERVICES", "fake") };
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
    let (ox, oy) = (r.x as i32 + EXT_PAD_X as i32, r.y as i32 + TITLE_H as i32);
    assert_eq!(px(&c, ox + 100, oy + 100), [220, 40, 40, 255], "left half should be the client's red");
    assert_eq!(px(&c, ox + 220, oy + 100), [40, 80, 220, 255], "right half should be the client's blue");
    assert_eq!(px(&c, ox + 5, oy + 5), [40, 220, 80, 255], "top-left square should be green");
    log_line("[PASS] client pixels composited on screen exactly (red / blue / green sampled from the framebuffer)");
    assert!(cl.has("CONFIGURE 0 0") && cl.has("DRAWN 300 200"), "client lines: {:?}", cl.lines);
    let r0 = ext_rect(&c);
    assert_eq!((r0.w as i32, r0.h as i32), (300 + 12, 200 + 42 + 6), "the window takes the size of the client's first frame");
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
        c.pointer_move(r.x + 60.0, r.y + TITLE_H + 40.0);
        frames(&mut c, 3);
        c.pointer_move(r.x + 70.0, r.y + TITLE_H + 50.0);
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
    let snap = |c: &Compositor| c.desktop.externals.values().next().unwrap().pm.as_ref().unwrap().data().to_vec();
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
    assert_eq!(names, ["Settings", "Notes", "Glass Test Client"], "hidden/unlaunchable entries must be excluded");
    log_line(&format!("[PASS] launcher lists built-in apps plus installed ones, excluding NoDisplay/OnlyShowIn/Terminal/missing-TryExec entries: {names:?}"));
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
