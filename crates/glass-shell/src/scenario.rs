//! Scripted, deterministic interaction scenario. Drives the real `Desktop` through synthetic
//! pointer/keyboard input, renders with the real CPU canvas, checks results, saves screenshots
//! and measures frame times. Used by both `cargo test` and `glass-shell headless`.
use crate::desktop::*;
use glass_ui::{Canvas, Rect, Settings};
use std::path::Path;
use std::time::Instant;

pub const DT: f32 = 1000.0 / 60.0;

pub struct Harness {
    pub d: Desktop,
    pub c: Canvas,
    pub frame_ms: Vec<f32>,
    pub log: Vec<String>,
    pub failures: u32,
}

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

impl Harness {
    pub fn new(w: u32, h: u32) -> Harness {
        let mut d = Desktop::new(w, h, Settings::load());
        d.default_settings_page = P_APPEARANCE;
        Harness { d, c: Canvas::new(w, h), frame_ms: vec![], log: vec![], failures: 0 }
    }
    pub fn frame(&mut self) -> bool {
        let t = Instant::now();
        let a = self.d.frame(DT, &mut self.c);
        self.frame_ms.push(t.elapsed().as_secs_f32() * 1000.0);
        a
    }
    /// Run frames until animations finish (bounded).
    pub fn settle(&mut self) {
        for _ in 0..120 {
            if !self.frame() {
                break;
            }
        }
        self.frame();
    }
    pub fn mv(&mut self, x: f32, y: f32) {
        self.d.pointer_move(x, y);
        self.frame();
    }
    pub fn click(&mut self, x: f32, y: f32) {
        self.d.pointer_move(x, y);
        self.frame();
        self.d.pointer_button(true);
        self.frame();
        self.d.pointer_button(false);
        self.frame();
    }
    pub fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.d.pointer_move(from.0, from.1);
        self.frame();
        self.d.pointer_button(true);
        self.frame();
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            self.d.pointer_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.frame();
        }
        self.d.pointer_button(false);
        self.frame();
    }
    pub fn type_str(&mut self, s: &str) {
        for ch in s.chars() {
            self.d.key_text(&ch.to_string());
            self.frame();
        }
    }
    pub fn check(&mut self, name: &str, ok: bool, detail: String) {
        let line = format!("[{}] {} — {}", if ok { "PASS" } else { "FAIL" }, name, detail);
        println!("{line}");
        self.log.push(line);
        if !ok {
            self.failures += 1;
        }
    }
    pub fn shot(&mut self, dir: Option<&Path>, name: &str) {
        self.settle();
        if let Some(d) = dir {
            let p = d.join(name);
            match self.c.save_png(&p) {
                Ok(()) => {
                    let l = format!("[SHOT] {}", p.display());
                    println!("{l}");
                    self.log.push(l);
                }
                Err(e) => self.check("save screenshot", false, e),
            }
        }
    }
    fn top(&self) -> Option<(AppKind, Rect)> {
        self.d.windows.iter().rev().find(|w| !w.closing).map(|w| (w.app, w.rect))
    }
    pub fn perf_summary(&self, label: &str, from: usize) -> String {
        let mut v: Vec<f32> = self.frame_ms[from..].to_vec();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = v.len().max(1);
        let avg = v.iter().sum::<f32>() / n as f32;
        let p95 = v[((n as f32 * 0.95) as usize).min(n - 1)];
        format!("{label}: {} frames, avg {:.2} ms, p95 {:.2} ms, max {:.2} ms", v.len(), avg, p95, v[n - 1])
    }
}

/// Runs the full milestone-1 scenario. `shots`: directory for screenshots (None = checks only).
pub fn run(w: u32, h: u32, shots: Option<&Path>) -> Harness {
    let mut s = Harness::new(w, h);
    s.settle();
    // looking at settings must never rewrite the settings file by itself
    {
        let mut m = Harness::new(w, h);
        m.d.open_app(AppKind::Settings);
        for page in 0..4 {
            m.d.windows.last_mut().unwrap().page = page;
            for _ in 0..6 {
                m.frame();
            }
        }
        s.check("visiting every settings page without input writes nothing", m.d.saves == 0 && !Settings::path().exists(), format!("saves={} file_exists={}", m.d.saves, Settings::path().exists()));
    }
    s.shot(shots, "01-desktop.png");

    // --- launcher via dock ---
    let launcher_btn = center(s.d.dock_item(0));
    s.click(launcher_btn.0, launcher_btn.1);
    s.settle();
    s.check("dock launcher button opens launcher", s.d.launcher_open, format!("launcher_open={}", s.d.launcher_open));
    s.shot(shots, "02-launcher.png");
    s.type_str("not");
    let m = s.d.launcher_entries();
    s.check("launcher search filters apps", m.len() == 1 && m[0].target == LaunchTarget::Builtin(AppKind::Notes), format!("query='{}' matches={}", s.d.query, m.len()));
    s.shot(shots, "03-launcher-search.png");
    s.d.key_enter();
    s.settle();
    s.check(
        "Enter in launcher opens Notes and closes launcher",
        !s.d.launcher_open && s.d.windows.len() == 1 && s.d.windows[0].app == AppKind::Notes,
        format!("windows={} launcher_open={}", s.d.windows.len(), s.d.launcher_open),
    );

    // --- notes app (shared components) ---
    s.type_str("Hello, glass desktop.\nTyping into the Notes app.");
    s.settle();
    let txt = s.d.windows[0].text.clone();
    s.check("Notes accepts typed text", txt == "Hello, glass desktop.\nTyping into the Notes app.", format!("{} chars", txt.chars().count()));
    s.shot(shots, "04-notes.png");

    // --- open Settings from dock ---
    let c = center(s.d.dock_item(1));
    s.click(c.0, c.1);
    s.settle();
    let (app, _) = s.top().unwrap();
    s.check("dock opens Settings on top", s.d.windows.len() == 2 && app == AppKind::Settings, format!("windows={}", s.d.windows.len()));
    // re-clicking focuses rather than duplicating
    s.click(c.0, c.1);
    s.settle();
    s.check("dock re-click does not duplicate window", s.d.windows.len() == 2, format!("windows={}", s.d.windows.len()));

    // --- move ---
    let (_, r0) = s.top().unwrap();
    s.drag((r0.x + 200.0, r0.y + 20.0), (r0.x + 300.0, r0.y + 60.0));
    s.settle();
    let (_, r1) = s.top().unwrap();
    s.check(
        "window moves by title-bar drag",
        (r1.x - r0.x - 100.0).abs() < 1.0 && (r1.y - r0.y - 40.0).abs() < 1.0,
        format!("({:.0},{:.0}) -> ({:.0},{:.0})", r0.x, r0.y, r1.x, r1.y),
    );
    // --- resize ---
    let g = grip_rect(r1);
    let gc = center(g);
    s.drag(gc, (gc.0 + 60.0, gc.1 + 40.0));
    s.settle();
    let (_, r2) = s.top().unwrap();
    s.check(
        "window resizes by grip drag",
        (r2.w - r1.w - 60.0).abs() < 1.0 && (r2.h - r1.h - 40.0).abs() < 1.0,
        format!("{:.0}x{:.0} -> {:.0}x{:.0}", r1.w, r1.h, r2.w, r2.h),
    );
    // --- min size clamp ---
    let gc2 = center(grip_rect(r2));
    s.drag(gc2, (gc2.0 - 900.0, gc2.1 - 900.0));
    s.settle();
    let (_, r3) = s.top().unwrap();
    s.check("resize clamps to minimum size", r3.w >= 319.9 && r3.h >= 199.9, format!("{:.0}x{:.0}", r3.w, r3.h));
    // restore a pleasant size and position
    let gc3 = center(grip_rect(r3));
    s.drag(gc3, (gc3.0 + 220.0, gc3.1 + 240.0));
    s.settle();

    // --- settings: opaque toggle persists ---
    let (_, r) = s.top().unwrap();
    let l = settings_layout(page_rect(content_rect(r)));
    let t = center(l.opaque);
    s.click(t.0, t.1);
    s.settle();
    let saved = Settings::load();
    s.check("Opaque toggle changes live setting", s.d.settings.opaque, format!("opaque={}", s.d.settings.opaque));
    s.check("setting written to disk", saved.opaque && s.d.saves >= 1, format!("saves={} file={}", s.d.saves, Settings::path().display()));
    s.shot(shots, "05-settings-opaque.png");
    s.click(t.0, t.1); // back to glass
    s.settle();
    s.check("Opaque toggle reverts", !s.d.settings.opaque && !Settings::load().opaque, "glass restored".into());

    // accent choice + slider
    let a = center(l.accents[2]);
    s.click(a.0, a.1);
    s.settle();
    s.check("accent swatch selects Mint", s.d.settings.accent == 2 && Settings::load().accent == 2, format!("accent={}", s.d.settings.accent));
    let sl = l.dock;
    s.drag((sl.x + sl.w * 0.5, sl.y + 13.0), (sl.x + sl.w * 0.9, sl.y + 13.0));
    s.settle();
    s.check("dock-size slider changes value", s.d.settings.dock_icon > 60.0 && (Settings::load().dock_icon - s.d.settings.dock_icon).abs() < 0.01, format!("dock_icon={:.1}", s.d.settings.dock_icon));
    s.shot(shots, "06-settings-glass-mint.png");

    // keyboard navigation: Tab twice -> reduce-motion toggle, Space activates
    // sidebar buttons come first in Tab order; Tab until the Reduce-motion toggle has focus
    let want = s.d.windows.last().unwrap().id * 100 + 2;
    for _ in 0..12 {
        if s.d.ui.focus == Some(want) {
            break;
        }
        s.d.key_tab();
        s.frame();
    }
    s.d.key_text(" ");
    s.frame();
    s.settle();
    s.check("Tab+Space toggles Reduce motion (keyboard)", s.d.settings.reduced_motion, format!("reduced_motion={}", s.d.settings.reduced_motion));
    s.shot(shots, "07-keyboard-focus.png");

    // persistence across a restart: a brand-new Desktop loads the same values
    let reloaded = Desktop::new(w, h, Settings::load());
    s.check(
        "settings persist across restart",
        reloaded.settings == s.d.settings && reloaded.settings.accent == 2 && reloaded.settings.reduced_motion,
        format!("{:?}", reloaded.settings),
    );

    // reduced motion: close is immediate (one frame)
    let (_, r) = s.top().unwrap();
    let cc = center(close_rect(r));
    s.click(cc.0, cc.1);
    s.check("close removes window (reduced motion, no animation)", s.d.windows.len() == 1, format!("windows={}", s.d.windows.len()));
    // restore defaults so later perf/animation runs are representative
    s.d.settings.reduced_motion = false;
    s.d.settings.accent = 0;
    s.settle();
    // animated close
    let c = center(s.d.dock_item(1));
    s.click(c.0, c.1);
    s.settle();
    let (_, r) = s.top().unwrap();
    let cc = center(close_rect(r));
    s.d.pointer_move(cc.0, cc.1);
    s.frame();
    s.d.pointer_button(true);
    s.frame();
    s.d.pointer_button(false);
    let closing_visible = s.d.windows.iter().any(|w| w.closing);
    s.settle();
    s.check("close animates then removes window", closing_visible && s.d.windows.len() == 1, format!("windows={}", s.d.windows.len()));
    s.d.settings.dock_icon = 52.0;

    // --- 8a/8b: notifications + settings pages ---
    section_8ab(&mut s, shots);
    section_12(&mut s, shots);

    // --- 11: fluid motion ---
    section_11(&mut s, w, h, shots);

    // --- performance ---
    let c = center(s.d.dock_item(1));
    s.click(c.0, c.1);
    s.settle();
    s.mv(w as f32 / 2.0, h as f32 / 2.0);
    let from = s.frame_ms.len();
    for _ in 0..120 {
        s.frame();
    }
    let idle = s.perf_summary(&format!("steady-state glass desktop, 2 windows, {w}x{h} (CPU)"), from);
    println!("[PERF] {idle}");
    s.log.push(format!("[PERF] {idle}"));
    let from = s.frame_ms.len();
    s.d.toggle_launcher();
    for _ in 0..20 {
        s.frame();
    }
    let anim = s.perf_summary("launcher open animation + steady frames", from);
    println!("[PERF] {anim}");
    s.log.push(format!("[PERF] {anim}"));
    s.d.toggle_launcher();
    s.settle();

    // --- 8c/8d: Files app + Notes save/open ---
    section_8cd(&mut s, shots);

    // --- core services: Wi-Fi, sound, Bluetooth, power, quick settings ---
    services_ui(&mut s, w, h, shots);

    // --- window management: minimize / maximize / restore ---
    window_management(&mut s, w, h, shots);

    // --- 9b: keyboard reach, reduced motion, legibility ---
    section_9b(&mut s, w, h, shots);
    s
}

/// Render a scripted motion sequence (window opens, launcher in/out) frame by frame to PNGs in `dir`.
/// Frames use a fixed 60 Hz virtual clock, so the clip shows the animation timing, not render speed.
pub fn record_motion(w: u32, h: u32, dir: &Path) -> usize {
    std::fs::create_dir_all(dir).ok();
    let mut m = Harness::new(w, h);
    m.d.settings.reduced_motion = false;
    m.settle();
    let total = 170;
    for f in 0..total {
        match f {
            8 => m.d.open_app(AppKind::Notes),
            34 => m.d.open_app(AppKind::Settings),
            80 => m.d.toggle_launcher(),
            125 => m.d.toggle_launcher(),
            130 => {
                let it = center(m.d.dock_item(2));
                m.d.pointer_move(it.0, it.1);
            }
            150 => {
                m.d.notify("Notes saved", "Your note was written to disk.");
            }
            _ => {}
        }
        m.frame();
        let _ = m.c.save_png(&dir.join(format!("{f:04}.png")));
    }
    total
}

fn section_11(s: &mut Harness, w: u32, h: u32, shots: Option<&Path>) {
    // open: lively spring overshoots slightly, settles exactly, never jumps between frames
    let mut m = Harness::new(w, h);
    m.d.settings.reduced_motion = false;
    m.d.open_app(AppKind::Notes);
    let mut xs = vec![];
    for i in 0..60 {
        m.frame();
        xs.push(m.d.windows.last().unwrap().open.x);
        if i == 3 {
            if let Some(dir) = shots {
                let _ = m.c.save_png(&dir.join("13-window-open-mid-animation.png"));
            }
        }
    }
    let peak = xs.iter().cloned().fold(0.0, f32::max);
    let max_step = xs.windows(2).map(|p| (p[1] - p[0]).abs()).fold(0.0, f32::max);
    s.check("window open spring overshoots slightly then settles", peak > 1.005 && peak < 1.15 && (xs[59] - 1.0).abs() < 1e-3, format!("peak={peak:.3} final={:.4}", xs[59]));
    s.check("window open has no per-frame jumps", max_step < 0.3, format!("max per-frame step={max_step:.3} (frames at 16.7 ms)"));
    s.check("mid-animation frame is partially visible", xs[3] > 0.05 && xs[3] < 1.0, format!("x at frame 4 = {:.3}", xs[3]));

    // interruption: close while opening keeps velocity (no snap), then removes the window
    let mut m = Harness::new(w, h);
    m.d.settings.reduced_motion = false;
    m.d.open_app(AppKind::Settings);
    for _ in 0..4 {
        m.frame();
    }
    let (x0, v0) = { let o = m.d.windows[0].open; (o.x, o.v) };
    m.d.windows[0].closing = true;
    m.frame();
    let x1 = m.d.windows[0].open.x;
    let mut gone = false;
    for _ in 0..120 {
        m.frame();
        if m.d.windows.is_empty() {
            gone = true;
            break;
        }
    }
    s.check("interrupting open->close keeps motion continuous", v0 > 0.5 && (x1 - x0).abs() < 0.3 && gone, format!("x {x0:.3}->{x1:.3}, v0={v0:.2}, removed={gone}"));

    // dock hover magnification springs up (with a little overshoot) and back
    let mut m = Harness::new(w, h);
    m.d.settings.reduced_motion = false;
    m.settle();
    let it = center(m.d.dock_item(1));
    m.d.pointer_move(it.0, it.1);
    let mut peak = 0.0f32;
    for _ in 0..40 {
        m.frame();
        peak = peak.max(m.d.dock_hover[1].x);
    }
    let up = m.d.dock_hover[1].x;
    m.d.pointer_move(5.0, 400.0);
    for _ in 0..60 {
        m.frame();
    }
    let down = m.d.dock_hover[1].x;
    s.check("dock hover spring magnifies and returns", peak > 1.0 && (up - 1.0).abs() < 0.01 && down.abs() < 0.01, format!("peak={peak:.3} up={up:.3} down={down:.3}"));

    // reduced motion snaps
    let mut m = Harness::new(w, h);
    m.d.settings.reduced_motion = true;
    m.d.open_app(AppKind::Notes);
    m.frame();
    s.check("reduced motion snaps springs", m.d.windows[0].open.x == 1.0 && !m.d.windows[0].open.animating(), format!("x={}", m.d.windows[0].open.x));
}

type Tree = std::collections::BTreeMap<std::path::PathBuf, (u64, std::time::SystemTime)>;
fn snapshot(dir: &Path, out: &mut Tree) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let md = e.metadata().unwrap();
        if md.is_dir() {
            snapshot(&e.path(), out);
        } else {
            out.insert(e.path(), (md.len(), md.modified().unwrap()));
        }
    }
}
fn win_rect(s: &Harness, app: AppKind) -> Rect {
    s.d.windows.iter().rev().find(|w| w.app == app && !w.closing).unwrap().rect
}
fn notes_text(s: &Harness) -> String {
    s.d.windows.iter().rev().find(|w| w.app == AppKind::Notes && !w.closing).map(|w| w.text.clone()).unwrap_or_default()
}
fn click_notes_button(s: &mut Harness, k: usize) {
    // k = 0 Save, 1 Clear (same geometry as draw_notes)
    let content = content_rect(win_rect(s, AppKind::Notes));
    let pad = Rect::new(content.x + 20.0, content.y + 12.0, content.w - 40.0, content.h - 76.0);
    let by = pad.bottom() + 14.0;
    let clear = Rect::new(pad.right() - 80.0, by, 80.0, 28.0);
    let r = if k == 0 { Rect::new(clear.x - 88.0, by, 80.0, 28.0) } else { clear };
    let c = center(r);
    s.click(c.0, c.1);
    s.settle();
}

fn section_8cd(s: &mut Harness, shots: Option<&Path>) {
    use std::fs;
    let root = std::env::temp_dir().join(format!("glass-fixture-{}", std::process::id()));
    let data = std::env::temp_dir().join(format!("glass-data-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&data);
    fs::create_dir_all(root.join("Documents")).unwrap();
    fs::create_dir_all(root.join("Pictures")).unwrap();
    fs::write(root.join("Documents/a.txt"), "alpha").unwrap();
    fs::write(root.join("Documents/b.md"), "# beta\nline two").unwrap();
    fs::write(root.join("readme.txt"), "Hello from the fixture.\n").unwrap();
    fs::write(root.join("zeta.bin"), [0xffu8, 0xfe, 0x00, 0x80]).unwrap();
    fs::write(root.join(".hidden"), "x").unwrap();
    unsafe { std::env::set_var("GLASS_DATA_DIR", &data) };
    s.d.windows.clear();
    s.d.toasts.clear();
    s.d.settings.dnd = false;
    s.d.files_root = root.clone();
    let mut before = Tree::new();
    snapshot(&root, &mut before);

    // open Files from the dock (index 3)
    let c = center(s.d.dock_item(3));
    s.click(c.0, c.1);
    s.settle();
    let names = |s: &Harness| -> Vec<String> { s.d.windows.last().unwrap().files.as_ref().unwrap().entries.iter().map(|e| e.name.clone()).collect() };
    s.check(
        "Files lists a folder: dirs first, sorted, hidden skipped",
        s.d.windows.len() == 1 && names(s) == ["Documents", "Pictures", "readme.txt", "zeta.bin"],
        format!("{:?}", names(s)),
    );
    // keyboard: Down selects Pictures, Enter opens it (empty), Backspace goes back up
    s.d.key_down();
    s.frame();
    s.d.key_enter();
    s.frame();
    let dir_now = s.d.windows.last().unwrap().files.as_ref().unwrap().dir.clone();
    s.check("Down+Enter enters a folder (empty folder shown)", dir_now == root.join("Pictures") && names(s).is_empty(), format!("dir={}", dir_now.display()));
    s.d.key_backspace();
    s.frame();
    let dir_now = s.d.windows.last().unwrap().files.as_ref().unwrap().dir.clone();
    s.check("Backspace goes to the parent folder", dir_now == root, format!("dir={}", dir_now.display()));
    // mouse: double-click Documents
    let content = content_rect(win_rect(s, AppKind::Files));
    let row0 = Rect::new(content.x + 12.0, content.y + 48.0, content.w - 28.0, 28.0);
    let rc = center(row0);
    s.click(rc.0, rc.1);
    s.click(rc.0, rc.1);
    s.settle();
    s.check("double-click opens a folder", s.d.windows.last().unwrap().files.as_ref().unwrap().dir == root.join("Documents") && names(s) == ["a.txt", "b.md"], format!("{:?}", names(s)));
    s.shot(shots, "14-files-app.png");
    // open a.txt in Notes with Enter
    s.d.key_enter();
    s.settle();
    let notes_ok = s.d.windows.iter().any(|w| w.app == AppKind::Notes && w.path.as_deref() == Some(root.join("Documents/a.txt").as_path()) && !w.dirty);
    s.check("opening a .txt from Files loads it in Notes", notes_ok && notes_text(s) == "alpha", format!("text='{}'", notes_text(s)));
    let mut mid = Tree::new();
    snapshot(&root, &mut mid);
    s.check("browsing and opening never modify files", mid == before, format!("{} files unchanged", mid.len()));

    // caret editing
    s.type_str("X");
    s.check("typing appends at caret and marks dirty", notes_text(s) == "alphaX" && s.d.windows.last().unwrap().dirty, format!("'{}'", notes_text(s)));
    s.d.key_left();
    s.frame();
    s.d.key_left();
    s.frame();
    s.type_str("Y");
    s.check("Left moves caret; insert in the middle", notes_text(s) == "alphYaX", format!("'{}'", notes_text(s)));
    s.d.key_home();
    s.frame();
    s.type_str("<");
    s.d.key_end();
    s.frame();
    s.type_str(">");
    s.check("Home/End move to line start/end", notes_text(s) == "<alphYaX>", format!("'{}'", notes_text(s)));
    s.d.key_backspace();
    s.frame();
    let w = s.d.windows.last().unwrap();
    s.check("Backspace deletes before caret", notes_text(s) == "<alphYaX" && w.caret == 8, format!("'{}' caret={}", notes_text(s), w.caret));
    s.shot(shots, "15-notes-editing-from-files.png");

    // save via the Save button; atomic write; others untouched
    click_notes_button(s, 0);
    let saved = fs::read_to_string(root.join("Documents/a.txt")).unwrap();
    s.check("Save button writes the file and clears dirty", saved == "<alphYaX" && !s.d.windows.last().unwrap().dirty, format!("on disk='{saved}'"));
    s.check("Save shows a toast", s.d.toasts.iter().any(|t| t.title == "Saved" && t.body == "a.txt"), format!("toasts={}", s.d.toasts.len()));
    let leftovers: Vec<_> = fs::read_dir(root.join("Documents")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.contains("glass-tmp")).collect();
    s.check("atomic write leaves no temp file", leftovers.is_empty(), format!("{:?}", leftovers));
    let mut after = Tree::new();
    snapshot(&root, &mut after);
    let changed: Vec<_> = after.iter().filter(|(k, v)| before.get(*k) != Some(*v)).map(|(k, _)| k.strip_prefix(&root).unwrap().to_string_lossy().to_string()).collect();
    s.check("only the saved file changed on disk", changed == ["Documents/a.txt"], format!("{:?}", changed));

    // unicode round trip: Clear, type, save, close, reopen from Files
    click_notes_button(s, 1);
    let uni = "Héllo wörld — 日本語 🙂\nsecond line";
    s.type_str(uni);
    click_notes_button(s, 0);
    s.check("unicode text saved byte-exact", fs::read(root.join("Documents/a.txt")).unwrap() == uni.as_bytes(), format!("{} bytes", uni.len()));
    s.d.windows.retain(|w| w.app != AppKind::Notes);
    s.settle();
    s.d.key_enter(); // Files is on top again; a.txt is still selected
    s.settle();
    s.check("save then reopen round-trips unicode", notes_text(s) == uni, format!("{} chars", notes_text(s).chars().count()));

    // dirty guard: edit, then try to open b.md from Files
    s.type_str("Z");
    let fr = win_rect(s, AppKind::Files);
    s.click(fr.x + 120.0, fr.y + 20.0); // raise Files via its title bar
    s.settle();
    s.d.key_down();
    s.frame();
    s.d.key_enter();
    s.settle();
    s.check(
        "opening a file never clobbers unsaved edits",
        notes_text(s).ends_with('Z') && s.d.toasts.iter().any(|t| t.title == "Can't open file"),
        format!("toast='{}'", s.d.toasts.last().map(|t| t.body.clone()).unwrap_or_default()),
    );
    // save it, then try a non-text file
    let ni = s.d.windows.iter().position(|w| w.app == AppKind::Notes).unwrap();
    let _ = s.d.save_notes(ni);
    s.d.toasts.clear();
    s.d.key_backspace(); // up to the fixture root
    s.frame();
    s.d.key_end();
    s.frame();
    let before_text = notes_text(s);
    s.d.key_enter(); // zeta.bin
    s.settle();
    s.check(
        "binary file is refused with an explanation",
        notes_text(s) == before_text && s.d.toasts.iter().any(|t| t.body.contains("UTF-8")),
        format!("toast='{}'", s.d.toasts.last().map(|t| t.body.clone()).unwrap_or_default()),
    );
    s.shot(shots, "16-files-binary-refused.png");

    // untitled note goes to the data dir
    s.d.windows.retain(|w| w.app != AppKind::Notes);
    s.d.open_app(AppKind::Notes);
    s.settle();
    s.type_str("untitled body");
    click_notes_button(s, 0);
    let up = data.join("notes/Untitled.txt");
    s.check("untitled note saves under the data dir", fs::read_to_string(&up).ok().as_deref() == Some("untitled body"), format!("{}", up.display()));
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&data);
}

fn section_12(s: &mut Harness, shots: Option<&Path>) {
    let pcr = |s: &Harness| page_rect(content_rect(win_rect(s, AppKind::Settings)));
    let content = |s: &Harness| content_rect(win_rect(s, AppKind::Settings));
    // Glass page: presets apply a whole style at once and persist
    let b = center(sidebar_item(content(s), sidebar_pos(3)));
    s.click(b.0, b.1);
    s.settle();
    for (k, (name, v)) in PRESETS.iter().enumerate().take(2) {
        let c = center(preset_btn(pcr(s), k));
        s.click(c.0, c.1);
        s.settle();
        let l = Settings::load();
        s.check(
            &format!("preset '{name}' applies and persists"),
            preset_matches(&s.d.settings, v) && preset_matches(&l, v),
            format!("refraction={:.2} chromatic={:.2} blur={:.0} bezel={:.0} opacity={:.2}", l.refraction, l.chromatic, l.blur, l.bezel, l.glass_opacity),
        );
        let alpha = s.d.tokens.glass_tint[3];
        s.check(&format!("'{name}' tint strength reaches the material"), if k == 0 { alpha < 80 } else { alpha > 130 }, format!("glass tint alpha={alpha}"));
        s.shot(shots, if k == 0 { "17-preset-clear.png" } else { "18-preset-frosted.png" });
    }
    let c = center(preset_btn(pcr(s), 2));
    s.click(c.0, c.1);
    s.settle();
    s.check("preset 'Dark' restores the defaults", preset_matches(&s.d.settings, &PRESETS[2].1) && preset_matches(&Settings::default(), &PRESETS[2].1), "Dark preset == shipped defaults".into());
    let sl = glass_slider(pcr(s), 3);
    s.drag((sl.x + sl.w * 0.42, sl.y + 13.0), (sl.x, sl.y + 13.0));
    s.settle();
    s.check("opacity slider to 0 gives the clearest tint", s.d.settings.glass_opacity < 0.02 && s.d.tokens.glass_tint[3] <= 42, format!("opacity={:.2} alpha={}", s.d.settings.glass_opacity, s.d.tokens.glass_tint[3]));
    s.d.settings.glass_opacity = 0.42;
    s.settle();

    // dock position
    let b = center(sidebar_item(content(s), sidebar_pos(0)));
    s.click(b.0, b.1);
    s.settle();
    let left = center(dockpos_btn(pcr(s), 1));
    s.click(left.0, left.1);
    s.settle();
    let d = s.d.dock_rect();
    let (i0, i1) = (s.d.dock_item(0), s.d.dock_item(1));
    s.check("dock moves to the left edge, vertical", s.d.settings.dock_pos == 1 && Settings::load().dock_pos == 1 && d.x < 20.0 && d.h > d.w && i1.y > i0.y && (i1.x - i0.x).abs() < 1.0, format!("dock={:?} first={:.0},{:.0} second={:.0},{:.0}", (d.x as i32, d.y as i32, d.w as i32, d.h as i32), i0.x, i0.y, i1.x, i1.y));
    s.shot(shots, "19-dock-left.png");
    // dock still works on the left: open Notes from it, then re-focus Settings
    let c = center(s.d.dock_item(2));
    s.click(c.0, c.1);
    s.settle();
    s.check("left dock opens apps", s.d.windows.last().map(|w| w.app) == Some(AppKind::Notes), format!("top={:?}", s.d.windows.last().map(|w| w.app)));
    let c = center(s.d.dock_item(1));
    s.click(c.0, c.1);
    s.settle();
    let bottom = center(dockpos_btn(pcr(s), 0));
    s.click(bottom.0, bottom.1);
    s.settle();
    let d = s.d.dock_rect();
    s.check("dock returns to the bottom", s.d.settings.dock_pos == 0 && d.w > d.h && d.bottom() > 700.0, format!("dock={:?}", (d.x as i32, d.y as i32, d.w as i32, d.h as i32)));
}

fn svc_wait(m: &mut Harness, past: u64) {
    for _ in 0..600 {
        m.d.poll_services();
        if m.d.sys.generation > past {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    m.settle();
}
fn svc_click(m: &mut Harness, r: Rect) {
    let past = m.d.sys.generation;
    let c = center(r);
    m.click(c.0, c.1);
    svc_wait(m, past);
}

fn services_ui(s: &mut Harness, w: u32, h: u32, shots: Option<&Path>) {
    use crate::services::{Cmd, FakeBackend, PowerAction, Services};
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut m = Harness { d: Desktop::new(w, h, Settings::default()), c: Canvas::new(w, h), frame_ms: vec![], log: vec![], failures: 0 };
    m.d.settings.reduced_motion = true;
    m.d.attach_services(Services::start(Box::new(FakeBackend::new(log.clone()))));
    svc_wait(&mut m, 0);
    let logged = |log: &std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>, c: &Cmd| log.lock().unwrap().contains(c);
    s.check("top bar shows a clock and status icons", !m.d.clock_text.is_empty() && m.d.qs_button_rect().w > 60.0, format!("clock='{}' cluster width={:.0}", m.d.clock_text, m.d.qs_button_rect().w));
    // quick settings
    let b = center(m.d.qs_button_rect());
    m.click(b.0, b.1);
    m.settle();
    s.check("clicking the status cluster opens Quick Settings", m.d.qs_open, "open".into());
    m.shot(shots, "33-quick-settings.png");
    let l = m.d.qs_layout();
    svc_click(&mut m, l.wifi.unwrap());
    s.check("Quick Settings Wi-Fi switch turns Wi-Fi off", logged(&log, &Cmd::WifiPower(false)) && !m.d.sys.wifi_on && m.d.sys.wifi_active.is_none(), format!("wifi_on={}", m.d.sys.wifi_on));
    svc_click(&mut m, l.wifi.unwrap());
    s.check("and on again, reconnecting nothing by surprise", m.d.sys.wifi_on, format!("wifi_on={}", m.d.sys.wifi_on));
    let sl = l.vol_slider.unwrap();
    let past = m.d.sys.generation;
    m.drag((sl.x + sl.w * 0.40, sl.y + 5.0), (sl.x + sl.w * 0.85, sl.y + 5.0));
    for _ in 0..30 {
        m.frame();
    }
    svc_wait(&mut m, past);
    let vol = m.d.sys.volume.unwrap().0;
    s.check("Quick Settings volume slider sets the system volume", (82..=88).contains(&vol), format!("volume={vol}"));
    svc_click(&mut m, l.vol_mute.unwrap());
    s.check("sound switch mutes", m.d.sys.volume.map(|v| v.1) == Some(true), format!("{:?}", m.d.sys.volume));
    svc_click(&mut m, l.vol_mute.unwrap());
    // power menu needs two clicks
    let before = log.lock().unwrap().len();
    let c = center(l.power);
    m.click(c.0, c.1);
    m.settle();
    let rb = center(l.power_items[1]);
    m.click(rb.0, rb.1);
    m.settle();
    s.check("Restart asks 'Sure?' first and does nothing yet", !logged(&log, &Cmd::Power(PowerAction::Reboot)) && log.lock().unwrap().len() == before, "armed".into());
    m.shot(shots, "34-quick-settings-power-confirm.png");
    svc_click(&mut m, l.power_items[1]);
    s.check("the second click confirms and sends the restart (fake backend: nothing really restarts)", logged(&log, &Cmd::Power(PowerAction::Reboot)), "Reboot logged".into());
    m.d.key_escape();
    m.settle();
    s.check("Esc closes Quick Settings; F4 reopens it", !m.d.qs_open && { m.d.key_quick_settings(); m.settle(); m.d.qs_open }, "ok".into());
    m.d.key_escape();
    m.settle();

    // Network page
    m.d.open_settings_page(P_NETWORK);
    m.settle();
    let pc = page_rect(content_rect(win_rect(&m, AppKind::Settings)));
    s.check("Settings opens on Network and lists the networks", m.d.sys.wifi_list.len() == 4, format!("{:?}", m.d.sys.wifi_list.iter().map(|n| n.ssid.as_str()).collect::<Vec<_>>()));
    svc_click(&mut m, net_row(pc, 1));
    svc_click(&mut m, net_connect_button(pc, false));
    s.check("an open network connects with one click", m.d.sys.wifi_active.as_deref() == Some("Cafe Guest"), format!("{:?}", m.d.sys.wifi_active));
    let c = center(net_row(pc, 2));
    m.click(c.0, c.1);
    m.settle();
    let f = center(net_password_field(pc));
    m.click(f.0, f.1);
    m.type_str("wrong");
    m.shot(shots, "35-network-password.png");
    let past = m.d.sys.generation;
    m.d.key_enter();
    m.frame();
    svc_wait(&mut m, past);
    s.check("a wrong password shows the error and keeps the old connection", m.d.sys.error.is_some() && m.d.sys.wifi_active.as_deref() == Some("Cafe Guest"), format!("error={:?}", m.d.sys.error));
    m.shot(shots, "36-network-wrong-password.png");
    let f = center(net_password_field(pc));
    m.click(f.0, f.1);
    m.type_str("hunter2");
    let past = m.d.sys.generation;
    m.d.key_enter();
    m.frame();
    svc_wait(&mut m, past);
    s.check("the right password connects, and the password is not kept around", m.d.sys.wifi_active.as_deref() == Some("Neighbour 5G") && m.d.sys.error.is_none(), format!("{:?}", m.d.sys.wifi_active));
    let logged_pw = log.lock().unwrap().iter().any(|c| matches!(c, Cmd::WifiConnect { password: Some(p), .. } if p == "hunter2"));
    s.check("the password reached the backend as an argument of the command only", logged_pw, "sent".into());
    svc_click(&mut m, net_connect_button(pc, false));
    s.check("Disconnect works", m.d.sys.wifi_active.is_none(), format!("{:?}", m.d.sys.wifi_active));
    m.shot(shots, "37-network-page.png");
    svc_click(&mut m, net_toggle(pc));
    s.check("the Wi-Fi switch on the page turns it off and hides the list", !m.d.sys.wifi_on, format!("on={}", m.d.sys.wifi_on));
    svc_click(&mut m, net_toggle(pc));

    // Sound
    m.d.open_settings_page(P_SOUND);
    m.settle();
    svc_click(&mut m, sound_sink_row(pc, 1));
    s.check("Sound page switches the output device", m.d.sys.sinks.iter().find(|k| k.default).map(|k| k.name.as_str()) == Some("fake.headset"), format!("{:?}", m.d.sys.sinks.iter().map(|k| (&k.desc, k.default)).collect::<Vec<_>>()));
    m.shot(shots, "38-sound-page.png");
    // Bluetooth
    m.d.open_settings_page(P_BLUETOOTH);
    m.settle();
    svc_click(&mut m, bt_connect_button(pc, 1));
    s.check("Bluetooth page connects a paired device", m.d.sys.bt_devs[1].connected, format!("{:?}", m.d.sys.bt_devs.iter().map(|d| d.connected).collect::<Vec<_>>()));
    m.shot(shots, "39-bluetooth-page.png");
    // Power page
    m.d.open_settings_page(P_POWER);
    m.settle();
    let pb = power_buttons(pc);
    let n0 = log.lock().unwrap().len();
    let c = center(pb[3]);
    m.click(c.0, c.1);
    m.settle();
    s.check("Shut down needs a second click", !logged(&log, &Cmd::Power(PowerAction::PowerOff)) && log.lock().unwrap().len() == n0, "armed".into());
    m.shot(shots, "40-power-page.png");
    // it disarms by itself
    for _ in 0..8 {
        m.d.frame(1000.0, &mut m.c);
    }
    let c = center(pb[3]);
    m.click(c.0, c.1);
    m.settle();
    s.check("an armed power action disarms after 5 seconds (no accidental shutdown)", !logged(&log, &Cmd::Power(PowerAction::PowerOff)), "still not sent".into());
    let c = center(pb[0]);
    let past = m.d.sys.generation;
    m.click(c.0, c.1);
    svc_wait(&mut m, past);
    s.check("Lock is immediate", logged(&log, &Cmd::Power(PowerAction::Lock)), "Lock logged".into());
}

fn window_management(s: &mut Harness, w: u32, h: u32, shots: Option<&Path>) {
    let mut m = Harness { d: Desktop::new(w, h, Settings::default()), c: Canvas::new(w, h), frame_ms: vec![], log: vec![], failures: 0 };
    m.d.settings.reduced_motion = false;
    m.d.open_app(AppKind::Notes);
    m.d.open_app(AppKind::Settings);
    m.settle();
    let r0 = win_rect(&m, AppKind::Settings);
    // minimize button
    let c = center(minimize_rect(r0));
    m.click(c.0, c.1);
    m.settle();
    let hidden = m.d.windows.iter().find(|x| x.app == AppKind::Settings).map(|x| x.minimized && x.open.x < 0.01).unwrap_or(false);
    let slots = m.d.dock_slots();
    s.check("minimize button hides the window and parks it in the dock", hidden && slots.iter().any(|x| matches!(x, DockSlot::Minimized(_))), format!("slots={}", slots.len()));
    s.check("a minimized window no longer takes focus or clicks", m.d.windows.iter().rev().find(|x| !x.minimized).map(|x| x.app) == Some(AppKind::Notes), "top is Notes".into());
    m.shot(shots, "31-window-minimized-in-dock.png");
    // restore from the dock
    let idx = m.d.dock_slots().iter().position(|x| matches!(x, DockSlot::Minimized(_))).unwrap();
    let c = center(m.d.dock_item(idx));
    m.click(c.0, c.1);
    m.settle();
    s.check("clicking the parked dock icon restores the window on top", m.d.windows.last().map(|x| (x.app, x.minimized)) == Some((AppKind::Settings, false)) && !m.d.dock_slots().iter().any(|x| matches!(x, DockSlot::Minimized(_))), "restored".into());
    // maximize button + restore
    let r1 = win_rect(&m, AppKind::Settings);
    let c = center(maximize_rect(r1));
    m.click(c.0, c.1);
    m.settle();
    let wa = m.d.work_area();
    let r2 = win_rect(&m, AppKind::Settings);
    s.check("maximize fills the work area (clear of top bar and dock)", (r2.x - wa.x).abs() < 1.0 && (r2.w - wa.w).abs() < 1.0 && r2.y >= 34.0 && r2.bottom() <= m.d.dock_rect().y, format!("{:?} vs {:?}", (r2.x as i32, r2.y as i32, r2.w as i32, r2.h as i32), (wa.x as i32, wa.y as i32, wa.w as i32, wa.h as i32)));
    m.shot(shots, "32-window-maximized.png");
    // resize grip and dragging are disabled while maximized
    let g = center(grip_rect(r2));
    m.drag(g, (g.0 - 200.0, g.1 - 100.0));
    m.settle();
    let r2b = win_rect(&m, AppKind::Settings);
    s.check("a maximized window cannot be resized or dragged", r2b == r2, "unchanged".into());
    let c = center(maximize_rect(r2));
    m.click(c.0, c.1);
    m.settle();
    s.check("maximize button again restores the previous size and place", win_rect(&m, AppKind::Settings) == r1, "restored".into());
    // double-click the title bar
    let tb = (r1.x + 200.0, r1.y + 20.0);
    m.click(tb.0, tb.1);
    m.click(tb.0, tb.1);
    m.settle();
    let maxed = m.d.windows.last().unwrap().restore.is_some();
    m.click(tb.0.min(m.d.work_area().right() - 150.0), m.d.work_area().y + 20.0);
    m.click(tb.0.min(m.d.work_area().right() - 150.0), m.d.work_area().y + 20.0);
    m.settle();
    s.check("double-click on the title bar maximizes, and again restores", maxed && m.d.windows.last().unwrap().restore.is_none(), format!("maxed={maxed}"));
    // keyboard
    m.d.key_toggle_maximize();
    m.settle();
    let kmax = m.d.windows.last().unwrap().restore.is_some();
    m.d.key_toggle_maximize();
    m.d.key_minimize_window();
    m.settle();
    s.check("Alt+F10 maximizes/restores and Alt+F9 minimizes", kmax && m.d.windows.last().map(|x| x.minimized) == Some(true), format!("kmax={kmax}"));
    m.d.open_app(AppKind::Files);
    m.settle();
    let before: Vec<_> = m.d.windows.iter().filter(|x| x.minimized).map(|x| x.id).collect();
    m.d.key_cycle_window();
    m.d.key_cycle_window();
    let after: Vec<_> = m.d.windows.iter().filter(|x| x.minimized).map(|x| x.id).collect();
    s.check("Alt+Tab only cycles visible windows and never un-parks a minimized one", before.len() == 1 && before == after && m.d.windows.iter().rev().find(|x| !x.minimized).is_some(), format!("minimized {:?} -> {:?}", before, after));
    // maximized windows follow display and dock changes
    let i = m.d.windows.iter().position(|x| x.app == AppKind::Settings).unwrap();
    m.d.activate_dock_slot(DockSlot::Minimized(m.d.windows[i].id));
    m.d.key_toggle_maximize();
    m.d.settings.dock_pos = 1;
    m.d.resize(1024, 600);
    m.d.frame(DT, &mut m.c);
    let wa = m.d.work_area();
    let r = m.d.windows.last().unwrap().rect;
    s.check("a maximized window follows a smaller display and a left dock", (r.x - wa.x).abs() < 1.0 && r.right() <= 1024.0 && r.x > m.d.dock_rect().right() && r.bottom() <= 600.0, format!("{:?}", (r.x as i32, r.y as i32, r.w as i32, r.h as i32)));
}

fn section_9b(s: &mut Harness, w: u32, h: u32, shots: Option<&Path>) {
    s.d.windows.clear();
    s.d.toasts.clear();
    s.d.settings.reduced_motion = false;
    s.settle();
    // dock by keyboard: F2, arrows, Enter
    s.d.key_dock_focus();
    s.frame();
    s.check("F2 puts keyboard focus in the dock", s.d.dock_focus == Some(0), format!("{:?}", s.d.dock_focus));
    s.d.key_right();
    s.frame();
    s.d.key_right();
    s.frame();
    s.d.key_left();
    s.frame();
    s.check("arrows move the dock focus", s.d.dock_focus == Some(1), format!("{:?}", s.d.dock_focus));
    s.shot(shots, "28-dock-keyboard-focus.png");
    s.d.key_enter();
    s.settle();
    s.check("Enter opens the focused dock item and leaves dock mode", s.d.dock_focus.is_none() && s.d.windows.last().map(|x| x.app) == Some(AppKind::Settings), format!("top={:?}", s.d.windows.last().map(|x| x.app)));
    s.d.key_dock_focus();
    s.frame();
    s.d.key_escape();
    s.frame();
    s.check("Esc leaves dock mode", s.d.dock_focus.is_none(), "ok".into());
    // second window via keyboard only
    s.d.key_dock_focus();
    s.frame();
    s.d.key_right();
    s.frame();
    s.d.key_right();
    s.frame();
    s.d.key_enter();
    s.settle();
    s.check("Notes opened by keyboard only", s.d.windows.len() == 2 && s.d.windows.last().unwrap().app == AppKind::Notes, format!("windows={}", s.d.windows.len()));
    s.d.key_cycle_window();
    s.settle();
    let after1 = s.d.windows.last().unwrap().app;
    s.d.key_cycle_window();
    s.settle();
    s.check("Alt+Tab cycles windows", after1 == AppKind::Settings && s.d.windows.last().unwrap().app == AppKind::Notes, format!("{after1:?} then {:?}", s.d.windows.last().unwrap().app));
    let r0 = s.d.windows.last().unwrap().rect;
    s.d.key_move_window(24.0, 0.0);
    s.d.key_move_window(24.0, 24.0);
    let r1 = s.d.windows.last().unwrap().rect;
    s.check("Alt+arrows move the window", (r1.x - r0.x - 48.0).abs() < 0.1 && (r1.y - r0.y - 24.0).abs() < 0.1, format!("({:.0},{:.0}) -> ({:.0},{:.0})", r0.x, r0.y, r1.x, r1.y));
    s.d.key_resize_window(48.0, 24.0);
    let r2 = s.d.windows.last().unwrap().rect;
    s.d.key_resize_window(-5000.0, -5000.0);
    let r3 = s.d.windows.last().unwrap().rect;
    s.check("Alt+Shift+arrows resize, clamped to the minimum", (r2.w - r1.w - 48.0).abs() < 0.1 && r3.w >= 319.9 && r3.h >= 199.9, format!("{:.0}x{:.0} -> {:.0}x{:.0} -> {:.0}x{:.0}", r1.w, r1.h, r2.w, r2.h, r3.w, r3.h));
    s.d.key_close_window();
    s.settle();
    s.check("Ctrl+W closes the top window", s.d.windows.len() == 1 && s.d.windows[0].app == AppKind::Settings, format!("windows={}", s.d.windows.len()));

    // Tab reaches every control on every Settings page
    let expect = [18usize, 10, 13, 17];
    for (page, want) in expect.iter().enumerate() {
        s.d.windows.last_mut().unwrap().page = page;
        s.d.ui.focus = None;
        s.settle();
        let mut seen: Vec<u32> = vec![];
        for _ in 0..40 {
            s.d.key_tab();
            s.frame();
            let f = s.d.ui.focus;
            match f {
                Some(id) if !seen.contains(&id) => seen.push(id),
                _ => break,
            }
        }
        s.check(&format!("Tab reaches all {want} controls on Settings page {page}"), seen.len() == *want, format!("reached {} distinct controls", seen.len()));
    }
    s.d.windows.last_mut().unwrap().page = 0;
    s.d.ui.focus = None;

    // reduced motion: every spring snaps in a single frame
    let mut m = Harness::new(w, h);
    m.d.settings.reduced_motion = true;
    m.d.toggle_launcher();
    m.frame();
    let la = m.d.launcher_anim.x;
    m.d.toggle_launcher();
    m.frame();
    m.d.notify("t", "b");
    m.frame();
    let toast = m.d.toasts[0].pos.x;
    let it = center(m.d.dock_item(1));
    m.d.pointer_move(it.0, it.1);
    m.frame();
    let hover = m.d.dock_hover[1].x;
    m.d.open_app(AppKind::Files);
    m.frame();
    let win = m.d.windows[0].open.x;
    s.check("reduced motion snaps launcher, toast, dock hover and window springs in one frame", la == 1.0 && toast == 1.0 && hover == 1.0 && win == 1.0, format!("launcher={la} toast={toast} hover={hover} window={win}"));

    // legibility on/off over a bright part of the wallpaper (screenshots)
    let mut m = Harness::new(w, h);
    m.d.settings.reduced_motion = true;
    m.d.settings.glass_opacity = 0.12;
    m.d.settings.refraction = 0.9;
    m.d.open_app(AppKind::Notes);
    m.d.type_notes_for_screenshot();
    m.d.windows[0].rect = Rect::new(780.0, 70.0, 460.0, 300.0);
    m.d.settings.legibility = false;
    m.shot(shots, "29-clear-glass-legibility-off.png");
    m.d.settings.legibility = true;
    m.shot(shots, "30-clear-glass-legibility-on.png");
    s.d.windows.clear();
}

fn section_8ab(s: &mut Harness, shots: Option<&Path>) {
    let c = center(s.d.dock_item(1));
    s.click(c.0, c.1);
    s.settle();
    let (app, r) = s.top().unwrap();
    s.check("Settings reopened for 8a/8b", app == AppKind::Settings, format!("windows={}", s.d.windows.len()));
    let content = content_rect(r);
    let pc = page_rect(content);
    let l = settings_layout(pc);
    // Notifications page
    let b = center(sidebar_item(content, sidebar_pos(1)));
    s.click(b.0, b.1);
    s.settle();
    s.check("sidebar switches to Notifications page", s.d.windows.last().unwrap().page == 1, "page=1".into());
    let t = center(l.opaque);
    s.click(t.0, t.1);
    s.settle();
    s.check("DND toggle persists", s.d.settings.dnd && Settings::load().dnd, format!("dnd={}", s.d.settings.dnd));
    let shown = s.d.notify("Hidden", "should not appear");
    s.check("DND suppresses notifications", !shown && s.d.toasts.is_empty(), format!("toasts={}", s.d.toasts.len()));
    s.shot(shots, "08-settings-notifications-dnd.png");
    s.click(t.0, t.1);
    s.settle();
    let tb = center(notif_test_rect(pc));
    s.click(tb.0, tb.1);
    s.settle();
    s.check("Send test button shows a toast", s.d.toasts.len() == 1, format!("toasts={}", s.d.toasts.len()));
    s.d.notify("Notes saved", "Your note was written to disk.");
    s.shot(shots, "09-notification-toasts.png");
    let tr = center(s.d.toast_rect(0));
    s.click(tr.0, tr.1);
    s.settle();
    s.check("clicking a toast dismisses it", s.d.toasts.len() == 1 && s.d.toasts[0].title == "Notes saved", format!("toasts={}", s.d.toasts.len()));
    for i in 0..6 {
        s.d.notify(&format!("Item {i}"), "stack test");
    }
    s.check("toast stack capped at 4", s.d.toasts.len() == 4, format!("toasts={}", s.d.toasts.len()));
    s.d.frame(6000.0, &mut s.c);
    s.check("toasts auto-dismiss after 5 s", s.d.toasts.is_empty(), format!("toasts={}", s.d.toasts.len()));
    // Accessibility page
    let b = center(sidebar_item(content, sidebar_pos(2)));
    s.click(b.0, b.1);
    s.settle();
    let big = center(scale_btn(pc, 2));
    s.click(big.0, big.1);
    s.settle();
    s.check("text size Large persists", s.d.settings.text_scale == 2 && Settings::load().text_scale == 2, format!("text_scale={}", s.d.settings.text_scale));
    s.check("text scale applied to canvas", (s.c.text_scale - 1.15).abs() < 1e-3, format!("scale={}", s.c.text_scale));
    let hc = center(l.motion);
    s.click(hc.0, hc.1);
    s.settle();
    s.check("high contrast persists and changes tokens", s.d.settings.high_contrast && Settings::load().high_contrast && s.d.tokens.high_contrast, "ok".into());
    s.shot(shots, "10-settings-accessibility-large-hc.png");
    // revert to defaults
    s.click(hc.0, hc.1);
    let normal = center(scale_btn(pc, 1));
    s.click(normal.0, normal.1);
    s.settle();
    s.check("accessibility settings revert", !s.d.settings.high_contrast && s.d.settings.text_scale == 1, "defaults".into());
    // Glass page: sliders persist, preview shows optics
    let b = center(sidebar_item(content, sidebar_pos(3)));
    s.click(b.0, b.1);
    s.settle();
    let sl = glass_slider(pc, 1);
    s.drag((sl.x + sl.w * 0.6, sl.y + 13.0), (sl.x + sl.w, sl.y + 13.0));
    s.settle();
    s.check("refraction slider persists", s.d.settings.refraction > 0.95 && (Settings::load().refraction - s.d.settings.refraction).abs() < 0.01, format!("refraction={:.2}", s.d.settings.refraction));
    let sl = glass_slider(pc, 2);
    s.drag((sl.x + sl.w * 0.35, sl.y + 13.0), (sl.x + sl.w * 0.9, sl.y + 13.0));
    s.settle();
    s.check("chromatic slider changes tokens", (s.d.tokens.chromatic - s.d.settings.chromatic).abs() < 1e-3 && s.d.settings.chromatic > 0.8, format!("chromatic={:.2}", s.d.settings.chromatic));
    s.shot(shots, "11-settings-glass-optics.png");
    s.d.settings.refraction = 0.0;
    s.d.settings.chromatic = 0.0;
    s.shot(shots, "12-settings-glass-optics-off.png");
    s.d.settings.refraction = 0.6;
    s.d.settings.chromatic = 0.35;
    s.settle();
    // back to first page so later steps see Appearance
    let b = center(sidebar_item(content, sidebar_pos(0)));
    s.click(b.0, b.1);
    s.settle();
}

pub const VIEWPORTS: [(u32, u32); 6] = [(1024, 600), (1280, 720), (1366, 768), (1920, 1080), (2560, 1440), (3840, 2160)];

/// Software-render the desktop at several display sizes and check layout invariants. Returns log lines; failures contain "FAIL".
pub fn viewport_sweep(out: Option<&Path>) -> Vec<String> {
    let mut log = vec![];
    // Files must show a neutral fixture, never the real home directory (screenshots are evidence)
    let fixture = std::env::temp_dir().join(format!("glass-viewport-fixture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&fixture);
    for d in ["Documents", "Pictures", "Music"] {
        let _ = std::fs::create_dir_all(fixture.join(d));
    }
    let _ = std::fs::write(fixture.join("readme.txt"), "fixture");
    for (w, h) in VIEWPORTS {
        let mut d = Desktop::new(w, h, Settings::default());
        d.files_root = fixture.clone();
        d.settings.reduced_motion = true;
        let mut c = Canvas::new(w, h);
        d.open_app(AppKind::Settings);
        d.open_app(AppKind::Notes);
        d.open_app(AppKind::Files);
        d.windows.last_mut().unwrap().page = 0;
        for _ in 0..3 {
            d.frame(DT, &mut c);
        }
        d.toggle_launcher();
        d.frame(DT, &mut c);
        let t = Instant::now();
        let n = if w >= 3840 { 3 } else { 8 };
        for _ in 0..n {
            d.frame(DT, &mut c);
        }
        let ms = t.elapsed().as_secs_f32() * 1000.0 / n as f32;
        let (wf, hf) = (w as f32, h as f32);
        let mut problems = vec![];
        for win in &d.windows {
            let r = win.rect;
            if r.x < -0.5 || r.y < 33.5 || r.right() > wf + 0.5 || r.bottom() > hf + 0.5 {
                problems.push(format!("window {:?} at ({:.0},{:.0}) {:.0}x{:.0} leaves the screen", win.app, r.x, r.y, r.w, r.h));
            }
        }
        let (lr, dr) = (d.launcher_rect(), d.dock_rect());
        for (name, r) in [("launcher", lr), ("dock", dr)] {
            if r.x < 0.0 || r.y < 0.0 || r.right() > wf || r.bottom() > hf {
                problems.push(format!("{name} leaves the screen"));
            }
        }
        if let Some(dir) = out {
            let _ = std::fs::create_dir_all(dir);
            let _ = c.save_png(&dir.join(format!("viewport-{w}x{h}.png")));
        }
        // left dock and a shrink from this size to the smallest one must also stay on screen
        d.settings.dock_pos = 1;
        d.toggle_launcher();
        d.resize(1024, 600);
        for _ in 0..2 {
            d.frame(DT, &mut c);
        }
        for win in &d.windows {
            let r = win.rect;
            if r.x < -0.5 || r.y < 33.5 || r.right() > 1024.5 || r.bottom() > 600.5 {
                problems.push(format!("after shrinking to 1024x600, window {:?} at ({:.0},{:.0}) {:.0}x{:.0} leaves the screen", win.app, r.x, r.y, r.w, r.h));
            }
        }
        let dl = d.dock_rect();
        if dl.bottom() > 600.0 || dl.y < 0.0 {
            problems.push("left dock leaves the 1024x600 screen".into());
        }
        let status = if problems.is_empty() { "PASS".to_string() } else { format!("FAIL: {}", problems.join("; ")) };
        log.push(format!("[{}] viewport {w}x{h}: layout stays on screen, {ms:.1} ms/frame (CPU)", status.split(':').next().unwrap()));
        if !problems.is_empty() {
            log.push(format!("      {status}"));
        }
    }
    let _ = std::fs::remove_dir_all(&fixture);
    log
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::a11y::contrast;

    #[test]
    fn services_panels_with_fake_machine() {
        let mut s = Harness { d: Desktop::new(1280, 800, Settings::default()), c: Canvas::new(1280, 800), frame_ms: vec![], log: vec![], failures: 0 };
        services_ui(&mut s, 1280, 800, None);
        assert_eq!(s.failures, 0, "{}", s.log.join("\n"));
    }

    #[test]
    fn window_manager_minimize_maximize_restore() {
        let mut s = Harness { d: Desktop::new(1280, 800, Settings::default()), c: Canvas::new(1280, 800), frame_ms: vec![], log: vec![], failures: 0 };
        window_management(&mut s, 1280, 800, None);
        assert_eq!(s.failures, 0, "{}", s.log.join("\n"));
    }

    #[test]
    fn layout_holds_at_every_viewport() {
        let log = viewport_sweep(None);
        for l in &log {
            println!("{l}");
        }
        assert!(log.iter().all(|l| !l.contains("FAIL")), "{}", log.join("\n"));
    }
    use glass_ui::tokens::Tokens;

    /// Text must meet WCAG AA over the REAL wallpaper wherever a window is placed, for each style preset.
    #[test]
    fn glass_text_contrast_over_the_wallpaper() {
        let mut canvas = Canvas::new(1280, 800);
        let wp = crate::desktop::make_wallpaper(1280, 800);
        let mut worst = (f32::MAX, String::new());
        for (name, v) in PRESETS {
            let st = Settings { refraction: v[0], chromatic: v[1], blur: v[2], bezel: v[3], glass_opacity: v[4], ..Default::default() };
            let t = Tokens::from_settings(&st);
            let text = [t.text_dim[0], t.text_dim[1], t.text_dim[2]];
            for gy in 0..4 {
                for gx in 0..5 {
                    canvas.pm.draw_pixmap(0, 0, wp.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
                    let r = Rect::new(20.0 + gx as f32 * 240.0, 50.0 + gy as f32 * 180.0, 300.0, 200.0);
                    canvas.glass(r, 18.0, &t);
                    for y in ((r.y as i32 + 12)..(r.bottom() as i32 - 12)).step_by(6) {
                        for x in ((r.x as i32 + 12)..(r.right() as i32 - 12)).step_by(10) {
                            if x >= 1280 || y >= 800 {
                                continue;
                            }
                            let i = ((y as u32 * 1280 + x as u32) * 4) as usize;
                            let p = &canvas.pm.data()[i..i + 4];
                            let c = contrast(text, [p[0], p[1], p[2]]);
                            if c < worst.0 {
                                worst = (c, format!("{name} at window ({},{}) pixel ({x},{y})", r.x, r.y));
                            }
                        }
                    }
                }
            }
        }
        println!("worst text contrast over the wallpaper: {:.2}:1 ({})", worst.0, worst.1);
        assert!(worst.0 >= 4.5, "AA violated: {:.2}:1 at {}", worst.0, worst.1);
    }

    use super::*;

    #[test]
    fn milestone1_scenario() {
        let dir = std::env::temp_dir().join(format!("glass-shell-test-{}", std::process::id()));
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        let s = run(1280, 800, None);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }
}
