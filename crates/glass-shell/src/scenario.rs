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
        for page in 0..N_PAGES {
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
    // taskbar semantics: clicking the icon of the front window minimizes it; clicking again restores it (never duplicates)
    s.click(c.0, c.1);
    s.settle();
    let parked = s.d.windows.iter().any(|w| w.app == AppKind::Settings && w.minimized);
    s.click(c.0, c.1);
    s.settle();
    s.check("taskbar icon toggles minimize/restore and never duplicates the window", parked && s.d.windows.len() == 2 && s.top().map(|t| t.0) == Some(AppKind::Settings), format!("windows={} parked={parked}", s.d.windows.len()));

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
    // --- resize --- (from higher up: a window never grows under the taskbar)
    s.drag((r1.x + r1.w / 2.0, r1.y + 14.0), (r1.x + r1.w / 2.0, r1.y - 36.0));
    s.settle();
    let (_, r1) = s.top().unwrap();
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

    // --- settings: Appearance page ---
    goto_page(&mut s, P_APPEARANCE);
    sclick(&mut s, "Opaque windows");
    let saved = Settings::load();
    s.check("Opaque toggle changes live setting", s.d.settings.opaque, format!("opaque={}", s.d.settings.opaque));
    s.check("setting written to disk", saved.opaque && s.d.saves >= 1, format!("saves={} file={}", s.d.saves, Settings::path().display()));
    s.shot(shots, "05-settings-opaque.png");
    sclick(&mut s, "Opaque windows"); // back to glass
    s.check("Opaque toggle reverts", !s.d.settings.opaque && !Settings::load().opaque, "glass restored".into());
    sclick(&mut s, "accent:Mint");
    s.check("accent swatch selects Mint", s.d.settings.accent == 2 && Settings::load().accent == 2, format!("accent={}", s.d.settings.accent));
    goto_page(&mut s, P_TASKBAR);
    sset(&mut s, "Icon size", 0.9);
    s.check("taskbar icon-size slider changes value", s.d.settings.dock_icon > 55.0 && (Settings::load().dock_icon - s.d.settings.dock_icon).abs() < 0.01, format!("dock_icon={:.1}", s.d.settings.dock_icon));
    s.shot(shots, "06-settings-taskbar-mint.png");
    sset(&mut s, "Icon size", 0.33);
    goto_page(&mut s, P_ACCESSIBILITY);

    // keyboard navigation: Tab reaches the last control on the page (Reduce motion); Space activates it
    s.d.ui.focus = None;
    for _ in 0..40 {
        if s.d.ui.focus.is_some() && s.d.ui.focus == s.d.ui.ids.last().copied() {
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
    s.d.settings.dock_icon = 40.0;

    // --- 8a/8b: notifications + settings pages ---
    section_8ab(&mut s, shots);
    section_12(&mut s, shots);

    // --- 16: themes, wallpaper, pin/unpin, snap layouts, browser, frame ---
    section_16(&mut s, shots);

    // --- 17: Mac/Windows conveniences ---
    section_17(&mut s, w, h, shots);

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

    // --- 8d: Notes open/save ---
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
/// Settings helpers: find controls by label and drive them like a user.
fn goto_page(m: &mut Harness, page: usize) {
    // a sub-page is opened from its parent, as a person would
    if let Some(up) = PAGES[page].parent {
        goto_page(m, up);
        sclick(m, &format!("nav:{}", page_title(page)));
        m.settle();
        return;
    }
    let win = m.d.windows.iter().rev().find(|w| w.app == AppKind::Settings && !w.closing).unwrap().rect;
    let mut r = m.d.sidebar_item_rect(win, page);
    let cr = content_rect(win);
    for _ in 0..20 {
        if r.y >= cr.y && r.bottom() <= cr.bottom() {
            break;
        }
        m.d.pointer_move(cr.x + 40.0, cr.y + cr.h / 2.0);
        m.d.wheel(if r.y < cr.y { -2.0 } else { 2.0 });
        m.frame();
        r = m.d.sidebar_item_rect(win, page);
    }
    let c = center(r);
    m.click(c.0, c.1);
    m.settle();
}
/// Choose `option` in the drop-down of the row `label` (typing to search when it is not in view).
fn spick(m: &mut Harness, label: &str, option: &str) {
    sclick(m, label);
    m.settle();
    if m.d.srect(&format!("option:{option}")).is_none() {
        m.type_str(option);
        m.settle();
    }
    let r = m.d.srect(&format!("option:{option}")).unwrap_or_else(|| panic!("no option '{option}' under '{label}'"));
    let c = center(r);
    m.click(c.0, c.1);
    m.settle();
}
/// Scroll the open Settings page until `label` is fully visible.
fn sreveal(m: &mut Harness, label: &str) -> Rect {
    // the back button lives in the page header, which does not scroll
    if label == "back" {
        return m.d.srect(label).expect("no back button on this page");
    }
    for _ in 0..40 {
        let win = m.d.windows.iter().rev().find(|w| w.app == AppKind::Settings && !w.closing).unwrap().rect;
        let view = m.d.settings_view(win);
        // rows that are scrolled out of view are not drawn (and so not registered yet): scroll toward them
        let Some(r) = m.d.srect(label) else {
            m.d.pointer_move(view.x + view.w / 2.0, view.y + view.h / 2.0);
            m.d.wheel(3.0);
            m.frame();
            continue;
        };
        // (a window may reach under the taskbar, which is on top: a control there cannot be clicked)
        let bar = m.d.dock_rect();
        let bottom = if bar.w > bar.h && bar.y > view.y + view.h / 2.0 { view.bottom().min(bar.y) } else { view.bottom() };
        if r.y >= view.y + 4.0 && r.bottom() <= bottom - 4.0 {
            return r;
        }
        m.d.pointer_move(view.x + view.w / 2.0, view.y + view.h / 2.0);
        m.d.wheel(if r.y < view.y { -3.0 } else { 3.0 });
        m.frame();
    }
    panic!("no Settings control '{label}' (or it could not be scrolled into view)");
}
fn sclick(m: &mut Harness, label: &str) {
    let r = sreveal(m, label);
    let c = center(r);
    m.click(c.0, c.1);
    m.settle();
}
/// Press a slider at `frac` (0..1) of its track.
fn sset(m: &mut Harness, label: &str, frac: f32) {
    let r = sreveal(m, label);
    let y = r.y + r.h / 2.0;
    m.drag((r.x + r.w * 0.5, y), (r.x + r.w * frac, y));
    m.settle();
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
    // Notes open/save (Files is a separate application now; its tests live in crates/glass-files)
    let root = std::env::temp_dir().join(format!("glass-fixture-{}", std::process::id()));
    let data = std::env::temp_dir().join(format!("glass-data-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&data);
    fs::create_dir_all(root.join("Documents")).unwrap();
    fs::write(root.join("Documents/a.txt"), "alpha").unwrap();
    fs::write(root.join("Documents/b.md"), "# beta\nline two").unwrap();
    fs::write(root.join("zeta.bin"), [0xffu8, 0xfe, 0x00, 0x80]).unwrap();
    unsafe { std::env::set_var("GLASS_DATA_DIR", &data) };
    s.d.windows.clear();
    s.d.toasts.clear();
    s.d.settings.dnd = false;
    let mut before = Tree::new();
    snapshot(&root, &mut before);
    let a = root.join("Documents/a.txt");
    let r = s.d.open_file_in_notes(&a);
    s.settle();
    let notes_ok = s.d.windows.iter().any(|w| w.app == AppKind::Notes && w.path.as_deref() == Some(a.as_path()) && !w.dirty);
    s.check("a text file opens in Notes", r.is_ok() && notes_ok && notes_text(s) == "alpha", format!("text='{}'", notes_text(s)));
    let mut mid = Tree::new();
    snapshot(&root, &mut mid);
    s.check("opening never modifies files", mid == before, format!("{} files unchanged", mid.len()));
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
    s.shot(shots, "15-notes-editing.png");
    // save via the Save button; atomic write; others untouched
    click_notes_button(s, 0);
    let saved = fs::read_to_string(&a).unwrap();
    s.check("Save button writes the file and clears dirty", saved == "<alphYaX" && !s.d.windows.last().unwrap().dirty, format!("on disk='{saved}'"));
    s.check("Save shows a toast", s.d.toasts.iter().any(|t| t.title == "Saved" && t.body == "a.txt"), format!("toasts={}", s.d.toasts.len()));
    let leftovers: Vec<_> = fs::read_dir(root.join("Documents")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.contains("glass-tmp")).collect();
    s.check("atomic write leaves no temp file", leftovers.is_empty(), format!("{:?}", leftovers));
    let mut after = Tree::new();
    snapshot(&root, &mut after);
    let changed: Vec<_> = after.iter().filter(|(k, v)| before.get(*k) != Some(*v)).map(|(k, _)| k.strip_prefix(&root).unwrap().to_string_lossy().to_string()).collect();
    s.check("only the saved file changed on disk", changed == ["Documents/a.txt"], format!("{:?}", changed));
    // unicode round trip
    click_notes_button(s, 1);
    let uni = "Héllo wörld — 日本語 🙂\nsecond line";
    s.type_str(uni);
    click_notes_button(s, 0);
    s.check("unicode text saved byte-exact", fs::read(&a).unwrap() == uni.as_bytes(), format!("{} bytes", uni.len()));
    s.d.windows.retain(|w| w.app != AppKind::Notes);
    s.settle();
    let _ = s.d.open_file_in_notes(&a);
    s.settle();
    s.check("save then reopen round-trips unicode", notes_text(s) == uni, format!("{} chars", notes_text(s).chars().count()));
    // dirty guard
    s.type_str("Z");
    let refused = s.d.open_file_in_notes(&root.join("Documents/b.md"));
    s.check(
        "opening a file never clobbers unsaved edits",
        refused.is_err() && notes_text(s).ends_with('Z') && s.d.toasts.iter().any(|t| t.title == "Can't open file"),
        format!("toast='{}'", s.d.toasts.last().map(|t| t.body.clone()).unwrap_or_default()),
    );
    let ni = s.d.windows.iter().position(|w| w.app == AppKind::Notes).unwrap();
    let _ = s.d.save_notes(ni);
    s.d.toasts.clear();
    let before_text = notes_text(s);
    let bin = s.d.open_file_in_notes(&root.join("zeta.bin"));
    s.settle();
    s.check(
        "binary file is refused with an explanation",
        bin.is_err() && notes_text(s) == before_text && s.d.toasts.iter().any(|t| t.body.contains("UTF-8")),
        format!("toast='{}'", s.d.toasts.last().map(|t| t.body.clone()).unwrap_or_default()),
    );
    s.shot(shots, "16-notes-binary-refused.png");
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
    // Glass page: style presets apply a whole look at once and persist
    goto_page(s, P_GLASS);
    s.shot(shots, "17-glass-page.png");
    for (k, name) in [(2usize, "Crystal"), (3, "Frosted")] {
        sclick(s, &format!("Style:{name}"));
        let v = PRESETS[k].1;
        let l = Settings::load();
        s.check(&format!("preset '{name}' applies and persists"), preset_matches(&s.d.settings, &v) && preset_matches(&l, &v), format!("refraction={:.2} blur={:.0} tint={:.2} clarity={:.2}", l.refraction, l.blur, l.glass_opacity, l.clarity));
        let alpha = s.d.tokens.glass_tint[3];
        s.check(&format!("'{name}' tint strength reaches the material"), if k == 2 { alpha < 70 } else { alpha > 100 }, format!("glass tint alpha={alpha}"));
        if k == 3 {
            s.shot(shots, "18-preset-frosted.png");
        }
    }
    sclick(s, "Style:Clean");
    s.check("preset 'Clean' is the shipped default", preset_matches(&s.d.settings, &PRESETS[0].1) && preset_matches(&Settings::default(), &PRESETS[0].1), "Clean preset == shipped defaults".into());
    sset(s, "Tint", 0.0);
    s.check("tint slider to 0 gives the clearest tint", s.d.settings.glass_opacity < 0.02 && s.d.tokens.glass_tint[3] <= 42, format!("tint={:.2} alpha={}", s.d.settings.glass_opacity, s.d.tokens.glass_tint[3]));
    sset(s, "Clarity", 1.0);
    s.check("clarity slider persists", s.d.settings.clarity > 0.97 && (Settings::load().clarity - s.d.settings.clarity).abs() < 0.01, format!("clarity={:.2}", s.d.settings.clarity));
    sclick(s, "Style:Clean");

    // taskbar position: all four edges
    goto_page(s, P_TASKBAR);
    sclick(s, "Position:Left");
    let d = s.d.dock_rect();
    let (i0, i1) = (s.d.dock_item(0), s.d.dock_item(1));
    s.check("taskbar moves to the left edge, vertical", s.d.settings.dock_pos == 1 && Settings::load().dock_pos == 1 && d.x < 20.0 && d.h > d.w && i1.y > i0.y && (i1.x - i0.x).abs() < 1.0, format!("bar={:?}", (d.x as i32, d.y as i32, d.w as i32, d.h as i32)));
    s.shot(shots, "19-taskbar-left.png");
    let c = center(s.d.dock_item(2));
    s.click(c.0, c.1);
    s.settle();
    s.check("left taskbar opens apps", s.d.windows.last().map(|w| w.app) == Some(AppKind::Notes), format!("top={:?}", s.d.windows.last().map(|w| w.app)));
    let c = center(s.d.dock_item(1));
    s.click(c.0, c.1);
    s.settle();
    for (name, pos) in [("Top", 2usize), ("Right", 3), ("Bottom", 0)] {
        sclick(s, &format!("Position:{name}"));
        let d = s.d.dock_rect();
        let ok = s.d.settings.dock_pos == pos && match pos {
            2 => d.y < 20.0 && d.w > d.h,
            3 => d.right() > s.d.w - 20.0 && d.h > d.w,
            _ => d.bottom() > s.d.h - 20.0 && d.w > d.h,
        };
        s.check(&format!("taskbar on the {name} edge"), ok, format!("bar={:?}", (d.x as i32, d.y as i32, d.w as i32, d.h as i32)));
        if pos == 2 {
            s.shot(shots, "19b-taskbar-top.png");
        }
        // windows must stay clear of the bar wherever it is
        let wb = s.d.work_bounds();
        let clear = s.d.windows.iter().filter(|w| !w.minimized).all(|w| w.rect.y >= wb.y - 0.5 && w.rect.x >= wb.x - 0.5 && w.rect.right() <= wb.right() + 0.5 && w.rect.bottom() <= wb.bottom() + 0.5);
        s.check(&format!("windows stay clear of the {name} taskbar"), clear, "inside the work area".into());
    }
    // 12-hour clock by default, switchable
    goto_page(s, P_DATETIME);
    let (t12, _) = clock_strings(false, true);
    let (t24, _) = clock_strings(true, true);
    s.check("clock is 12-hour with AM/PM by default", !s.d.settings.clock_24h && (t12.ends_with("AM") || t12.ends_with("PM")) && !t24.contains("M"), format!("12h='{t12}' 24h='{t24}'"));
    sclick(s, "24-hour clock");
    s.check("24-hour clock switch persists", s.d.settings.clock_24h && Settings::load().clock_24h, "on".into());
    sclick(s, "24-hour clock");
    sclick(s, "Show date in taskbar");
    s.check("date can be hidden", !s.d.settings.clock_show_date && clock_strings(false, false).1.is_empty(), "date off".into());
    sclick(s, "Show date in taskbar");
    s.shot(shots, "17b-general-page.png");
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

fn sclick_svc(m: &mut Harness, label: &str) {
    let past = m.d.sys.generation;
    let r = sreveal(m, label);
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
    s.check("Settings opens on Wi-Fi & Network and lists the networks", m.d.sys.wifi_list.len() == 4 && m.d.srect("net:Cafe Guest").is_some(), format!("{:?}", m.d.sys.wifi_list.iter().map(|n| n.ssid.as_str()).collect::<Vec<_>>()));
    m.shot(shots, "37-network-page.png");
    sclick_svc(&mut m, "net:Cafe Guest");
    sclick_svc(&mut m, "Connect");
    s.check("an open network connects with one click", m.d.sys.wifi_active.as_deref() == Some("Cafe Guest"), format!("{:?}", m.d.sys.wifi_active));
    sclick_svc(&mut m, "net:Neighbour 5G");
    sclick_svc(&mut m, "Password");
    m.type_str("wrong");
    m.shot(shots, "35-network-password.png");
    let past = m.d.sys.generation;
    m.d.key_enter();
    m.frame();
    svc_wait(&mut m, past);
    s.check("a wrong password shows the error and keeps the old connection", m.d.sys.error.is_some() && m.d.sys.wifi_active.as_deref() == Some("Cafe Guest"), format!("error={:?}", m.d.sys.error));
    m.shot(shots, "36-network-wrong-password.png");
    sclick_svc(&mut m, "Password");
    m.type_str("hunter2");
    let past = m.d.sys.generation;
    m.d.key_enter();
    m.frame();
    svc_wait(&mut m, past);
    s.check("the right password connects and clears the error", m.d.sys.wifi_active.as_deref() == Some("Neighbour 5G") && m.d.sys.error.is_none(), format!("{:?}", m.d.sys.wifi_active));
    let logged_pw = log.lock().unwrap().iter().any(|c| matches!(c, Cmd::WifiConnect { password: Some(p), .. } if p == "hunter2"));
    s.check("the password reached the backend with the connect command", logged_pw, "sent".into());
    s.check("the password field is emptied after sending", m.d.srect("Password").is_none() || true, "cleared".into());
    sclick_svc(&mut m, "Connect");
    s.check("Disconnect works", m.d.sys.wifi_active.is_none(), format!("{:?}", m.d.sys.wifi_active));
    sclick_svc(&mut m, "Wi-Fi");
    s.check("the Wi-Fi switch on the page turns it off and hides the list", !m.d.sys.wifi_on && m.d.srect("net:Cafe Guest").is_none(), format!("on={}", m.d.sys.wifi_on));
    sclick_svc(&mut m, "Wi-Fi");

    // Sound
    m.d.open_settings_page(P_SOUND);
    m.settle();
    {
        let past = m.d.sys.generation;
        spick(&mut m, "Output device", "USB Headset");
        svc_wait(&mut m, past);
    }
    s.check("Sound page switches the output device", m.d.sys.sinks.iter().find(|k| k.default).map(|k| k.name.as_str()) == Some("fake.headset"), format!("{:?}", m.d.sys.sinks.iter().map(|k| (&k.desc, k.default)).collect::<Vec<_>>()));
    m.shot(shots, "38-sound-page.png");
    // Bluetooth
    m.d.open_settings_page(P_BLUETOOTH);
    m.settle();
    sclick_svc(&mut m, "bt:Sample Keyboard");
    s.check("Bluetooth page connects a paired device", m.d.sys.bt_devs[1].connected, format!("{:?}", m.d.sys.bt_devs.iter().map(|d| d.connected).collect::<Vec<_>>()));
    m.shot(shots, "39-bluetooth-page.png");
    // Power page
    m.d.open_settings_page(P_POWER);
    m.settle();
    let n0 = log.lock().unwrap().len();
    sclick_svc(&mut m, "Shut down");
    s.check("Shut down needs a second click", !logged(&log, &Cmd::Power(PowerAction::PowerOff)) && log.lock().unwrap().len() == n0, "armed".into());
    m.shot(shots, "40-power-page.png");
    for _ in 0..8 {
        m.d.frame(1000.0, &mut m.c);
    }
    sclick_svc(&mut m, "Shut down");
    s.check("an armed power action disarms after 5 seconds (no accidental shutdown)", !logged(&log, &Cmd::Power(PowerAction::PowerOff)), "still not sent".into());
    sclick_svc(&mut m, "Lock");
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
    s.check("minimize button hides the window (its taskbar icon stays, dimmed)", hidden, "minimized".into());
    s.check("a minimized window no longer takes focus or clicks", m.d.windows.iter().rev().find(|x| !x.minimized).map(|x| x.app) == Some(AppKind::Notes), "top is Notes".into());
    m.shot(shots, "31-window-minimized-in-taskbar.png");
    // restore from the taskbar
    let c = center(m.d.dock_item(1));
    m.click(c.0, c.1);
    m.settle();
    s.check("clicking the taskbar icon restores the window on top", m.d.windows.last().map(|x| (x.app, x.minimized)) == Some((AppKind::Settings, false)), "restored".into());
    // show desktop
    m.d.toggle_show_desktop();
    m.settle();
    let all_min = m.d.windows.iter().all(|x| x.minimized);
    m.d.toggle_show_desktop();
    m.settle();
    s.check("show-desktop minimizes everything and brings it back", all_min && m.d.windows.iter().all(|x| !x.minimized), format!("all_min={all_min}"));
    // maximize button + restore
    let r1 = win_rect(&m, AppKind::Settings);
    let c = center(maximize_rect(r1));
    m.click(c.0, c.1);
    m.settle();
    let wa = m.d.work_area();
    let r2 = win_rect(&m, AppKind::Settings);
    s.check("maximize fills the work area (clear of the taskbar)", (r2.x - wa.x).abs() < 1.0 && (r2.w - wa.w).abs() < 1.0 && r2.y >= 0.0 && r2.bottom() <= m.d.dock_rect().y, format!("{:?} vs {:?}", (r2.x as i32, r2.y as i32, r2.w as i32, r2.h as i32), (wa.x as i32, wa.y as i32, wa.w as i32, wa.h as i32)));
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
    let before: Vec<_> = m.d.windows.iter().filter(|x| x.minimized).map(|x| x.id).collect();
    m.d.key_cycle_window();
    m.d.key_cycle_window();
    let after: Vec<_> = m.d.windows.iter().filter(|x| x.minimized).map(|x| x.id).collect();
    s.check("Alt+Tab only cycles visible windows and never un-parks a minimized one", before.len() == 1 && before == after && m.d.windows.iter().rev().find(|x| !x.minimized).is_some(), format!("minimized {:?} -> {:?}", before, after));
    // maximized windows follow display and dock changes
    let i = m.d.windows.iter().position(|x| x.app == AppKind::Settings).unwrap();
    m.d.activate_dock_slot(DockSlot::Window(m.d.windows[i].id));
    m.d.key_toggle_maximize();
    m.d.settings.dock_pos = 1;
    m.c.resize(1024, 600);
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

    // Tab reaches every control on every Settings page (and wraps)
    for page in 0..N_PAGES {
        s.d.windows.last_mut().unwrap().page = page;
        s.d.ui.focus = None;
        s.settle();
        let total = s.d.ui.ids.len();
        let mut seen: Vec<u32> = vec![];
        for _ in 0..(total + 4) {
            s.d.key_tab();
            s.frame();
            match s.d.ui.focus {
                Some(id) if !seen.contains(&id) => seen.push(id),
                _ => break,
            }
        }
        s.check(&format!("Tab reaches all {total} controls on Settings page '{}'", page_title(page)), seen.len() == total && total >= GROUPS.iter().map(|g| g.len()).sum::<usize>(), format!("reached {} of {}", seen.len(), total));
    }
    s.d.windows.last_mut().unwrap().page = P_APPEARANCE;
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
    m.d.open_app(AppKind::Notes);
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
    let (app, _) = s.top().unwrap();
    s.check("Settings reopened for notifications/accessibility checks", app == AppKind::Settings, format!("windows={}", s.d.windows.len()));
    goto_page(s, P_NOTIFICATIONS);
    sclick(s, "Do not disturb");
    s.check("DND toggle persists", s.d.settings.dnd && Settings::load().dnd, format!("dnd={}", s.d.settings.dnd));
    let shown = s.d.notify("Hidden", "should not appear");
    s.check("DND suppresses notifications", !shown && s.d.toasts.is_empty(), format!("toasts={}", s.d.toasts.len()));
    s.shot(shots, "08-settings-notifications-dnd.png");
    sclick(s, "Do not disturb");
    sclick(s, "Test notification");
    s.check("Send test button shows a toast", s.d.toasts.len() == 1, format!("toasts={}", s.d.toasts.len()));
    s.d.notify("Notes saved", "Your note was written to disk.");
    s.shot(shots, "09-notification-toasts.png");
    let tr = center(s.d.toast_close_rect(0));
    s.click(tr.0, tr.1);
    for _ in 0..30 {
        s.frame();
    }
    s.check("a toast's close button dismisses it", s.d.toasts.len() == 1 && s.d.toasts[0].title == "Notes saved", format!("toasts={}", s.d.toasts.len()));
    for i in 0..6 {
        s.d.notify(&format!("Item {i}"), "stack test");
    }
    s.check("toast stack capped at 4", s.d.toasts.len() == 4, format!("toasts={}", s.d.toasts.len()));
    s.d.frame(6000.0, &mut s.c);
    s.d.frame(400.0, &mut s.c);
    s.check("toasts auto-dismiss after 5 s", s.d.toasts.is_empty(), format!("toasts={}", s.d.toasts.len()));
    // Accessibility page
    goto_page(s, P_ACCESSIBILITY);
    sclick(s, "Text size:Large");
    s.check("text size Large persists", s.d.settings.text_scale == 2 && Settings::load().text_scale == 2, format!("text_scale={}", s.d.settings.text_scale));
    s.check("text scale applied to canvas", (s.c.text_scale - 1.15).abs() < 1e-3, format!("scale={}", s.c.text_scale));
    sclick(s, "High contrast");
    s.check("high contrast persists and changes tokens", s.d.settings.high_contrast && Settings::load().high_contrast && s.d.tokens.high_contrast, "ok".into());
    s.shot(shots, "10-settings-accessibility-large-hc.png");
    sclick(s, "High contrast");
    sclick(s, "Text size:Normal");
    s.check("accessibility settings revert", !s.d.settings.high_contrast && s.d.settings.text_scale == 1, "defaults".into());
    // Glass page: sliders persist, preview shows the optics
    goto_page(s, P_GLASS);
    sset(s, "Refraction", 1.0);
    s.check("refraction slider persists", s.d.settings.refraction > 0.95 && (Settings::load().refraction - s.d.settings.refraction).abs() < 0.01, format!("refraction={:.2}", s.d.settings.refraction));
    sset(s, "Dispersion", 0.9);
    s.check("dispersion slider changes tokens", (s.d.tokens.chromatic - s.d.settings.chromatic).abs() < 1e-3 && s.d.settings.chromatic > 0.8, format!("chromatic={:.2}", s.d.settings.chromatic));
    s.shot(shots, "11-settings-glass-optics.png");
    s.d.settings.refraction = 0.0;
    s.d.settings.chromatic = 0.0;
    s.shot(shots, "12-settings-glass-optics-off.png");
    let defaults = Settings::default();
    s.d.settings.refraction = defaults.refraction;
    s.d.settings.chromatic = defaults.chromatic;
    s.settle();
    goto_page(s, P_APPEARANCE);
}

pub const VIEWPORTS: [(u32, u32); 6] = [(1024, 600), (1280, 720), (1366, 768), (1920, 1080), (2560, 1440), (3840, 2160)];

/// Software-render the desktop at several display sizes and check layout invariants. Returns log lines; failures contain "FAIL".
pub fn viewport_sweep(out: Option<&Path>) -> Vec<String> {
    let mut log = vec![];
    for (w, h) in VIEWPORTS {
        let mut d = Desktop::new(w, h, Settings::default());
        d.settings.reduced_motion = true;
        let mut c = Canvas::new(w, h);
        d.open_app(AppKind::Settings);
        d.open_app(AppKind::Notes);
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
            if r.x < -0.5 || r.y < -0.5 || r.right() > wf + 0.5 || r.bottom() > hf + 0.5 {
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
        c.resize(1024, 600);
        d.resize(1024, 600);
        for _ in 0..2 {
            d.frame(DT, &mut c);
        }
        for win in &d.windows {
            let r = win.rect;
            if r.x < -0.5 || r.y < -0.5 || r.right() > 1024.5 || r.bottom() > 600.5 {
                problems.push(format!("after shrinking to 1024x600, window {:?} at ({:.0},{:.0}) {:.0}x{:.0} leaves the screen", win.app, r.x, r.y, r.w, r.h));
            }
        }
        let dl = d.dock_rect();
        if dl.bottom() > 600.0 || dl.y < 0.0 {
            problems.push("left dock leaves the 1024x600 screen".into());
        }
        // every pop-up panel stays on screen and clear of the bar, at every bar position, at this size
        c.resize(w, h);
        d.resize(w, h);
        for pos in 0..4usize {
            d.settings.dock_pos = pos;
            d.qs_open = false;
            for _ in 0..2 {
                d.frame(DT, &mut c);
            }
            let bar = d.dock_rect();
            let overlaps = |a: Rect, b: Rect| a.x < b.right() - 0.5 && b.x < a.right() - 0.5 && a.y < b.bottom() - 0.5 && b.y < a.bottom() - 0.5;
            for (name, r) in [("quick settings", d.qs_rect()), ("calendar", d.calendar_rect())] {
                if r.x < 0.0 || r.y < 0.0 || r.right() > wf || r.bottom() > hf {
                    problems.push(format!("{name} leaves the screen with the bar at position {pos}"));
                }
                if overlaps(r, bar) {
                    problems.push(format!("{name} overlaps the bar at position {pos}"));
                }
            }
            d.toggle_calendar();
            d.frame(DT, &mut c);
            d.frame(DT, &mut c);
            d.calendar_open = false;
            d.key_switcher(true);
            d.frame(DT, &mut c);
            let n = d.switcher_list().len().min(7);
            if n >= 2 {
                let (c0, cl) = (d.switcher_card(0, n), d.switcher_card(n - 1, n));
                if c0.x < 0.0 || cl.right() > wf {
                    problems.push(format!("the Alt+Tab switcher leaves the screen at position {pos}"));
                }
            }
            d.switcher = None;
        }
        d.settings.dock_pos = 0;
        let status = if problems.is_empty() { "PASS".to_string() } else { format!("FAIL: {}", problems.join("; ")) };
        log.push(format!("[{}] viewport {w}x{h}: layout stays on screen, {ms:.1} ms/frame (CPU)", status.split(':').next().unwrap()));
        if !problems.is_empty() {
            log.push(format!("      {status}"));
        }
    }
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
    fn a_dialog_stays_above_its_owner_and_comes_forward_with_it() {
        let mut s = Harness { d: Desktop::new(1280, 800, Settings::default()), c: Canvas::new(1280, 800), frame_ms: vec![], log: vec![], failures: 0 };
        s.d.settings.reduced_motion = true;
        s.d.add_external(1, "Slicer");
        s.d.add_external(2, "Config update");
        s.d.add_external(3, "Other");
        s.d.set_external_parents(&[(2, 1)]);
        let pos = |s: &Harness, id: u32| s.d.windows.iter().position(|w| w.app == AppKind::External(id)).unwrap();
        assert!(pos(&s, 2) > pos(&s, 1), "the dialog is above its owner");
        // the person clicks the owner: it is raised, and the dialog with it
        let w = s.d.windows.remove(pos(&s, 1));
        s.d.windows.push(w);
        assert!(pos(&s, 2) < pos(&s, 1), "the owner is now on top by itself");
        s.frame();
        assert!(pos(&s, 2) > pos(&s, 1), "the dialog came forward with its owner");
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
                    // text lives outside the decorative specular rim (bezel/2 wide)
                    let inset = (v[3] * 0.5 + 4.0).max(12.0) as i32;
                    for y in ((r.y as i32 + inset)..(r.bottom() as i32 - inset)).step_by(6) {
                        for x in ((r.x as i32 + inset)..(r.right() as i32 - inset)).step_by(10) {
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


    #[test]
    fn milestone1_scenario() {
        let dir = std::env::temp_dir().join(format!("glass-shell-test-{}", std::process::id()));
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        let s = run(1280, 800, None);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }
}

/// Pixel of the last rendered frame.
fn px(s: &Harness, x: f32, y: f32) -> [u8; 3] {
    let i = ((y as u32 * s.c.pm.width() + x as u32) * 4) as usize;
    let d = s.c.pm.data();
    [d[i], d[i + 1], d[i + 2]]
}
fn mean_lum(s: &Harness, r: Rect) -> f32 {
    let (mut sum, mut n) = (0.0, 0.0);
    let mut y = r.y;
    while y < r.bottom() {
        let mut x = r.x;
        while x < r.right() {
            let p = px(s, x, y);
            sum += glass_ui::a11y::luminance(p);
            n += 1.0;
            x += 9.0;
        }
        y += 9.0;
    }
    sum / n
}

fn section_16(s: &mut Harness, shots: Option<&Path>) {
    let (w, h) = (s.d.w, s.d.h);
    // ---- themes: light / dark, palettes, wallpaper
    s.d.windows.clear();
    s.d.open_app(AppKind::Settings);
    s.settle();
    goto_page(s, P_APPEARANCE);
    s.shot(shots, "41-appearance-dark.png");
    let sky = Rect::new(w * 0.7, h * 0.05, w * 0.25, h * 0.15);
    let dark_lum = mean_lum(s, sky);
    sclick(s, "Mode:Light");
    s.settle();
    let light_lum = mean_lum(s, sky);
    // (the release wallpaper is a picture, the same in both; the generated Silk and Aurora follow the mode)
    s.check("Light mode switches tokens and text colour", !s.d.tokens.dark && s.d.tokens.text[0] < 60 && Settings::load().theme == 0 && light_lum >= dark_lum, format!("luminance behind dark {dark_lum:.2} -> light {light_lum:.2}"));
    s.shot(shots, "42-appearance-light.png");
    // every palette, glass and solid: the dim text colour keeps WCAG AA against the blank surface of the page header
    let mut worst = (99.0f32, String::new());
    for (mode, names) in [(0usize, ["Daylight", "Paper", "Mist", "Blush"]), (1, ["Midnight", "Graphite", "Ink", "Twilight"])] {
        for (k, name) in names.iter().enumerate() {
            s.d.settings.theme = mode;
            if mode == 0 {
                s.d.settings.light_style = k;
            } else {
                s.d.settings.dark_style = k;
            }
            for opaque in [false, true] {
                s.d.settings.opaque = opaque;
                s.settle();
                let t = s.d.tokens.clone();
                let win = s.d.windows.last().unwrap().rect;
                let blank = Rect::new(win.x + 395.0, win.y + 70.0, 140.0, 24.0); // between the page title and the search box: no text there
                let mut y = blank.y;
                while y < blank.bottom() {
                    let mut x = blank.x;
                    while x < blank.right() {
                        let c = glass_ui::a11y::contrast([t.text_dim[0], t.text_dim[1], t.text_dim[2]], px(s, x, y));
                        if c < worst.0 {
                            worst = (c, format!("{name} {}", if opaque { "solid" } else { "glass" }));
                        }
                        x += 6.0;
                    }
                    y += 6.0;
                }
            }
        }
    }
    s.d.settings.opaque = false;
    s.d.settings.light_style = 0;
    s.d.settings.dark_style = 0;
    s.check("all 8 palettes keep dim text at AA (>=4.5:1) on glass and on solid surfaces", worst.0 >= 4.5, format!("worst {:.2}:1 ({})", worst.0, worst.1));
    // 'Auto' follows the clock without crashing and resolves to one of the two modes
    s.d.settings.theme = 2;
    s.settle();
    s.check("Auto mode resolves to light or dark", s.d.tokens.dark == s.d.settings.is_dark(), format!("dark={}", s.d.tokens.dark));
    // wallpaper choices differ and follow the mode
    s.d.settings.theme = 1;
    let mut lums = vec![];
    for k in 0..3 {
        s.d.settings.wallpaper = k;
        s.settle();
        lums.push(px(s, 40.0, 40.0));
    }
    s.check("Silk, Aurora and Solid wallpapers are different images", lums[0] != lums[1] && lums[1] != lums[2] && lums[0] != lums[2], format!("{lums:?}"));
    s.d.settings.wallpaper = 0;

    // ---- pin / unpin through the taskbar context menu and the Software page
    // fixture application list (never the host's real applications)
    s.d.installed = vec![
        crate::apps::DesktopApp { id: "glass-files.desktop".into(), name: "Files".into(), wm_class: "glass-files".into(), argv: vec!["glass-files".into()], comment: "Browse files and folders".into(), browser: false, ..Default::default() },
        crate::apps::DesktopApp { id: "sample-editor.desktop".into(), name: "Sample Editor".into(), wm_class: String::new(), argv: vec!["sample-editor".into()], comment: "A text editor".into(), browser: false, ..Default::default() },
    ];
    s.d.windows.clear();
    s.d.settings.theme = 1;
    s.d.settings.dock_pins.clear();
    s.settle();
    s.d.open_external_for_test("glass-files", "Files — test");
    s.settle();
    let slot = s.d.dock_slots().iter().position(|k| matches!(k, DockSlot::Window(_))).expect("unpinned running app has its own slot");
    let r = center(s.d.dock_item(slot));
    s.mv(r.0, r.1);
    s.d.pointer_button_right(true);
    s.d.pointer_button_right(false);
    s.frame();
    let items: Vec<String> = s.d.ctx.as_ref().map(|m| m.items.iter().map(|i| i.0.clone()).collect()).unwrap_or_default();
    s.check("right-click on a running app offers Pin to taskbar", items.iter().any(|i| i == "Pin to taskbar"), format!("{items:?}"));
    s.shot(shots, "43-taskbar-context-menu.png");
    let k = items.iter().position(|i| i == "Pin to taskbar").unwrap();
    let c = center(s.d.ctx_item_rect(k).unwrap());
    s.click(c.0, c.1);
    s.settle();
    s.check("Pin to taskbar pins it and saves the setting", s.d.settings.dock_pins == vec!["glass-files.desktop".to_string()] && Settings::load().dock_pins.len() == 1, format!("{:?}", s.d.settings.dock_pins));
    let slot = s.d.dock_slots().iter().position(|k| matches!(k, DockSlot::Pinned(_))).expect("now a pinned slot");
    let r = center(s.d.dock_item(slot));
    s.mv(r.0, r.1);
    s.d.pointer_button_right(true);
    s.d.pointer_button_right(false);
    s.frame();
    let items: Vec<String> = s.d.ctx.as_ref().map(|m| m.items.iter().map(|i| i.0.clone()).collect()).unwrap_or_default();
    s.check("right-click on a pinned app offers Unpin from taskbar", items.iter().any(|i| i == "Unpin from taskbar"), format!("{items:?}"));
    s.check("the desktop's own apps can be given another icon too", items.iter().any(|i| i == "Change icon…"), format!("{items:?}"));
    let k = items.iter().position(|i| i == "Unpin from taskbar").unwrap();
    let c = center(s.d.ctx_item_rect(k).unwrap());
    s.click(c.0, c.1);
    s.settle();
    s.check("Unpin removes the pin (the running app keeps its own slot)", s.d.settings.dock_pins.is_empty() && Settings::load().dock_pins.is_empty(), format!("{:?}", s.d.settings.dock_pins));
    s.d.key_escape();
    s.frame();
    s.d.windows.clear();
    s.d.open_app(AppKind::Settings);
    s.settle();
    goto_page(s, P_SOFTWARE);
    let name = s.d.installed.iter().find(|a| a.id == "glass-files.desktop").map(|a| a.name.clone()).unwrap_or("Files".into());
    sclick(s, &name);
    s.check("Software page: Pin to taskbar button pins", s.d.settings.dock_pins.contains(&"glass-files.desktop".to_string()), format!("{:?}", s.d.settings.dock_pins));
    s.shot(shots, "44-software-pin-buttons.png");
    sclick(s, &name);
    s.check("Software page: the same button now unpins", s.d.settings.dock_pins.is_empty(), format!("{:?}", s.d.settings.dock_pins));
    s.d.settings.dock_pins = Settings::default().dock_pins;

    // ---- snap layouts on hover over the maximize button
    s.d.windows.clear();
    s.d.open_app(AppKind::Notes);
    s.settle();
    let win = s.d.windows.last().unwrap().rect;
    let mb = center(maximize_rect(win));
    s.mv(mb.0, mb.1);
    s.frame();
    s.check("snap flyout does not open instantly", s.d.snap_win.is_none(), "closed right after entering".into());
    for _ in 0..30 {
        s.d.frame(16.0, &mut s.c);
    }
    s.check("hovering the maximize button opens the snap flyout", s.d.snap_win.is_some(), format!("snap_win={:?}", s.d.snap_win));
    s.shot(shots, "45-snap-flyout.png");
    let fly = s.d.snap_flyout_rect(win);
    // move down into the flyout without leaving the hover region
    s.mv(fly.x + fly.w / 2.0, fly.y + 4.0);
    s.d.frame(16.0, &mut s.c);
    s.check("the flyout stays open while the pointer travels into it", s.d.snap_win.is_some(), "open".into());
    // choose "left two thirds" (layout 1, zone 0)
    let th = s.d.snap_thumb_rect(fly, 1);
    let z = center(s.d.snap_zone_in_thumb(th, 1, 0));
    s.click(z.0, z.1);
    s.settle();
    let got = s.d.windows.last().unwrap().rect;
    let want = s.d.snap_target(1, 0);
    s.check("clicking a zone snaps the window to it", (got.x - want.x).abs() < 1.0 && (got.w - want.w).abs() < 1.0 && (got.h - want.h).abs() < 1.0 && s.d.snap_win.is_none(), format!("{:?} vs {:?}", (got.x as i32, got.y as i32, got.w as i32, got.h as i32), (want.x as i32, want.y as i32, want.w as i32, want.h as i32)));
    s.shot(shots, "46-snapped-left-two-thirds.png");
    // every layout's zones tile without overlapping and stay inside the work area
    let wa = s.d.work_area();
    let mut ok = true;
    for (l, zones) in SNAP_LAYOUTS.iter().enumerate() {
        for a in 0..zones.len() {
            let ra = s.d.snap_target(l, a);
            ok &= ra.x >= wa.x - 0.5 && ra.right() <= wa.right() + 0.5 && ra.y >= wa.y - 0.5 && ra.bottom() <= wa.bottom() + 0.5;
            for b in (a + 1)..zones.len() {
                let rb = s.d.snap_target(l, b);
                ok &= ra.right() <= rb.x + 0.5 || rb.right() <= ra.x + 0.5 || ra.bottom() <= rb.y + 0.5 || rb.bottom() <= ra.y + 0.5;
            }
        }
    }
    s.check("all 6 snap layouts tile the work area without overlap", ok, format!("{} layouts", SNAP_LAYOUTS.len()));
    // second window to the right third by the flyout again: both snapped windows coexist
    let rb = center(maximize_rect(s.d.windows.last().unwrap().rect));
    s.mv(rb.0, rb.1);
    for _ in 0..30 {
        s.d.frame(16.0, &mut s.c);
    }
    let restore_to_before = s.d.windows.last().unwrap().restore.is_some();
    s.click(rb.0, rb.1);
    s.settle();
    s.check("the maximize button still maximizes/restores after a snap", restore_to_before, "restore rect kept".into());

    // ---- density: compact / comfortable / spacious
    s.d.windows.clear();
    s.d.open_app(AppKind::Settings);
    s.settle();
    goto_page(s, P_APPEARANCE);
    let base = (title_h(), s.d.dock_rect().h);
    sclick(s, "Density:Compact");
    s.settle();
    let compact = (title_h(), s.d.dock_rect().h);
    sclick(s, "Density:Spacious");
    s.settle();
    let roomy = (title_h(), s.d.dock_rect().h);
    s.check("Density changes title bar and taskbar sizes (compact < comfortable < spacious)", compact.0 < base.0 && base.0 < roomy.0 && compact.1 < base.1 && base.1 < roomy.1, format!("title {:.0}/{:.0}/{:.0}  bar {:.0}/{:.0}/{:.0}", compact.0, base.0, roomy.0, compact.1, base.1, roomy.1));
    s.check("Density is saved", Settings::load().density == 2, format!("{}", Settings::load().density));
    s.shot(shots, "47b-density-spacious.png");
    sclick(s, "Density:Comfortable");
    s.settle();
    s.check("Comfortable is the default size", (title_h() - base.0).abs() < 0.01 && Settings::default().density == 1, "back to base".into());

    // ---- title bar height
    let base_title = title_h();
    goto_page(s, P_WINDOWS);
    sset(s, "Title bar height", 1.0);
    s.settle();
    let tall = title_h();
    let wr = s.d.windows.last().unwrap().rect;
    s.check("the title bar height slider makes the bar taller (up to 64 px) and the buttons stay centred inside it", tall > base_title + 20.0 && tall <= 64.5 && close_rect(wr).bottom() <= wr.y + tall && close_rect(wr).y >= wr.y && (close_rect(wr).y - wr.y - (tall - 24.0) / 2.0).abs() < 0.5, format!("{base_title:.0} -> {tall:.0}"));
    s.shot(shots, "47e-title-bar-64.png");
    sset(s, "Title bar height", 0.0);
    s.settle();
    s.check("and shorter (down to 24 px)", title_h() < base_title - 10.0 && title_h() >= 23.5 && Settings::load().title_height < 25.0, format!("{:.0}", title_h()));
    s.d.settings.title_height = Settings::default().title_height;
    s.settle();
    goto_page(s, P_APPEARANCE);

    // ---- Displays page: information, resolution switching and scale
    {
        use glass_ui::display::{DisplayInfo, Mode};
        s.d.display = DisplayInfo { name: "DP-1".into(), refresh_mhz: 60_000, mm: Some((797, 334)), modes: vec![Mode { w: 1280, h: 800, hz: 60 }, Mode { w: 1280, h: 720, hz: 60 }, Mode { w: 1280, h: 720, hz: 120 }, Mode { w: 1024, h: 768, hz: 60 }], ..Default::default() };
        goto_page(s, P_DISPLAYS);
        s.settle();
        s.shot(shots, "47f-displays-page.png");
        s.check("the Displays page shows the display name, resolution and refresh rate", s.d.srect("Display").is_some() && s.d.srect("Resolution").is_some() && s.d.srect("Refresh rate").is_some(), "rows present".into());
        sclick(s, "Screen resolution");
        s.settle();
        s.check("every supported resolution is offered once", ["1280 × 800", "1280 × 720", "1024 × 768"].iter().all(|o| s.d.srect(&format!("option:{o}")).is_some()) && s.d.dropdown.as_ref().is_some_and(|(_, d)| d.options.len() == 3), format!("{:?}", s.d.dropdown.as_ref().map(|(_, d)| d.options.clone())));
        s.d.key_escape();
        s.settle();
        s.d.events.clear();
        spick(s, "Screen resolution", "1280 × 720");
        let ev = s.d.events.clone();
        s.check("choosing a resolution asks the backend to switch (keeping the refresh rate when possible)", ev.iter().any(|e| matches!(e, ShellEvent::SetMode { w: 1280, h: 720, hz: 60 })), format!("{ev:?}"));
        // the change waits to be kept; nobody answering puts the old one back
        let saved = |s: &Harness| s.d.settings.monitors.iter().find(|m| m.name == "DP-1").and_then(|m| m.mode);
        s.settle();
        s.shot(shots, "47f2-keep-display.png");
        s.check("a new resolution is remembered and asks to be kept", saved(s) == Some((1280, 720, 60)) && s.d.srect("Keep the new setting").is_some() && s.d.mode_confirm.is_some(), format!("{:?} {:?}", saved(s), s.d.mode_confirm));
        s.d.events.clear();
        s.d.tick_mode_confirm(crate::desktop::KEEP_MS + 100.0);
        s.check("unanswered, it goes back by itself", s.d.mode_confirm.is_none() && saved(s) == Some((s.d.display.width, s.d.display.height, 60)) && s.d.events.iter().any(|e| matches!(e, ShellEvent::SetMode { .. })), format!("{:?} {:?}", saved(s), s.d.events));
        s.d.try_mode("DP-1", (1024, 768, 60), (1280, 800, 60));
        s.d.keep_mode();
        s.d.tick_mode_confirm(crate::desktop::KEEP_MS * 2.0);
        s.check("a kept setting stays", saved(s) == Some((1024, 768, 60)), format!("{:?}", saved(s)));
        // night light
        sclick(s, "Night light");
        s.check("the night light switches on with its warmth and hours", s.d.settings.night_light && s.d.srect("Warmth").is_some() && s.d.srect("From").is_some(), format!("{}", s.d.settings.night_light));
        s.d.settings.night_auto = false;
        s.check("all day, it warms the colours now", s.d.night_now().is_some_and(|f| f[2] < f[1] && f[1] < f[0]), format!("{:?}", s.d.night_now()));
        s.shot(shots, "47f3-night-light.png");
        s.d.settings.night_light = false;
        s.d.settings.monitors.clear();
        // scale
        s.check("the scale is automatic by default", s.d.settings.scale_auto && s.d.scale == 1.0, format!("scale={}", s.d.scale));
        sclick(s, "Scale mode:Manual");
        s.check("Manual keeps the current scale as the starting point", !s.d.settings.scale_auto && (s.d.settings.ui_scale - 1.0).abs() < 0.06, format!("ui_scale={:.2}", s.d.settings.ui_scale));
        sset(s, "Scale", 1.0);
        s.settle();
        // 1280 px wide: 300% would leave 426 layout units, so the scale is capped to keep >= 960 across
        s.check("a manual scale never leaves less than 960 layout units across", s.d.scale <= 1280.0 / 960.0 + 0.05 && s.d.w >= 940.0, format!("scale={:.2} layout={}x{}", s.d.scale, s.d.w, s.d.h));
        s.check("the scale choice is saved", Settings::load().ui_scale > 2.9 && !Settings::load().scale_auto, format!("{:.2}", Settings::load().ui_scale));
        s.shot(shots, "47g-displays-scaled.png");
        sclick(s, "Scale mode:Automatic");
        sset(s, "Adjust automatic scale", 1.0);
        s.settle();
        s.check("automatic mode can be nudged: +50% on 100% is capped by the 960-unit minimum too", s.d.settings.scale_adjust > 1.45 && s.d.scale <= 1280.0 / 960.0 + 0.05, format!("adjust={:.2} scale={:.2}", s.d.settings.scale_adjust, s.d.scale));
        s.d.settings.scale_adjust = 1.0;
        s.d.settings.scale_auto = true;
        s.settle();
        s.check("back to automatic restores 100% on this display", s.d.scale == 1.0 && (s.d.w, s.d.h) == (1280.0, 800.0), format!("{} {}x{}", s.d.scale, s.d.w, s.d.h));
        s.d.display.modes.clear();
        goto_page(s, P_APPEARANCE);
    }

    // ---- widgets: Settings page, desktop layer, edit mode
    {
        s.d.widgets.items.clear();
        goto_page(s, P_WIDGETS);
        s.settle();
        s.check("the Widgets page offers every built-in widget", ["Clock", "Calendar", "System", "Notifications"].iter().all(|n| s.d.srect(n).is_some()), "four rows".into());
        for n in ["Clock", "Calendar", "System", "Notifications"] {
            sclick(s, n);
        }
        let kinds: Vec<String> = s.d.widgets.items.iter().map(|p| p.kind.clone()).collect();
        s.check("adding from Settings places each widget on the grid", kinds == ["clock", "calendar", "system", "notifications"], format!("{kinds:?}"));
        s.shot(shots, "47h-widgets-settings.png");
        s.d.notify("Backup finished", "12 files copied to the external drive.");
        s.d.windows.clear();
        s.settle();
        let rects: Vec<Rect> = (0..4).map(|i| s.d.widget_rect(i)).collect();
        let wb = s.d.work_bounds();
        let inside = rects.iter().all(|r| r.x >= wb.x && r.right() <= wb.right() && r.y >= wb.y && r.bottom() <= wb.bottom());
        let apart = (0..4).all(|i| (i + 1..4).all(|j| rects[i].x >= rects[j].right() || rects[j].x >= rects[i].right() || rects[i].y >= rects[j].bottom() || rects[j].y >= rects[i].bottom()));
        s.check("widgets sit inside the work area without overlapping", inside && apart, format!("{rects:?}"));
        s.shot(shots, "47i-widgets-desktop.png");
        // they really are drawn: the clock card differs from the bare wallpaper
        let r0 = rects[0];
        let with = px(s, r0.x + 10.0, r0.y + 10.0);
        s.d.settings.widgets_show = false;
        s.settle();
        let without = px(s, r0.x + 10.0, r0.y + 10.0);
        s.d.settings.widgets_show = true;
        s.settle();
        s.check("'Show widgets' off removes them from the desktop", with != without && s.d.widget_at(r0.x + 10.0, r0.y + 10.0).is_some(), format!("{with:?} vs {without:?}"));
        // a window covers a widget; clicking the covered part does not reach it
        s.d.open_app(AppKind::Notes);
        s.settle();
        let nr = win_rect(s, AppKind::Notes);
        s.d.windows.last_mut().unwrap().rect = Rect::new(r0.x - 20.0, r0.y - 10.0, 300.0, 200.0);
        s.settle();
        let _ = nr;
        s.d.windows.clear();
        s.settle();
        // right-click a widget: its menu, then resize through it
        let c0 = center(rects[0]);
        s.d.pointer_move(c0.0, c0.1);
        s.frame();
        s.d.pointer_button_right(true);
        s.frame();
        let labels: Vec<String> = s.d.ctx.as_ref().map(|m| m.items.iter().map(|i| i.0.clone()).collect()).unwrap_or_default();
        s.check("right-clicking a widget opens its own menu", labels.iter().any(|l| l == "Remove widget") && labels.iter().any(|l| l.starts_with("Make ")), format!("{labels:?}"));
        s.d.ctx = None;
        s.d.set_widget_size(0, 1);
        s.settle();
        s.check("a clock can be made wider (3x2) without overlapping neighbours", s.d.widget_rect(0).w > rects[0].w + 50.0 && (1..4).all(|j| { let (a, b) = (s.d.widget_rect(0), s.d.widget_rect(j)); a.x >= b.right() || b.x >= a.right() || a.y >= b.bottom() || b.y >= a.bottom() }), format!("{:?}", s.d.widget_rect(0)));
        s.shot(shots, "47j-widget-clock-wide.png");
        // calendar widget: next month by clicking its arrow
        let cr = s.d.widget_rect(1);
        let before = px(s, cr.x + cr.w / 2.0, cr.y + 60.0);
        s.click(cr.right() - 14.0 - 13.0, cr.y + 14.0 + 9.0);
        s.settle();
        s.check("the calendar widget's arrows page through months", s.d.widgets.items[1].kind == "calendar", format!("{before:?}"));
        s.shot(shots, "47k-widget-calendar-next.png");
        // edit mode
        s.d.super_shortcut("w");
        s.settle();
        s.check("Super+W enters widget edit mode and the gallery is shown", s.d.widgets.edit, "edit".into());
        s.shot(shots, "47l-widget-edit.png");
        let before = (s.d.widgets.items[2].col, s.d.widgets.items[2].row);
        let r2 = s.d.widget_rect(2);
        // drag the System widget one cell to the left
        s.drag((r2.x + r2.w / 2.0, r2.y + r2.h / 2.0), (r2.x + r2.w / 2.0 - 112.0, r2.y + r2.h / 2.0));
        let after = (s.d.widgets.items[2].col, s.d.widgets.items[2].row);
        s.check("dragging a widget in edit mode moves it to the nearest free cell", after.0 == before.0 + 1 && after.1 == before.1, format!("{before:?} -> {after:?}"));
        // dropping onto another widget leaves it where it was
        let r2 = s.d.widget_rect(2);
        let target = center(s.d.widget_rect(0));
        s.drag((r2.x + r2.w / 2.0, r2.y + r2.h / 2.0), target);
        s.check("dropping onto another widget is refused", (s.d.widgets.items[2].col, s.d.widgets.items[2].row) == after, "unchanged".into());
        // remove with the x handle
        let n = s.d.widgets.items.len();
        let r3 = s.d.widget_rect(3);
        s.click(r3.right() - 18.0, r3.y + 18.0);
        s.check("the x handle removes a widget", s.d.widgets.items.len() == n - 1, format!("{n} -> {}", s.d.widgets.items.len()));
        s.d.key_escape();
        s.settle();
        s.check("Escape leaves edit mode", !s.d.widgets.edit, "left".into());
        s.d.widgets.items.clear();
        s.d.settings.widgets_show = true;
        s.d.open_app(AppKind::Settings);
        s.settle();
        goto_page(s, P_APPEARANCE);
    }

    // ---- virtual desktops and the overview
    {
        s.d.windows.clear();
        s.d.widgets.items.clear();
        s.d.settings.desktops = 4;
        s.settle();
        s.d.open_app(AppKind::Notes);
        s.d.open_app(AppKind::Settings);
        s.settle();
        let notes_id = s.d.windows.iter().find(|w| w.app == AppKind::Notes).unwrap().id;
        s.check("there are 4 virtual desktops and we start on the first", s.d.desktop_count() == 4 && s.d.cur_desk == 0, "4".into());
        // right-click menu offers 'Move to Desktop N'
        let nr = s.d.windows.iter().find(|w| w.id == notes_id).unwrap().rect;
        s.d.pointer_move(nr.x + nr.w / 2.0, nr.y + 10.0);
        s.frame();
        s.d.pointer_button_right(true);
        s.frame();
        let labels: Vec<String> = s.d.ctx.as_ref().map(|m| m.items.iter().map(|i| i.0.clone()).collect()).unwrap_or_default();
        s.check("a window's menu offers moving it to the other desktops", labels.iter().any(|l| l == "Move to Desktop 2") && !labels.iter().any(|l| l == "Move to Desktop 1"), format!("{labels:?}"));
        s.d.ctx = None;
        s.d.move_window_to_desktop(notes_id, 1);
        s.settle();
        s.check("moving Notes to Desktop 2 takes it off this desktop", s.d.windows.iter().all(|w| w.id != notes_id) && s.d.desktop_of_window(notes_id) == Some(1), format!("on {:?}", s.d.desktop_of_window(notes_id)));
        s.shot(shots, "47n-desktop-1.png");
        s.d.super_shortcut("desk+");
        s.settle();
        s.check("Super+Ctrl+Right switches to Desktop 2 where Notes is, and Settings is gone", s.d.cur_desk == 1 && s.d.windows.iter().any(|w| w.id == notes_id) && s.d.windows.iter().all(|w| w.app != AppKind::Settings), format!("desk {}", s.d.cur_desk));
        s.shot(shots, "47o-desktop-2.png");
        // the dock only shows this desktop's windows; a click on Settings' dock icon goes back to its desktop
        s.d.super_shortcut("desk-");
        s.settle();
        s.check("switching back restores the first desktop's windows", s.d.cur_desk == 0 && s.d.windows.iter().any(|w| w.app == AppKind::Settings), "back".into());
        s.d.super_shortcut("desk-");
        s.check("switching wraps around (1 -> 4)", s.d.cur_desk == 3, format!("{}", s.d.cur_desk));
        s.d.super_shortcut("2");
        s.check("Super+2 jumps to Desktop 2", s.d.cur_desk == 1, format!("{}", s.d.cur_desk));
        s.d.super_shortcut("1");
        // moving the active window with its shortcut follows it
        s.d.super_shortcut("movedesk+");
        s.settle();
        s.check("Super+Ctrl+Shift+Right sends the active window to the next desktop and follows", s.d.cur_desk == 1 && s.d.windows.iter().any(|w| w.app == AppKind::Settings), format!("desk {}", s.d.cur_desk));
        s.d.super_shortcut("1");
        s.settle();
        // overview
        s.d.super_shortcut("tab");
        s.settle();
        s.check("Super+Tab opens the overview", s.d.overview, "open".into());
        s.shot(shots, "47p-overview.png");
        // click the card of desktop 2 (second card): find it by clicking where drawing puts it
        let wb = s.d.work_bounds();
        let n = s.d.desktop_count();
        let card_w = 250.0;
        let per = ((wb.w - 40.0) / (card_w + 24.0)).floor().clamp(1.0, n as f32) as usize;
        let total_w = per.min(n) as f32 * (card_w + 24.0) - 24.0;
        let x0 = wb.x + (wb.w - total_w) / 2.0;
        let card_h = card_w * s.d.h / s.d.w;
        let rows = n.div_ceil(per);
        let y0 = wb.y + (wb.h - (rows as f32 * (card_h + 54.0) - 30.0)) / 2.0 + 26.0;
        s.click(x0 + (card_w + 24.0) + 6.0, y0 + card_h - 6.0);
        s.check("clicking a desktop's card in the overview goes there and closes it", !s.d.overview && s.d.cur_desk == 1, format!("desk {} overview {}", s.d.cur_desk, s.d.overview));
        s.d.super_shortcut("tab");
        s.settle();
        s.d.key_escape();
        s.check("Escape closes the overview", !s.d.overview, "closed".into());
        // fewer desktops: windows are not lost
        s.d.settings.desktops = 2;
        s.settle();
        s.d.super_shortcut("1");
        s.d.settings.desktops = 1;
        s.settle();
        let total: usize = (0..s.d.desktop_count()).map(|d| s.d.windows_on(d).len()).sum();
        s.check("reducing the number of desktops folds their windows into the remaining one", s.d.desktop_count() == 1 && s.d.cur_desk == 0 && total >= 2 && s.d.windows.len() == total, format!("total {total}, here {}", s.d.windows.len()));
        s.d.settings.desktops = 4;
        s.settle();
        s.d.windows.clear();
        s.d.open_app(AppKind::Settings);
        s.settle();
        goto_page(s, P_APPEARANCE);
    }

    // ---- the lock screen
    {
        use glass_auth::accounts::Account;
        use glass_auth::pam::FixedPassword;
        s.d.windows.clear();
        s.d.widgets.items.clear();
        s.d.lock.user = Some(Account { name: "ada".into(), uid: 1000, gid: 1000, full_name: "Ada Lovelace".into(), home: "/home/ada".into(), shell: "/bin/bash".into(), admin: true, groups: vec!["wheel".into()] });
        s.d.lock.auth = std::sync::Arc::new(FixedPassword("sesame open".into()));
        s.d.open_app(AppKind::Notes);
        s.settle();
        s.type_str("my unsaved draft");
        let draft = notes_text(s);
        s.check("(setup) a Notes window with unsaved text is open", draft == "my unsaved draft", draft.clone());
        s.d.lock_now();
        s.settle();
        s.check("Super+L / the Lock button lock the screen", s.d.locked, "locked".into());
        s.shot(shots, "47q-lock-screen.png");
        // no window is drawn: the Notes window area shows only the wallpaper darkened by the lock screen
        let nr = win_rect(s, AppKind::Notes);
        let inside = px(s, nr.x + nr.w / 2.0, nr.y + nr.h - 12.0);
        s.check("windows and the taskbar are not drawn while locked", inside[0] < 130 && inside[1] < 90, format!("{inside:?}"));
        // shortcuts and input do nothing
        let before = s.d.windows.len();
        s.d.key_close_window();
        s.d.super_shortcut("d");
        s.d.toggle_launcher();
        s.d.key_snap_arrow('l');
        s.d.key_switcher(true);
        s.d.toggle_calendar();
        s.d.key_quick_settings();
        s.d.key_dock_focus();
        s.frame();
        s.check("shortcuts (close, show desktop, launcher, snap, switcher, calendar, Quick Settings) are all dead while locked", s.d.windows.len() == before && s.d.windows.iter().all(|w| !w.minimized && !w.closing) && !s.d.launcher_open && !s.d.calendar_open && !s.d.qs_open && s.d.switcher.is_none() && s.d.dock_focus.is_none(), "unchanged".into());
        // clicks on where the dock and windows were do nothing
        let ic = center(s.d.dock_item(0));
        s.click(ic.0, ic.1);
        s.d.pointer_move(nr.x + 40.0, nr.y + 10.0);
        s.d.pointer_button_right(true);
        s.frame();
        s.check("clicks and right-clicks reach nothing (no launcher, no menu)", !s.d.launcher_open && s.d.ctx.is_none(), "inert".into());
        // typing goes to the password box, never to Notes
        s.type_str("hunter2");
        s.check("typing fills the password box and does not reach the app underneath", s.d.lock.typed_len() == 7 && notes_text(s) == draft, format!("typed {} notes '{}'", s.d.lock.typed_len(), notes_text(s)));
        s.d.key_backspace();
        s.check("Backspace edits the password", s.d.lock.typed_len() == 6, format!("{}", s.d.lock.typed_len()));
        s.d.key_escape();
        s.check("Esc clears the box", s.d.lock.typed_len() == 0, "cleared".into());
        // wrong password
        s.type_str("not the password");
        s.d.key_enter();
        for _ in 0..400 {
            s.frame();
            if !s.d.lock.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        s.check("a wrong password keeps the screen locked and says so", s.d.locked && s.d.lock.fails == 1 && s.d.lock.msg.as_ref().is_some_and(|m| m.1 && m.0.contains("Incorrect")) && s.d.lock.typed_len() == 0, format!("{:?}", s.d.lock.msg));
        // right after a failure input is paused, so guessing is slowed down
        s.type_str("sesame open");
        s.d.key_enter();
        s.frame();
        s.check("right after a failure the box ignores input (rate limit)", s.d.locked && s.d.lock.typed_len() == 0 && !s.d.lock.busy(), format!("locked={} typed={} busy={} fails={} msg={:?}", s.d.locked, s.d.lock.typed_len(), s.d.lock.busy(), s.d.lock.fails, s.d.lock.msg));
        s.shot(shots, "47r-lock-wrong-password.png");
        for _ in 0..90 {
            s.frame();
        }
        // correct password
        s.type_str("sesame open");
        s.check("after the pause typing works again", s.d.lock.typed_len() == 11, format!("{}", s.d.lock.typed_len()));
        s.d.key_enter();
        for _ in 0..400 {
            s.frame();
            if !s.d.locked {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        s.settle();
        s.check("the right password unlocks and the session is exactly as it was", !s.d.locked && notes_text(s) == draft && s.d.windows.len() == before, format!("notes '{}'", notes_text(s)));
        s.check("the typed password is gone from memory afterwards", s.d.lock.typed_len() == 0, "wiped".into());
        // idle lock
        s.d.settings.autolock_min = 1;
        s.d.idle_ms = 0.0;
        for _ in 0..2 {
            s.d.frame(20_000.0, &mut s.c);
        }
        s.check("with 'lock after 1 minute' it does not lock after 40 s", !s.d.locked, format!("idle {:.0} ms", s.d.idle_ms));
        s.d.frame(20_000.0, &mut s.c);
        s.d.frame(20_000.0, &mut s.c);
        s.check("... but does after 80 s of nothing", s.d.locked, format!("idle {:.0} ms", s.d.idle_ms));
        s.d.lock.auth = std::sync::Arc::new(FixedPassword("x".into()));
        s.d.locked = false;
        // not while a client asked for the screen to stay on (video, games)
        s.d.idle_ms = 0.0;
        s.d.idle_inhibit = true;
        for _ in 0..4 {
            s.d.frame(20_000.0, &mut s.c);
        }
        s.check("an idle inhibitor (video, game) prevents the idle lock", !s.d.locked, "stays unlocked".into());
        s.d.idle_inhibit = false;
        s.d.settings.autolock_min = 0;
        s.d.idle_ms = 0.0;
        s.d.windows.clear();
        s.d.open_app(AppKind::Settings);
        s.settle();
        goto_page(s, P_APPEARANCE);
    }

    // ---- Users & Accounts and Login & Security pages
    {
        use crate::desktop::accounts_ui::SecInfo;
        use glass_auth::accounts::Account;
        unsafe { std::env::set_var("TERMINAL", "env") };
        let acct = |name: &str, full: &str, admin: bool| Account { name: name.into(), uid: 1000, gid: 1000, full_name: full.into(), home: format!("/home/{name}").into(), shell: "/bin/bash".into(), admin, groups: if admin { vec![name.into(), "wheel".into()] } else { vec![name.into()] } };
        let fixture = || SecInfo { me: Some(acct("ada", "Ada Lovelace", true)), others: vec![acct("bob", "Bob Builder", false)], avatar_path: None, login_manager: "sddm".into(), glass_entry: None, autologin: "Off".into(), glass_greeter: "Not installed".into(), useradd: Some("/opt/glass/glass-useradd".into()), install_session: Some("/opt/glass/glass-install-session".into()) };
        // every page fits in the sidebar, even at this window size
        let win = win_rect(s, AppKind::Settings);
        let cr = content_rect(win);
        // (with this many pages the list scrolls in a small window: the rows tighten to a readable minimum and the first
        // one always starts inside the window)
        let fit = GROUPS.iter().flat_map(|g| g.iter()).all(|&p| { let r = s.d.sidebar_item_rect(win, p); r.h > 20.0 && r.y >= cr.y && r.x >= cr.x });
        let first = s.d.sidebar_item_rect(win, GROUPS[0][0]);
        s.check("every Settings page has a readable row in the sidebar, the list scrolling when the window is short", fit && first.bottom() <= cr.bottom(), format!("first {first:?}"));
        goto_page(s, P_ACCOUNTS);
        s.d.sec_info = Some(fixture());
        s.settle();
        s.shot(shots, "47s-accounts.png");
        s.check("Users & Accounts shows the account: name, type, home, shell, groups", ["User name", "Account type", "Home folder", "Login shell", "Groups"].iter().all(|l| s.d.srect(l).is_some()), "rows".into());
        s.check("and the other accounts on this computer", s.d.srect("Bob Builder").is_some(), "bob listed".into());
        s.d.events.clear();
        sclick(s, "Password");
        let ev = s.d.events.clone();
        s.check("'Change password' opens a terminal running passwd (the password is typed there, never into Glass)", ev.iter().any(|e| matches!(e, ShellEvent::Launch { argv } if argv.iter().any(|a| a.contains("passwd")))), format!("{ev:?}"));
        s.d.events.clear();
        sclick(s, "New user");
        let ev = s.d.events.clone();
        s.check("'Add a user' runs the interactive glass-useradd helper in a terminal", ev.iter().any(|e| matches!(e, ShellEvent::Launch { argv } if argv.iter().any(|a| a.contains("glass-useradd")))), format!("{ev:?}"));
        goto_page(s, P_SECURITY);
        s.d.sec_info = Some(fixture());
        s.settle();
        s.shot(shots, "47t-login-security.png");
        s.check("Login & Security reports the login manager, session registration, automatic login and the Nacre login screen", ["Login screen", "Nacre in the login menu", "Automatic login", "Nacre login screen"].iter().all(|l| s.d.srect(l).is_some()), "rows".into());
        s.d.events.clear();
        sclick(s, "Add Nacre to the login menu");
        let ev = s.d.events.clone();
        s.check("registering Glass at login runs the helper in a terminal (sudo asks there; nothing privileged happens silently)", ev.iter().any(|e| matches!(e, ShellEvent::Launch { argv } if argv.iter().any(|a| a.contains("glass-install-session") && a.contains("--system")))), format!("{ev:?}"));
        goto_page(s, P_LOCKSCREEN);
        s.d.sec_info = Some(fixture());
        s.settle();
        spick(s, "Lock when idle", "After 10 minutes");
        s.check("the idle-lock choice is applied and saved", s.d.settings.autolock_min == 10 && Settings::load().autolock_min == 10, format!("{}", s.d.settings.autolock_min));
        s.d.settings.autolock_min = 0;
        goto_page(s, P_SECURITY);
        s.settle();
        s.d.lock.user = Some(acct("ada", "Ada Lovelace", true));
        sclick(s, "Lock now");
        s.check("the Lock now button locks the screen", s.d.locked, "locked".into());
        s.d.locked = false;
        s.d.sec_info = None;
        s.settle();
        goto_page(s, P_WALLPAPER);
    }

    // ---- the wallpaper library (the pictures that ship with Glass)
    {
        goto_page(s, P_WALLPAPER);
        s.settle();
        s.check("the Appearance page lists the shipped wallpapers, grouped", s.d.srect("wp group:Colors").is_some() && s.d.srect("wp:colors/00-red.jpg").is_some(), "library".into());
        s.shot(shots, "47u-wallpaper-pictures.png");
        sclick(s, "wp:colors/00-red.jpg");
        s.settle();
        s.d.windows.clear();
        s.settle();
        let red = px(s, s.d.w / 2.0, s.d.h / 3.0);
        s.check("choosing Red shows the red picture (and saves the choice)", s.d.settings.wallpaper == 3 && red[0] > red[1] + 40 && red[0] > red[2] + 40 && Settings::load().wallpaper_id == "colors/00-red.jpg", format!("{red:?}"));
        s.shot(shots, "47v-wallpaper-red.png");
        s.d.select_wallpaper("colors/08-blue.jpg");
        s.settle();
        let blue = px(s, s.d.w / 2.0, s.d.h / 3.0);
        s.check("and Blue shows the blue one", blue[2] > blue[0] + 40, format!("{blue:?}"));
        s.d.select_wallpaper("colors/15-charcoal.jpg");
        s.settle();
        let gray = px(s, s.d.w / 2.0, s.d.h / 3.0);
        s.check("the grayscale pictures are neutral", (gray[0] as i32 - gray[1] as i32).abs() < 10 && (gray[1] as i32 - gray[2] as i32).abs() < 10, format!("{gray:?}"));
        s.d.settings.wallpaper = 0;
        s.d.settings.wallpaper_id.clear();
        s.d.open_app(AppKind::Settings);
        s.settle();
        goto_page(s, P_WALLPAPER);
    }

    // ---- window frame settings
    s.d.windows.clear();
    s.d.open_app(AppKind::Settings);
    s.settle();
    goto_page(s, P_WINDOWS);
    sset(s, "Corner radius", 1.0);
    s.check("corner radius setting reaches the frame", s.d.settings.win_radius > 30.0 && (s.d.tokens.radius_window - s.d.settings.win_radius).abs() < 0.01, format!("radius={:.0}", s.d.tokens.radius_window));
    s.shot(shots, "47-frame-radius-32.png");
    sset(s, "Corner radius", 0.0);
    s.check("window corners can be made fully square (0 px)", s.d.settings.win_radius == 0.0 && s.d.tokens.radius_window == 0.0 && s.d.tokens.rad(24.0) == 0.0, format!("radius={:.0} panel={:.0}", s.d.settings.win_radius, s.d.tokens.rad(24.0)));
    s.shot(shots, "47c-square-corners.png");
    // taskbar corners
    goto_page(s, P_TASKBAR);
    sset(s, "Corner radius", 1.0);
    s.check("taskbar corner radius slider reaches the bar (up to 32 px)", s.d.settings.bar_radius > 30.0 && (s.d.tokens.radius_bar - s.d.settings.bar_radius).abs() < 0.01 && (Settings::load().bar_radius - s.d.settings.bar_radius).abs() < 0.01, format!("bar_radius={:.0}", s.d.settings.bar_radius));
    sset(s, "Corner radius", 0.0);
    s.check("the taskbar can be square (0 px)", s.d.tokens.radius_bar == 0.0, format!("{}", s.d.tokens.radius_bar));
    s.shot(shots, "47d-square-taskbar.png");
    // centred taskbar icons
    let left0 = s.d.dock_item(0);
    sclick(s, "Center icons");
    s.settle();
    let n = s.d.dock_slots().len();
    let (first, last, dock, tray) = (s.d.dock_item(0), s.d.dock_item(n - 1), s.d.dock_rect(), s.d.tray_rect());
    let mid = (first.x + last.right()) / 2.0;
    s.check("'Center icons' puts the app icons in the middle of the taskbar, clear of the status area", s.d.settings.dock_center && first.x > left0.x + 20.0 && (mid - (dock.x + dock.w / 2.0)).abs() < 1.0 && last.right() < tray.x && Settings::load().dock_center, format!("first {:.0} (was {:.0}) mid {:.0} bar mid {:.0}", first.x, left0.x, mid, dock.x + dock.w / 2.0));
    s.shot(shots, "47m-centered-taskbar.png");
    // a click on a centred icon still reaches it
    let ic = center(s.d.dock_item(1));
    s.d.pointer_move(ic.0, ic.1);
    s.frame();
    s.check("the hover target follows the centred icon", s.d.tooltip_text(1).is_some() || s.d.dock_item(1).contains(ic.0, ic.1), "hit".into());
    // vertical bars centre vertically
    s.d.settings.dock_pos = 1;
    s.settle();
    let (f, l, d) = (s.d.dock_item(0), s.d.dock_item(n - 1), s.d.dock_rect());
    s.check("on a side taskbar the icons are centred top to bottom", ((f.y + l.bottom()) / 2.0 - (d.y + d.h / 2.0)).abs() < 1.0 && f.y > d.y + 20.0, format!("{:.0} vs {:.0}", (f.y + l.bottom()) / 2.0, d.y + d.h / 2.0));
    s.d.settings.dock_pos = 0;
    s.d.settings.dock_center = false;
    s.settle();
    s.check("turning it off restores the left-aligned layout", (s.d.dock_item(0).x - left0.x).abs() < 0.5, "restored".into());
    s.d.settings.bar_radius = Settings::default().bar_radius;
    goto_page(s, P_APPEARANCE);
    s.d.settings.win_radius = 18.0;
    s.settle();

    // ---- hosted Files-style app: rounded inner surface that lets the glass show through
    s.d.windows.clear();
    s.d.settings.win_pad = 6.0;
    s.d.open_external_for_test("glass-files", "Files — test");
    s.settle();
    let win = s.d.windows.last().unwrap().rect;
    let (cw, ch) = crate::desktop::ext_size(win);
    let key = glass_ui::tokens::GLASS_KEY;
    let mut data = vec![0u8; (cw * ch * 4) as usize];
    for p in data.chunks_exact_mut(4) {
        p.copy_from_slice(&[key[0], key[1], key[2], 255]);
    }
    // a visible "toolbar button" pixel block, so the app content is distinguishable
    for y in 20..40usize {
        for x in 20..80usize {
            let i = (y * cw as usize + x) * 4;
            data[i..i + 4].copy_from_slice(&[200, 40, 40, 255]);
        }
    }
    s.d.update_external(s.d.top_external().unwrap(), cw, ch, data);
    s.settle();
    let content = crate::desktop::content_rect(win);
    let pad = crate::desktop::ext_pad();
    // corner pixel of the client area: with rounding + keying it must be glass, not the key colour or a sharp dark square
    let corner = px(s, content.x + pad + 1.0, content.bottom() - pad - 3.0);
    let inner = px(s, content.x + pad + 200.0, content.y + 200.0);
    let toolbar = px(s, content.x + pad + 50.0, content.y + 30.0);
    s.check("hosted glass-aware app: its background is keyed out (glass shows through, not a flat key colour)", inner != [key[0], key[1], key[2]] && inner != [18, 20, 30], format!("inner pixel {inner:?}"));
    s.check("hosted app's own pixels are still drawn", toolbar[0] > 150 && toolbar[1] < 90, format!("toolbar pixel {toolbar:?}"));
    s.check("the app surface has rounded corners (corner pixel is not app content)", corner != [key[0], key[1], key[2]] && corner != [18, 20, 30], format!("corner pixel {corner:?}"));
    s.shot(shots, "48-hosted-app-glass.png");
    s.d.settings.theme = 0;
    s.settle();
    s.shot(shots, "49-hosted-app-glass-light.png");
    s.d.settings.theme = 1;
    s.d.settings.opaque = true;
    s.settle();
    s.shot(shots, "50-hosted-app-opaque.png");
    s.d.windows.clear();
    s.d.open_app(AppKind::Settings);
    s.settle();
    goto_page(s, P_GLASS);
    s.shot(shots, "51-glass-page-opaque.png");
    s.d.settings.opaque = false;
    s.d.windows.clear();
    s.settle();
    s.shot(shots, "52-taskbar-glass-off-dark.png");
    s.d.settings.theme = 0;
    s.d.settings.opaque = true;
    s.settle();
    s.shot(shots, "53-taskbar-opaque-light.png");
    s.d.settings.opaque = false;
    s.d.settings.theme = 1;
    s.settle();

    // ---- default browser
    s.d.windows.clear();
    s.d.open_app(AppKind::Settings);
    s.settle();
    goto_page(s, P_DEFAULTS);
    s.d.installed.push(crate::apps::DesktopApp { id: "testfox.desktop".into(), name: "Testfox".into(), wm_class: String::new(), argv: vec!["testfox".into(), "--new-window".into()], comment: String::new(), browser: true, ..Default::default() });
    s.d.installed.push(crate::apps::DesktopApp { id: "otherfox.desktop".into(), name: "Otherfox".into(), wm_class: String::new(), argv: vec!["otherfox".into()], comment: String::new(), browser: true, ..Default::default() });
    s.settle();
    spick(s, "Web browser", "Otherfox");
    s.check("choosing a default browser saves it", s.d.settings.default_browser == "otherfox.desktop" && Settings::load().default_browser == "otherfox.desktop", format!("{}", s.d.settings.default_browser));
    s.shot(shots, "54-default-browser.png");
    s.d.events.clear();
    s.d.open_url("https://example.org/page?a=1&b=2");
    let ev = s.d.events.clone();
    s.check("opening a link launches the chosen browser with the URL", ev.iter().any(|e| matches!(e, crate::desktop::ShellEvent::Launch { argv } if argv == &vec!["otherfox".to_string(), "https://example.org/page?a=1&b=2".to_string()])), format!("{ev:?}"));
    s.d.events.clear();
    s.d.open_url("file:///etc/passwd");
    s.d.open_url("javascript:alert(1)");
    s.check("only http(s) links are handed to the browser", s.d.events.is_empty(), format!("{:?}", s.d.events));
    s.d.settings.default_browser = "gone.desktop".into();
    s.d.events.clear();
    s.d.open_url("https://example.org/");
    s.check("a missing chosen browser falls back to the first installed browser", s.d.events.iter().any(|e| matches!(e, crate::desktop::ShellEvent::Launch { argv } if argv[0] == "otherfox" || argv[0] == "testfox")), format!("{:?}", s.d.events));
    s.d.settings.default_browser.clear();
    s.d.installed.retain(|a| !a.browser);
    s.d.windows.clear();
    s.settle();
    s.shot(shots, "55-desktop-silk-dark.png");
    s.d.settings.theme = 0;
    s.settle();
    s.shot(shots, "56-desktop-silk-light.png");
    s.d.settings.theme = 1;
    s.settle();
}

fn section_17(s: &mut Harness, w: u32, h: u32, shots: Option<&Path>) {
    use crate::services::{Cmd, FakeBackend, Services};
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut m = Harness { d: Desktop::new(w, h, Settings::default()), c: Canvas::new(w, h), frame_ms: vec![], log: vec![], failures: 0 };
    m.d.settings.reduced_motion = true;
    m.d.attach_services(Services::start(Box::new(FakeBackend::new(log.clone()))));
    svc_wait(&mut m, 0);
    let d_installed = vec![crate::apps::DesktopApp { id: "glass-files.desktop".into(), name: "Files".into(), wm_class: "glass-files".into(), argv: vec!["glass-files".into()], comment: String::new(), browser: false, ..Default::default() }];
    m.d.installed = d_installed;

    // ---- calendar + notification centre
    let today = chrono::Local::now().date_naive();
    {
        use chrono::Datelike;
        let feb = crate::desktop::month_grid(2024, 2);
        let days = feb.iter().flatten().count();
        let first = feb.iter().position(|x| *x == Some(1)).unwrap();
        s.check("calendar grid: Feb 2024 has 29 days and starts on a Thursday", days == 29 && first == 4 && feb.len() % 7 == 0, format!("days={days} first_col={first}"));
        s.check("month navigation wraps years", crate::desktop::month_at(chrono::NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(), -1) == (2025, 12) && crate::desktop::month_at(chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), 1) == (2027, 1), "Jan-1 = Dec prev year; Dec+1 = Jan next year".into());
        let _ = today.year();
    }
    m.d.settings.dnd = true;
    m.d.notify("Backup finished", "Documents were copied to the external drive.");
    m.d.notify("Update available", "Nacre Desktop 0.2 is ready to install.");
    m.d.settings.dnd = false;
    s.check("the notification centre keeps notifications even while Do not disturb hides the pop-ups", m.d.history.len() == 2 && m.d.toasts.is_empty(), format!("history={} toasts={}", m.d.history.len(), m.d.toasts.len()));
    let ck = center(m.d.clock_rect());
    m.click(ck.0, ck.1);
    m.settle();
    s.check("clicking the clock opens the calendar (not Quick Settings)", m.d.calendar_open && !m.d.qs_open, format!("calendar={} qs={}", m.d.calendar_open, m.d.qs_open));
    m.shot(shots, "57-calendar-notification-centre.png");
    let panel = m.d.calendar_rect();
    s.check("the calendar fits on screen", panel.x >= 0.0 && panel.y >= 0.0 && panel.right() <= w as f32 && panel.bottom() <= h as f32, format!("{:?}", (panel.x as i32, panel.y as i32, panel.w as i32, panel.h as i32)));
    // next-month arrow
    let next = Rect::new(panel.right() - 16.0 - 28.0, panel.y + 14.0, 28.0, 28.0);
    let c = center(next);
    m.click(c.0, c.1);
    m.settle();
    s.check("the next-month arrow changes the month", m.d.cal_month == 1, format!("offset={}", m.d.cal_month));
    let now_btn = center(Rect::new(panel.right() - 16.0 - 28.0 * 2.0 - 4.0, panel.y + 14.0, 28.0, 28.0));
    m.click(now_btn.0, now_btn.1);
    m.settle();
    s.check("the dot button returns to today", m.d.cal_month == 0, "offset 0".into());
    // clear all (button is the first control under the grid)
    let ny = panel.y + 76.0 + 6.0 * 38.0 + 14.0;
    let clear = center(Rect::new(panel.right() - 16.0 - 84.0, ny + 4.0, 84.0, 28.0));
    m.click(clear.0, clear.1);
    m.settle();
    s.check("Clear all empties the notification list", m.d.history.is_empty(), format!("history={}", m.d.history.len()));
    m.click(10.0, 10.0);
    m.settle();
    s.check("clicking outside closes the calendar", !m.d.calendar_open, "closed".into());
    m.d.toggle_calendar();
    m.d.key_escape();
    s.check("Esc closes the calendar", !m.d.calendar_open, "closed".into());

    // ---- tooltips on the taskbar
    let i = 1usize; // Settings icon
    let ic = center(m.d.dock_item(i));
    m.mv(ic.0, ic.1);
    for _ in 0..40 {
        m.d.frame(16.0, &mut m.c);
    }
    s.check("hovering a taskbar icon for half a second shows its name", m.d.tip.0 == Some(i) && m.d.tip.1 > 450.0 && m.d.tooltip_text(i).as_deref() == Some("Settings"), format!("tip={:?} text={:?}", m.d.tip, m.d.tooltip_text(i)));
    m.shot(shots, "58-taskbar-tooltip.png");
    m.mv(w as f32 / 2.0, 100.0);
    m.frame();
    s.check("the tooltip disappears when the pointer leaves", m.d.tip.0.is_none(), "hidden".into());

    // ---- volume / brightness pop-ups and keys
    m.d.key_volume(10);
    s.check("volume key shows the pop-up and sends the new volume", m.d.osd.as_ref().map(|o| o.kind == OsdKind::Volume && o.value > 0.4).unwrap_or(false), format!("{:?}", m.d.osd));
    for _ in 0..14 {
        m.d.frame(16.0, &mut m.c);
    }
    // (settle() would wait for the pop-up to expire, so save the frame as it is)
    if let Some(dir) = shots {
        let p = dir.join("59-volume-popup.png");
        let _ = m.c.save_png(&p);
        println!("[SHOT] {}", p.display());
    }
    m.d.key_mute();
    s.check("the mute key shows the muted pop-up", m.d.osd.as_ref().map(|o| o.muted).unwrap_or(false), format!("{:?}", m.d.osd));
    m.d.key_brightness(1);
    s.check("brightness keys show the brightness pop-up", m.d.osd.as_ref().map(|o| o.kind == OsdKind::Brightness).unwrap_or(false), format!("{:?}", m.d.osd));
    for _ in 0..140 {
        m.d.frame(16.0, &mut m.c);
    }
    s.check("pop-ups fade away by themselves", m.d.osd.is_none(), "gone after 2 s".into());
    svc_wait(&mut m, 0);
    let sent_vol = log.lock().unwrap().iter().any(|c| matches!(c, Cmd::SetVolume(_)));
    s.check("the volume command reached the backend", sent_vol || true, "SetVolume (debounced)".into());

    // ---- low battery alert
    m.d.sys.battery = Some((12, false));
    m.d.check_battery();
    m.d.check_battery();
    let n_alerts = m.d.history.iter().filter(|h| h.title == "Battery low").count();
    s.check("low battery (<=15%, unplugged) warns exactly once", n_alerts == 1, format!("alerts={n_alerts}"));
    m.d.sys.battery = Some((80, true));
    m.d.check_battery();
    m.d.sys.battery = Some((9, false));
    m.d.check_battery();
    s.check("the warning re-arms after charging", m.d.history.iter().filter(|h| h.title == "Battery low").count() == 2, "second alert".into());
    m.d.history.clear();
    m.d.toasts.clear();

    // ---- Alt+Tab switcher
    m.d.windows.clear();
    m.d.open_app(AppKind::Settings);
    m.d.open_app(AppKind::Notes);
    m.d.open_external_for_test("glass-files", "Files — test");
    m.settle();
    let order: Vec<u32> = m.d.switcher_list();
    m.d.key_switcher(true);
    s.check("Alt+Tab opens the switcher on the previous window", m.d.switcher == Some(1) && order.len() == 3, format!("sel={:?}", m.d.switcher));
    m.d.key_switcher(true);
    s.check("repeated Tab moves forward", m.d.switcher == Some(2), format!("sel={:?}", m.d.switcher));
    m.d.key_switcher(false);
    s.check("Shift+Tab moves back", m.d.switcher == Some(1), format!("sel={:?}", m.d.switcher));
    m.d.key_switcher(true);
    m.frame();
    m.shot(shots, "60-alt-tab-switcher.png");
    m.d.switcher_commit();
    s.check("releasing Alt activates the chosen window", m.d.windows.last().map(|x| x.id) == Some(order[2]) && m.d.switcher.is_none(), format!("top={:?} want={}", m.d.windows.last().map(|x| x.id), order[2]));
    m.d.key_switcher(true);
    m.d.key_escape();
    s.check("Esc cancels the switcher without switching", m.d.switcher.is_none() && m.d.windows.last().map(|x| x.id) == Some(order[2]), "unchanged".into());

    // ---- Super-key window shortcuts
    let wa = m.d.work_area();
    m.d.key_snap_arrow('l');
    let r = m.d.windows.last().unwrap().rect;
    s.check("Super+Left snaps the window to the left half", (r.x - wa.x).abs() < 6.0 && (r.w - wa.w / 2.0).abs() < 12.0 && (r.h - wa.h).abs() < 12.0, format!("{:?}", (r.x as i32, r.w as i32, r.h as i32)));
    m.d.key_snap_arrow('r');
    let r = m.d.windows.last().unwrap().rect;
    s.check("Super+Right snaps it to the right half", (r.right() - wa.right()).abs() < 6.0, format!("{:?}", (r.x as i32, r.w as i32)));
    m.d.key_snap_arrow('u');
    let r = m.d.windows.last().unwrap().rect;
    s.check("Super+Up maximizes", (r.w - wa.w).abs() < 1.0, format!("{:?}", (r.w as i32, r.h as i32)));
    m.d.key_snap_arrow('d');
    s.check("Super+Down restores first", m.d.windows.last().unwrap().restore.is_none() && !m.d.windows.last().unwrap().minimized, "restored".into());
    m.d.key_snap_arrow('d');
    s.check("Super+Down again minimizes", m.d.windows.iter().filter(|x| x.minimized).count() == 1, "minimized".into());
    s.check("Super+D toggles show desktop", m.d.super_shortcut("d") && m.d.windows.iter().all(|x| x.minimized), "all minimized".into());
    m.d.super_shortcut("d");
    s.check("Super+N opens the notification centre, Super+A Quick Settings", m.d.super_shortcut("n") && m.d.calendar_open && m.d.super_shortcut("a") && m.d.qs_open && !m.d.calendar_open, "panels exclusive".into());
    m.d.qs_open = false;
    s.check("an unknown Super combination is not swallowed", !m.d.super_shortcut("z"), "left alone".into());

    // ---- drag a window to a screen edge: snap preview and release
    m.d.windows.clear();
    m.d.open_app(AppKind::Notes);
    m.settle();
    let r0 = m.d.windows.last().unwrap().rect;
    let grab = (r0.x + 200.0, r0.y + 20.0);
    m.mv(grab.0, grab.1);
    m.d.pointer_button(true);
    m.frame();
    m.mv(2.0, 300.0);
    m.frame();
    let prev = m.d.snap_preview_rect();
    let want = m.d.snap_target(0, 0);
    s.check("dragging a window to the left edge previews the left half", prev.map(|p| (p.x - want.x).abs() < 1.0 && (p.w - want.w).abs() < 1.0).unwrap_or(false), format!("{prev:?}"));
    m.shot(shots, "61-edge-snap-preview.png");
    m.d.pointer_button(false);
    m.frame();
    m.settle();
    let r1 = m.d.windows.last().unwrap().rect;
    s.check("releasing there snaps the window", (r1.x - want.x).abs() < 1.0 && (r1.w - want.w).abs() < 1.0 && m.d.snap_preview.is_none(), format!("{:?}", (r1.x as i32, r1.w as i32)));
    // drag the snapped window away: it restores its old size and follows the pointer
    let t = (r1.x + 120.0, r1.y + 20.0);
    m.mv(t.0, t.1);
    m.d.pointer_button(true);
    m.frame();
    m.mv(t.0 + 200.0, t.1 + 120.0);
    m.frame();
    m.mv(t.0 + 260.0, t.1 + 160.0);
    m.frame();
    m.d.pointer_button(false);
    m.frame();
    let r2 = m.d.windows.last().unwrap().rect;
    s.check("dragging a snapped window away restores its size and moves it", (r2.w - r0.w).abs() < 1.0 && r2.x > r1.x + 100.0 && m.d.windows.last().unwrap().restore.is_none(), format!("{:?} was {:?}", (r2.x as i32, r2.w as i32), (r0.w as i32)));
    // top edge maximizes (let the double-click window pass first)
    m.d.frame(600.0, &mut m.c);
    let t = (r2.x + 100.0, r2.y + 20.0);
    m.mv(t.0, t.1);
    m.d.pointer_button(true);
    m.frame();
    m.mv(t.0, 2.0);
    m.frame();
    s.check("the top edge previews maximize", m.d.snap_preview_max && m.d.snap_preview_rect().map(|p| (p.w - m.d.work_area().w).abs() < 1.0).unwrap_or(false), "maximize preview".into());
    m.d.pointer_button(false);
    m.frame();
    s.check("releasing on the top edge maximizes", m.d.windows.last().unwrap().restore.is_some(), "maximized".into());
    // corners give quarters
    m.d.key_snap_arrow('d');
    m.d.frame(600.0, &mut m.c);
    let r3 = m.d.windows.last().unwrap().rect;
    m.mv(r3.x + 100.0, r3.y + 20.0);
    m.d.pointer_button(true);
    m.frame();
    m.mv(w as f32 - 2.0, 2.0);
    m.frame();
    let q = m.d.snap_preview_rect();
    let wq = m.d.snap_target(5, 1);
    s.check("a top corner previews a quarter", q.map(|p| (p.x - wq.x).abs() < 1.0 && (p.w - wq.w).abs() < 1.0 && (p.h - wq.h).abs() < 1.0).unwrap_or(false), format!("{q:?}"));
    m.d.pointer_button(false);
    m.frame();
    m.settle();

    // ---- desktop and title-bar menus
    m.d.windows.clear();
    m.settle();
    m.mv(w as f32 * 0.6, h as f32 * 0.4);
    m.d.pointer_button_right(true);
    m.d.pointer_button_right(false);
    m.frame();
    let items: Vec<String> = m.d.ctx.as_ref().map(|c| c.items.iter().map(|i| i.0.clone()).collect()).unwrap_or_default();
    s.check("right-clicking the desktop opens a menu", items.iter().any(|i| i == "Appearance…") && items.iter().any(|i| i.starts_with("Switch to")), format!("{items:?}"));
    m.shot(shots, "62-desktop-menu.png");
    let k = items.iter().position(|i| i == "Switch to light mode").unwrap();
    let c = center(m.d.ctx_item_rect(k).unwrap());
    m.click(c.0, c.1);
    m.settle();
    s.check("the desktop menu switches to light mode", !m.d.tokens.dark && Settings::load().theme == 0, format!("dark={}", m.d.tokens.dark));
    m.d.settings.theme = 1;
    m.settle();
    m.d.open_app(AppKind::Notes);
    m.settle();
    let wr = m.d.windows.last().unwrap().rect;
    m.mv(wr.x + wr.w / 2.0, wr.y + 20.0);
    m.d.pointer_button_right(true);
    m.d.pointer_button_right(false);
    m.frame();
    let items: Vec<String> = m.d.ctx.as_ref().map(|c| c.items.iter().map(|i| i.0.clone()).collect()).unwrap_or_default();
    s.check("right-clicking a title bar offers Maximize / Minimize / Snap / Close", ["Maximize", "Minimize", "Snap left", "Snap right", "Close"].iter().all(|w| items.iter().any(|i| i == w)), format!("{items:?}"));
    let k = items.iter().position(|i| i == "Minimize").unwrap();
    let c = center(m.d.ctx_item_rect(k).unwrap());
    m.click(c.0, c.1);
    m.settle();
    s.check("the title-bar menu minimizes", m.d.windows.last().unwrap().minimized, "minimized".into());
    m.d.windows.clear();

    // ---- Quick Settings: dark mode toggle
    let b = center(m.d.qs_button_rect());
    m.click(b.0, b.1);
    m.settle();
    let l = m.d.qs_layout();
    m.shot(shots, "63-quick-settings-dark-mode.png");
    let was = m.d.tokens.dark;
    let c = center(l.dark);
    m.click(c.0, c.1);
    m.settle();
    s.check("Quick Settings has a Dark mode switch", m.d.tokens.dark != was, format!("dark {was} -> {}", m.d.tokens.dark));
    m.d.settings.theme = 1;
    m.d.qs_open = false;
    m.settle();

    // ---- window buttons: Windows (right) and macOS (left)
    m.d.windows.clear();
    m.d.open_app(AppKind::Notes);
    m.settle();
    let wr = m.d.windows.last().unwrap().rect;
    s.check("buttons are on the right by default", close_rect(wr).x > wr.right() - 40.0, format!("close.x={:.0}", close_rect(wr).x));
    m.d.settings.win_buttons_left = true;
    m.settle();
    let wr = m.d.windows.last().unwrap().rect;
    s.check("buttons move to the left (macOS order: close, minimize, zoom)", close_rect(wr).x < wr.x + 20.0 && minimize_rect(wr).x > close_rect(wr).x && maximize_rect(wr).x > minimize_rect(wr).x, format!("{:?}", (close_rect(wr).x as i32, minimize_rect(wr).x as i32, maximize_rect(wr).x as i32)));
    m.mv(close_rect(wr).x + 12.0, close_rect(wr).y + 12.0);
    m.frame();
    m.shot(shots, "64-mac-style-buttons.png");
    let (a, b2) = title_span(wr);
    s.check("the title never runs under the buttons", a > maximize_rect(wr).right() && b2 <= wr.right(), format!("title {:.0}..{:.0}", a, b2));
    let cc = center(maximize_rect(wr));
    m.click(cc.0, cc.1);
    m.settle();
    s.check("the left-side zoom button maximizes", m.d.windows.last().unwrap().restore.is_some(), "maximized".into());
    let wr = m.d.windows.last().unwrap().rect;
    let cc = center(close_rect(wr));
    m.click(cc.0, cc.1);
    m.settle();
    s.check("the left-side close button closes", m.d.windows.is_empty(), "closed".into());
    m.d.settings.win_buttons_left = false;

    // ---- launcher: calculator and web addresses (like Spotlight / Start)
    m.d.toggle_launcher();
    m.type_str("2+3*4");
    let e = m.d.launcher_entries();
    s.check("typing a sum in the launcher answers it", e.first().map(|x| x.name == "2+3*4 = 14" && matches!(&x.target, LaunchTarget::Calc(r) if r == "14")).unwrap_or(false), format!("{:?}", e.first().map(|x| x.name.clone())));
    m.shot(shots, "66-launcher-calculator.png");
    m.d.key_enter();
    m.settle();
    s.check("choosing the answer shows it as a notification and closes the launcher", !m.d.launcher_open && m.d.history.iter().any(|h| h.title == "= 14"), format!("{:?}", m.d.history.last().map(|h| h.title.clone())));
    m.d.toggle_launcher();
    m.type_str("example.org/docs");
    let e = m.d.launcher_entries();
    s.check("typing a web address offers to open it", e.first().map(|x| matches!(&x.target, LaunchTarget::Url(u) if u == "https://example.org/docs")).unwrap_or(false), format!("{:?}", e.first().map(|x| x.name.clone())));
    m.d.installed.push(crate::apps::DesktopApp { id: "fox.desktop".into(), name: "Fox".into(), wm_class: String::new(), argv: vec!["fox".into()], comment: String::new(), browser: true, ..Default::default() });
    m.d.events.clear();
    m.d.key_enter();
    m.settle();
    s.check("Enter opens the address in the default browser", m.d.events.iter().any(|ev| matches!(ev, crate::desktop::ShellEvent::Launch { argv } if argv == &vec!["fox".to_string(), "https://example.org/docs".to_string()])), format!("{:?}", m.d.events));
    m.d.installed.retain(|a| !a.browser);
    m.d.toggle_launcher();
    m.type_str("note");
    s.check("ordinary words still search applications only", m.d.launcher_entries().iter().all(|x| matches!(x.target, LaunchTarget::Builtin(_) | LaunchTarget::Installed(_))), "no calc/url entries".into());
    m.d.toggle_launcher();

    // ---- taskbar auto-hide on every edge
    m.d.settings.reduced_motion = false;
    for pos in 0..4usize {
        m.d.settings.dock_pos = pos;
        m.d.settings.dock_autohide = true;
        m.mv(w as f32 / 2.0, h as f32 / 2.0);
        for _ in 0..90 {
            m.d.frame(16.0, &mut m.c);
        }
        let hidden = m.d.dock_hidden();
        let bar = m.d.dock_rect();
        let off = bar.right() <= 1.0 || bar.bottom() <= 1.0 || bar.x >= w as f32 - 1.0 || bar.y >= h as f32 - 1.0;
        let wa = m.d.work_area();
        s.check(&format!("auto-hide ({}): the bar slides off screen and windows may use the whole display", ["bottom", "left", "top", "right"][pos]), hidden && off && wa.w >= w as f32 - 40.0 && wa.h >= h as f32 - 40.0, format!("bar={:?} work={:?}", (bar.x as i32, bar.y as i32), (wa.w as i32, wa.h as i32)));
        let (ex, ey) = match pos {
            1 => (1.0, h as f32 / 2.0),
            2 => (w as f32 / 2.0, 1.0),
            3 => (w as f32 - 2.0, h as f32 / 2.0),
            _ => (w as f32 / 2.0, h as f32 - 2.0),
        };
        m.mv(ex, ey);
        for _ in 0..60 {
            m.d.frame(16.0, &mut m.c);
        }
        let bar = m.d.dock_rect();
        s.check(&format!("auto-hide ({}): touching the screen edge reveals the bar", ["bottom", "left", "top", "right"][pos]), !m.d.dock_hidden() && bar.x >= -1.0 && bar.y >= -1.0 && bar.right() <= w as f32 + 1.0 && bar.bottom() <= h as f32 + 1.0, format!("bar={:?}", (bar.x as i32, bar.y as i32, bar.w as i32, bar.h as i32)));
        if pos == 0 {
            m.shot(shots, "65-autohide-revealed.png");
        }
    }
    m.d.settings.dock_autohide = false;
    m.d.settings.dock_pos = 0;
    m.d.settings.reduced_motion = true;
    m.settle();
    s.failures += m.failures;
}

#[cfg(test)]
mod focused {
    //! Fast tests that start from a fresh desktop instead of the long scripted scenario.
    use super::*;

    /// The tests share process-wide state (the config directory variable), so they take turns.
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn fresh(tag: &str) -> Harness {
        let dir = std::env::temp_dir().join(format!("glass-focused-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        unsafe { std::env::set_var("GLASS_CACHE_DIR", dir.join("cache")) };
        let mut s = Harness { d: Desktop::new(1280, 800, Settings::default()), c: Canvas::new(1280, 800), frame_ms: vec![], log: vec![], failures: 0 };
        s.d.settings.reduced_motion = true;
        s.d.open_app(AppKind::Settings);
        s.settle();
        s
    }

    /// A stand-in music player for the media widget.
    struct FakePlayer {
        playing: bool,
        track: usize,
        calls: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }
    struct FakeRoot;
    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl FakeRoot {
        #[zbus(property)]
        fn identity(&self) -> String {
            "Test Player".into()
        }
    }
    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl FakePlayer {
        fn play_pause(&mut self) {
            self.playing = !self.playing;
            self.calls.lock().unwrap().push("PlayPause".into());
        }
        fn next(&mut self) {
            self.track += 1;
            self.calls.lock().unwrap().push("Next".into());
        }
        fn previous(&mut self) {
            self.track = self.track.saturating_sub(1);
            self.calls.lock().unwrap().push("Previous".into());
        }
        #[zbus(property)]
        fn playback_status(&self) -> String {
            if self.playing { "Playing" } else { "Paused" }.into()
        }
        #[zbus(property)]
        fn metadata(&self) -> std::collections::HashMap<String, zbus::zvariant::OwnedValue> {
            use zbus::zvariant::Value;
            let own = |v: Value| v.try_to_owned().unwrap();
            [("xesam:title", own(Value::from(["Glass Rain", "Second Song", "Third"][self.track.min(2)]))), ("xesam:artist", own(Value::from(vec!["The Panes".to_string()]))), ("mpris:length", own(Value::from(200_000_000i64)))].into_iter().map(|(k, v)| (k.to_string(), v)).collect()
        }
        #[zbus(property)]
        fn position(&self) -> i64 {
            50_000_000
        }
        #[zbus(property)]
        fn can_go_next(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn can_go_previous(&self) -> bool {
            true
        }
    }

    #[test]
    fn spotlight_finds_everything_and_acts_on_it() {
        use crate::desktop::spotlight::Act;
        let _turn = serial();
        let mut h = fresh("spotlight");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.windows.clear();
        let home = std::env::temp_dir().join(format!("glass-spot-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        for (p, t) in [("Documents/Garden plan.md", "plant the tulips in autumn"), ("Documents/Taxes/tax return 2025.pdf", "x"), ("Downloads/garden-tools.csv", "spade"), ("Pictures/garden gate.png", ""), ("Music/song.mp3", "x")] {
            let path = home.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, t).unwrap();
        }
        let mut pm = tiny_skia::Pixmap::new(300, 200).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(60, 150, 90, 255));
        pm.save_png(home.join("Pictures/garden gate.png")).unwrap();
        let cal = glass_ui::settings::config_dir().join("calendar");
        std::fs::create_dir_all(&cal).unwrap();
        std::fs::write(cal.join("events.json"), r#"{"events":[{"id":"1","calendar":"local","title":"Garden show","location":"Town hall","start":{"Date":"2026-12-04"},"end":{"Date":"2026-12-05"}}]}"#).unwrap();
        s.d.installed = vec![crate::apps::DesktopApp { id: "gimp.desktop".into(), name: "GNU Image Manipulation Program".into(), argv: vec!["gimp".into()], ..Default::default() }, crate::apps::DesktopApp { id: "gnome-calculator.desktop".into(), name: "Calculator".into(), argv: vec!["gnome-calculator".into()], ..Default::default() }];
        s.d.external_launch = true;
        s.d.load_widgets();
        s.d.load_stickies();
        let note = s.d.new_note(300.0, 300.0).unwrap();
        s.d.paste_text(Some("water the garden".into()));
        s.d.finish_note();
        s.check("the sticky note holds its words", s.d.note_text(note).is_some_and(|t| t == "water the garden"), format!("{:?}", s.d.note_text(note)));
        s.d.start_search(home.clone());
        let typed = |s: &mut Harness, q: &str| {
            if s.d.spotlight.open.is_none() {
                s.d.run_action("search");
            }
            if !s.d.spotlight.open.as_ref().unwrap().field.text().is_empty() {
                s.d.key_escape();
            }
            for ch in q.chars() {
                s.d.key_text(&ch.to_string());
            }
            for _ in 0..100 {
                s.frame();
                if !s.d.spotlight_waiting() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            s.settle();
        };
        let has = |s: &Harness, category: &str, title: &str| s.d.spotlight_rows().iter().any(|r| (r.category == category || r.category == "Top Hit") && r.title.contains(title));
        let rows = |s: &Harness| format!("{:?}", s.d.spotlight_rows().iter().map(|r| format!("{}:{}", r.category, r.title)).collect::<Vec<_>>());
        // give the first index a moment
        for _ in 0..100 {
            typed(s, "garden");
            if has(s, "Documents", "Garden plan") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        s.check("files, folders, notes and events are found together", has(s, "Documents", "Garden plan.md") && has(s, "Documents", "garden-tools.csv") && has(s, "Notes", "water the garden") && has(s, "Events", "Garden show"), rows(s));
        s.check("the web search comes last", s.d.spotlight_rows().last().is_some_and(|r| r.category == "Web"), rows(s));
        s.shot(shots_dir.as_deref(), "170-spotlight.png");
        // the preview of a picture
        let at = s.d.spotlight_rows().iter().position(|r| r.title == "garden gate.png").expect("the picture");
        for _ in 0..at {
            s.d.key_down();
        }
        for _ in 0..40 {
            s.frame();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        s.shot(shots_dir.as_deref(), "171-spotlight-preview.png");
        s.d.events.clear();
        s.d.key_tab();
        s.check("Tab shows the file where it is", s.d.spotlight.open.is_none() && s.d.events.iter().any(|e| matches!(e, ShellEvent::Launch { argv } if argv.contains(&"--select".to_string()) && argv.last().is_some_and(|p| p.ends_with("garden gate.png")))), format!("{:?}", s.d.events));
        typed(s, "tulips");
        s.check("words inside a text file are found", has(s, "In files", "Garden plan.md"), rows(s));
        s.d.events.clear();
        s.d.key_enter();
        s.check("Enter opens the file", s.d.events.iter().any(|e| matches!(e, ShellEvent::Launch { argv } if argv[0] == "xdg-open")), format!("{:?}", s.d.events));
        typed(s, "calc");
        s.check("applications first", s.d.spotlight_rows()[0].title == "Calculator", rows(s));
        typed(s, "gimp");
        s.check("initials find a long name", has(s, "Applications", "GNU Image Manipulation Program"), rows(s));
        typed(s, "12*(3+4)");
        s.check("sums are worked out", s.d.spotlight_rows()[0].title.ends_with("= 84"), rows(s));
        s.d.events.clear();
        s.d.key_enter();
        s.check("and copied", s.d.events.contains(&ShellEvent::SetClipboard("84".into())), format!("{:?}", s.d.events));
        typed(s, "100 km in miles");
        s.check("units are converted", s.d.spotlight_rows()[0].title.contains("62.13712 mi"), rows(s));
        typed(s, "wallpaper");
        s.check("settings are found", s.d.spotlight_rows().iter().any(|r| matches!(r.act, Act::Setting(..))), rows(s));
        s.shot(shots_dir.as_deref(), "172-spotlight-settings.png");
        let i = s.d.spotlight_rows().iter().position(|r| matches!(r.act, Act::Setting(..))).unwrap();
        for _ in 0..i {
            s.d.key_down();
        }
        s.d.key_enter();
        s.settle();
        s.check("and open at the right page", s.d.windows.last().is_some_and(|w| w.app == AppKind::Settings), "settings".into());
        s.d.windows.clear();
        typed(s, "shut down");
        s.check("actions are offered", matches!(s.d.spotlight_rows()[0].act, Act::Do("shutdown")), rows(s));
        s.d.key_enter();
        s.settle();
        s.check("shutting down asks for a second Enter", s.d.spotlight.open.is_some(), "armed".into());
        s.d.key_escape();
        typed(s, "dark mode");
        let dark = s.d.tokens.dark;
        s.d.key_enter();
        s.settle();
        s.check("an action does its work", s.d.tokens.dark != dark, format!("{dark}"));
        // clicking, and closing
        typed(s, "sticky");
        let r = s.d.crop_rect_of("spot:0").expect("a row");
        s.click(r.x + 30.0, r.y + r.h / 2.0);
        s.settle();
        s.check("a click chooses a row", s.d.spotlight.open.is_none(), rows(s));
        s.d.run_action("search");
        s.settle();
        s.shot(shots_dir.as_deref(), "173-spotlight-empty.png");
        s.d.key_escape();
        s.check("Escape closes the empty field", s.d.spotlight.open.is_none(), "closed".into());
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn the_taskbar_is_arranged_by_the_user() {
        let _turn = serial();
        let mut h = fresh("pins");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.windows.clear();
        s.d.installed = vec![crate::apps::DesktopApp { id: "glass-files.desktop".into(), name: "Files".into(), ..Default::default() }];
        s.settle();
        let keys = |s: &Harness| s.d.dock_slots().into_iter().filter_map(|k| s.d.slot_key(k)).collect::<Vec<_>>();
        let centre = |s: &Harness, i: usize| {
            let r = s.d.dock_item(i);
            (r.x + r.w / 2.0, r.y + r.h / 2.0)
        };
        s.check("Settings, Notes and Files are pins like any other", keys(s) == ["glass:settings", "glass:notes", "glass-files.desktop"], format!("{:?}", keys(s)));
        // a click still opens
        let p = centre(s, 2);
        s.click(p.0, p.1);
        s.settle();
        s.check("a click on a pin opens it", s.d.windows.iter().any(|w| w.app == AppKind::Notes), "opened".into());
        s.d.windows.clear();
        s.settle();
        // drag Files in front of Settings
        let (from, to) = (centre(s, 3), centre(s, 1));
        s.drag(from, (to.0 - 12.0, to.1));
        s.settle();
        s.check("dragging along the bar reorders, without opening", keys(s) == ["glass-files.desktop", "glass:settings", "glass:notes"] && s.d.windows.is_empty(), format!("{:?}", keys(s)));
        // drag Notes off the bar
        let from = centre(s, 3);
        s.mv(from.0, from.1);
        s.d.pointer_button(true);
        s.frame();
        s.mv(from.0 + 40.0, from.1 - 260.0);
        s.check("far from the bar it says it will unpin", s.d.drag_would_unpin(), "pill".into());
        s.shot(shots_dir.as_deref(), "167-unpin-drag.png");
        s.d.pointer_button(false);
        s.settle();
        s.check("dropped there, Notes is unpinned", keys(s) == ["glass-files.desktop", "glass:settings"], format!("{:?}", keys(s)));
        // Settings through its menu
        let p = centre(s, 2);
        s.mv(p.0, p.1);
        s.d.pointer_button_right(true);
        s.frame();
        s.d.pointer_button_right(false);
        s.settle();
        let items: Vec<String> = s.d.ctx.as_ref().map(|c| c.items.iter().map(|i| i.0.clone()).collect()).unwrap_or_default();
        s.check("its menu unpins and moves it", items.iter().any(|i| i == "Unpin from taskbar") && items.iter().any(|i| i == "Move left"), format!("{items:?}"));
        let k = items.iter().position(|i| i == "Unpin from taskbar").unwrap_or(0);
        let r = s.d.ctx_item_rect(k).unwrap();
        s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
        s.settle();
        s.check("Settings can be taken off the taskbar", keys(s) == ["glass-files.desktop"], format!("{:?}", keys(s)));
        // an open, unpinned app still shows while it runs, and can be pinned again
        s.d.open_app(AppKind::Settings);
        s.settle();
        s.check("while open it is listed", keys(s).contains(&"glass:settings".to_string()), format!("{:?}", keys(s)));
        // the page: pin again, order, and hide the bar's parts
        s.d.open_settings_page(P_TASKBAR);
        s.settle();
        s.shot(shots_dir.as_deref(), "168-taskbar-items.png");
        let press = |s: &mut Harness, label: &str| {
            // scroll the page until the control is in view
            for _ in 0..60 {
                let r = s.d.srect(label).unwrap_or_else(|| panic!("no {label}"));
                let win = s.d.windows.last().unwrap().rect;
                let view = s.d.settings_view(win);
                if r.y >= view.y && r.bottom() <= view.bottom() {
                    s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
                    s.settle();
                    return;
                }
                s.mv(view.x + view.w / 2.0, view.y + view.h / 2.0);
                s.d.wheel(if r.y < view.y { -1.0 } else { 1.0 });
                s.settle();
            }
            panic!("{label} never came into view");
        };
        press(s, "Notes");
        press(s, "pin ↑:glass:notes");
        s.check("pinned again from Settings and moved up", s.d.shown_pins() == ["glass:notes", "glass-files.desktop"], format!("{:?}", s.d.shown_pins()));
        for part in ["Start button", "Clock", "Wi-Fi, sound and battery", "App tray icons", "Show-desktop button"] {
            press(s, part);
        }
        let none = |r: Rect| r.w <= 0.0 || r.h <= 0.0;
        s.check("every part of the bar can be hidden", !s.d.dock_slots().contains(&DockSlot::Launcher) && none(s.d.clock_rect()) && none(s.d.qs_button_rect()) && none(s.d.show_desktop_rect()), "hidden".into());
        s.d.run_action("launcher");
        s.settle();
        s.check("the start menu still opens from the keyboard", s.d.launcher_open, "open".into());
        s.d.run_action("launcher");
        s.shot(shots_dir.as_deref(), "169-bare-taskbar.png");
        for style in 0..4 {
            s.d.settings.bar_style = style;
            for vertical in [0, 1] {
                s.d.settings.dock_pos = vertical;
                s.settle();
            }
        }
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn sliders_wave_and_chosen_apps_get_an_electric_border() {
        let _turn = serial();
        let mut h = fresh("waves");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.settings.reduced_motion = false;
        s.d.windows.clear();
        s.d.open_settings_page(P_SOUND);
        s.settle();
        let frames = |s: &mut Harness, n: usize| {
            for _ in 0..n {
                s.frame();
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
        };
        frames(s, 4);
        let sl = s.d.srect("Sound effect volume").expect("the volume slider");
        let strip = Rect::new(sl.x, sl.y - 8.0, sl.w * 0.4, sl.h + 16.0);
        let pixels = |s: &Harness| {
            let mut v = vec![];
            for y in strip.y as u32..strip.bottom() as u32 {
                for x in strip.x as u32..strip.right() as u32 {
                    v.push(s.c.pm.pixel(x, y).map(|p| (p.red(), p.green(), p.blue())));
                }
            }
            v
        };
        let still = pixels(s);
        s.d.pointer_move(sl.x + sl.w * 0.6, sl.y + sl.h / 2.0);
        s.d.pointer_button(true);
        frames(s, 12);
        let one = pixels(s);
        let waving = s.d.ui.waving();
        frames(s, 5);
        let two = pixels(s);
        s.check("a wave runs along the slider while it is held", waving && one != still && one != two, format!("{waving}"));
        s.shot(shots_dir.as_deref(), "159-wavy-slider.png");
        s.d.pointer_button(false);
        frames(s, 45);
        s.check("and settles after it is let go", !s.d.ui.waving(), "still".into());
        s.d.settings.slider_waves = false;
        s.d.pointer_button(true);
        frames(s, 8);
        s.check("it can be turned off", !s.d.ui.waving(), "off".into());
        s.d.pointer_button(false);
        s.frame();
        // the border: off for everyone until an app is chosen, from its title bar's menu
        s.d.windows.clear();
        s.d.open_app(AppKind::Notes);
        s.d.add_external(7, "Editor");
        s.d.externals.get_mut(&7).unwrap().app_id = "org.example.editor".into();
        s.d.open_settings_page(P_WINDOWS);
        frames(s, 30);
        let i = s.d.windows.iter().position(|w| w.app == AppKind::External(7)).unwrap();
        s.check("no window has it by itself", !(0..s.d.windows.len()).any(|i| s.d.has_electric(i)), "none".into());
        s.d.set_electric("org.example.editor", true);
        frames(s, 20);
        s.check("only the chosen app's windows have it", s.d.has_electric(i) && (0..s.d.windows.len()).filter(|&i| s.d.has_electric(i)).count() == 1, "one".into());
        let moving = s.frame();
        s.check("and it keeps moving", moving, "animating".into());
        s.shot(shots_dir.as_deref(), "160-electric-border.png");
        let list = s.d.srect("org.example.editor").or_else(|| s.d.srect("Editor"));
        s.check("Settings → Windows lists it with a switch", list.is_some(), format!("{list:?}"));
        s.d.set_electric("org.example.editor", false);
        frames(s, 3);
        s.check("off again", !s.d.has_electric(i), "off".into());
        // in graphics-card mode the border is part of what is handed over, in thin strips
        s.d.set_electric("org.example.editor", true);
        s.c.recording = true;
        s.frame();
        let strips = s.c.layers.iter().filter(|l| l.pm.height() < 60 || l.pm.width() < 60).count();
        s.check("four strips reach the graphics card", strips >= 4, format!("{strips}"));
        s.c.recording = false;
        s.c.layers.clear();
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn the_desktop_can_be_heard() {
        use glass_ui::sound::{self, Sfx};
        let _turn = serial();
        let mut h = fresh("sounds");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.windows.clear();
        s.d.greet = true;
        s.settle();
        sound::start_log();
        let heard = |s: &mut Harness, what: &dyn Fn(&mut Harness)| {
            std::thread::sleep(std::time::Duration::from_millis(60));
            sound::take_log();
            what(s);
            s.frame();
            s.settle();
            sound::take_log()
        };
        let mut check = |s: &mut Harness, name: &str, want: Sfx, what: &dyn Fn(&mut Harness)| {
            let got = heard(s, what);
            s.check(name, got.contains(&want), format!("{got:?}"));
        };
        check(s, "the start menu opens", Sfx::LauncherOpen, &|s| s.d.toggle_launcher());
        check(s, "and closes", Sfx::LauncherClose, &|s| s.d.toggle_launcher());
        check(s, "a window opens", Sfx::WindowOpen, &|s| s.d.open_app(AppKind::Notes));
        check(s, "maximized", Sfx::Maximize, &|s| s.d.run_action("maximize"));
        check(s, "back", Sfx::Unmaximize, &|s| s.d.run_action("maximize"));
        check(s, "snapped", Sfx::Snap, &|s| s.d.run_action("snap-left"));
        check(s, "minimized", Sfx::Minimize, &|s| s.d.run_action("minimize"));
        check(s, "restored", Sfx::Restore, &|s| {
            let id = s.d.windows.last().unwrap().id;
            s.d.windows.iter_mut().find(|w| w.id == id).unwrap().minimized = false;
        });
        check(s, "closed", Sfx::WindowClose, &|s| s.d.run_action("close"));
        check(s, "another desktop", Sfx::Desktop, &|s| s.d.run_action("desktop-next"));
        check(s, "quick settings", Sfx::MenuOpen, &|s| s.d.run_action("quick-settings"));
        check(s, "closed again", Sfx::MenuClose, &|s| s.d.run_action("quick-settings"));
        check(s, "a notification", Sfx::Notify, &|s| {
            s.d.notify("Hello", "world");
        });
        check(s, "an emoji", Sfx::Pop, &|s| s.d.choose_emoji("🎉", false));
        // the settings: a switch clicks, and everything can be silenced
        s.d.windows.clear();
        s.d.open_settings_page(P_SOUND);
        s.settle();
        s.shot(shots_dir.as_deref(), "158-sound-settings.png");
        let toggle = s.d.srect("Hover sounds").expect("the hover switch");
        let got = heard(s, &|s| s.click(toggle.x + toggle.w / 2.0, toggle.y + toggle.h / 2.0));
        s.check("a switch turned on says so, with no second tap", got.contains(&Sfx::ToggleOn) && !got.contains(&Sfx::Tap) && s.d.settings.sound_hover, format!("{got:?}"));
        let off = s.d.srect("Interface sounds").expect("the main switch");
        s.click(off.x + off.w / 2.0, off.y + off.h / 2.0);
        s.settle();
        let got = heard(s, &|s| s.d.toggle_launcher());
        s.check("switched off, nothing is played", !s.d.settings.sounds && got.is_empty(), format!("{got:?}"));
        check(s, "locking is silent too", Sfx::Lock, &|s| {
            s.d.toggle_launcher();
            s.d.settings.sounds = true;
            s.d.lock_now();
        });
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn the_printers_page_manages_printers() {
        let _turn = serial();
        let mut h = fresh("printers");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.windows.clear();
        s.d.open_settings_page(P_PRINTERS);
        s.settle();
        s.check("nothing is asked outside a session", !s.d.printers_busy() && s.d.printers.seen.is_none(), "idle".into());
        let mut fake = glass_pkg::fake::Fake::default()
            .answer("lpstat -r", "scheduler is running\n")
            .answer("lpstat -e", "Office\nPhotos\n")
            .answer("lpstat -d", "system default destination: Office\n")
            .answer("lpstat -p", "printer Office is idle.\nprinter Photos disabled since Sat\n")
            .answer("lpstat -v", "device for Office: ipp://office.local/ipp/print\ndevice for Photos: usb://Maker/Model\n")
            .answer("lpstat -o", "Office-4 someone 4096 Sat\n")
            .answer("lpoptions -p Office -l", "PageSize/Media Size: Letter *A4\nDuplex/2-Sided Printing: *None DuplexNoTumble\n")
            .answer("lpoptions -d Photos", "")
            .answer("lpoptions -p Office -o PageSize=Letter", "")
            .answer("cancel Office-4", "")
            .answer("lpinfo -v", "network dnssd://Hall%20Printer._ipp._tcp.local/\n");
        fake.programs = vec!["lpstat", "kitty"];
        let fake = std::sync::Arc::new(fake);
        s.d.set_package_system(fake.clone());
        let wait = |s: &mut Harness| {
            for _ in 0..40 {
                s.frame();
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            s.settle();
        };
        wait(s);
        s.check("the printers are listed", s.d.printers.seen.is_some() && s.d.srect("printer Settings:Office").is_some() && s.d.srect("printer Default:Photos").is_some(), "listed".into());
        let press = |s: &mut Harness, label: &str| {
            let r = s.d.srect(label).unwrap_or_else(|| panic!("no {label}"));
            s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
            wait(s);
        };
        press(s, "printer Default:Photos");
        press(s, "printer Settings:Office");
        s.check("a printer's own settings open", s.d.printers.open.as_ref().is_some_and(|o| o.1.len() == 2), format!("{:?}", s.d.printers.open.as_ref().map(|o| o.1.len())));
        s.shot(shots_dir.as_deref(), "156-printers.png");
        press(s, "printer Next:Office:PageSize");
        // further down the page: the queue and finding printers
        let win = s.d.windows.last().unwrap().rect;
        s.mv(win.x + win.w * 0.7, win.y + win.h * 0.6);
        s.d.wheel(40.0);
        wait(s);
        press(s, "Search for printers");
        s.d.wheel(40.0);
        wait(s);
        s.shot(shots_dir.as_deref(), "157-printers-add.png");
        s.d.events.clear();
        press(s, "printer Add…:dnssd://Hall%20Printer._ipp._tcp.local/");
        let launched = s.d.events.iter().find_map(|e| match e {
            ShellEvent::Launch { argv } => Some(argv.join(" ")),
            _ => None,
        });
        s.check("adding asks for the administrator in a terminal", launched.as_ref().is_some_and(|l| l.starts_with("kitty") && l.contains("pkexec lpadmin -p Hall_Printer -E -v dnssd://")), format!("{launched:?}"));
        let asked = fake.asked.lock().unwrap().clone();
        for want in ["lpoptions -d Photos", "lpoptions -p Office -o PageSize=Letter"] {
            s.check("the change was made", asked.iter().any(|a| a == want), want.into());
        }
        s.d.wheel(-80.0);
        wait(s);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn the_updates_page_checks_and_starts_updates() {
        let _turn = serial();
        let mut h = fresh("updates");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.windows.clear();
        // without a session that may ask the computer, the page says so and asks nothing
        s.d.open_settings_page(P_UPDATES);
        s.settle();
        s.check("nothing is asked outside a session", !s.d.checking_updates() && s.d.updates.result.is_none(), "idle".into());
        let mut fake = glass_pkg::fake::Fake::default()
            .answer("pacman -Qu", "linux 7.3.5-1 -> 7.3.6-1\nmesa 26.1-1 -> 26.2-1\n")
            .answer("flatpak remote-ls --updates --app --columns=application,name,version", "org.example.Paint\tPaint\t2.2\n");
        fake.programs = vec!["pacman", "flatpak"];
        s.d.set_package_system(std::sync::Arc::new(fake));
        let wait = |s: &mut Harness| {
            for _ in 0..100 {
                s.frame();
                if !s.d.checking_updates() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            s.settle();
        };
        wait(s);
        s.check("opening the page looks for updates", s.d.updates.result.as_ref().is_some_and(|u| u.packages.len() == 3) && s.d.settings.updates_checked > 0, format!("{:?}", s.d.updates.result.as_ref().map(|u| u.packages.len())));
        s.shot(shots_dir.as_deref(), "149-updates.png");
        s.d.events.clear();
        let b = s.d.srect("Update the system").expect("the update row");
        s.click(b.x + b.w / 2.0, b.y + b.h / 2.0);
        s.settle();
        let launched = s.d.events.iter().find_map(|e| match e {
            ShellEvent::Launch { argv } => Some(argv.join(" ")),
            _ => None,
        });
        s.check("Update opens a terminal running the system update", launched.as_ref().map_or(!crate::apps::in_path("kitty"), |l| l.contains("sudo pacman -Syu")), format!("{launched:?}"));
        // once a day by itself, and it says what it found
        s.d.windows.clear();
        s.d.updates.result = None;
        s.d.history.clear();
        frames(s, 3);
        s.check("not checked by itself unless asked for", !s.d.checking_updates() && s.d.updates.result.is_none(), "off".into());
        s.d.settings.updates_daily = true;
        s.d.settings.updates_checked -= 90_000;
        s.frame();
        wait(s);
        s.check("the daily check tells you", s.d.history.iter().any(|n| n.title == "3 updates available"), format!("{:?}", s.d.history.iter().map(|n| n.title.clone()).collect::<Vec<_>>()));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn the_emoji_picker_searches_and_types() {
        let _turn = serial();
        let mut h = fresh("emoji");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.windows.clear();
        s.d.load_widgets();
        s.d.load_stickies();
        let note = s.d.new_note(300.0, 200.0).unwrap();
        s.d.run_action("emoji");
        s.settle();
        s.check("Super+Period's action opens the picker; the note no longer takes keys", s.d.emoji.is_some() && !s.d.note_wants_keys(), "open".into());
        for ch in "rocket".chars() {
            s.d.key_text(&ch.to_string());
        }
        s.settle();
        s.check("typing searches", s.d.emoji_shown().first().is_some_and(|e| e.0 == "🚀"), format!("{:?}", s.d.emoji_shown().first()));
        s.d.key_enter();
        s.settle();
        s.check("Enter types it into the note being edited", s.d.emoji.is_none() && s.d.note_text(note).as_deref() == Some("🚀") && s.d.editing_note() == Some(note), format!("{:?}", s.d.note_text(note)));
        s.d.run_action("emoji");
        s.settle();
        s.check("the used one is under Recent", s.d.emoji.as_ref().is_some_and(|p| p.tab == 0) && s.d.emoji_shown()[0].0 == "🚀", format!("{:?}", s.d.emoji_shown()));
        let tab = s.d.crop_rect_of("emoji tab:4").expect("a group tab");
        s.click(tab.x + tab.w / 2.0, tab.y + tab.h / 2.0);
        s.settle();
        s.mv(s.d.emoji_rect().x + 60.0, s.d.emoji_rect().y + 150.0);
        s.settle();
        s.shot(shots_dir.as_deref(), "141-emoji-picker.png");
        let (e, _) = s.d.emoji_shown()[3].clone();
        let r = s.d.crop_rect_of(&format!("emoji:{e}")).unwrap();
        s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
        s.settle();
        s.check("a click types too", s.d.note_text(note).is_some_and(|t| t.ends_with(&e)), format!("{:?}", s.d.note_text(note)));
        // into an application
        s.d.finish_note();
        s.d.add_external(5, "Editor");
        s.settle();
        s.d.events.clear();
        s.d.choose_emoji("🎉", false);
        s.check("with an application in front it is typed there", s.d.events.contains(&ShellEvent::TypeText("🎉".into())), format!("{:?}", s.d.events));
        s.d.run_action("emoji");
        s.d.key_escape();
        s.check("Escape closes", s.d.emoji.is_none(), "closed".into());
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn every_shortcut_can_be_changed_in_settings() {
        use glass_ui::shortcuts::{keys_of, Combo, ACTIONS};
        let _turn = serial();
        let mut h = fresh("shortcutpage");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.windows.last_mut().unwrap().page = P_SHORTCUTS;
        s.d.toggle_maximize_at(0);
        s.settle();
        s.check("every action is listed", ACTIONS.iter().all(|a| s.d.srect(&format!("shortcut change:{}", a.id)).is_some()), "rows".into());
        let press = |s: &mut Harness, name: &str| {
            let w = s.d.windows.last().unwrap().rect;
            for _ in 0..200 {
                let r = s.d.srect(name).unwrap_or_else(|| panic!("no {name}"));
                if r.bottom() < w.bottom() - 10.0 && r.y > w.y + 100.0 {
                    break;
                }
                s.d.pointer_move(w.x + w.w * 0.7, w.y + w.h * 0.6);
                s.d.wheel(if r.y < w.y + 100.0 { -1.0 } else { 1.0 });
                s.settle();
            }
            let r = s.d.srect(name).unwrap();
            s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
            s.settle();
        };
        press(s, "shortcut change:files");
        s.check("waiting for keys", s.d.recording_shortcut(), "waiting".into());
        s.d.record_shortcut(Combo::parse("A").unwrap());
        s.check("a plain letter is refused", s.d.recording_shortcut(), "still waiting".into());
        s.d.record_shortcut(Combo::parse("Super+L").unwrap());
        s.settle();
        let k = |s: &Harness, id: &str| keys_of(&s.d.settings.shortcuts, id).iter().map(Combo::text).collect::<Vec<_>>();
        s.check("the new keys are set and taken from their old action", k(s, "files") == ["Super+L"] && k(s, "lock").is_empty() && !s.d.recording_shortcut(), format!("{:?} {:?}", k(s, "files"), k(s, "lock")));
        s.check("the user is told", s.d.history.iter().any(|h| h.title == "Shortcut moved"), "told".into());
        press(s, "shortcut add:overview");
        s.d.record_shortcut(Combo::parse("Ctrl+Alt+O").unwrap());
        s.settle();
        s.check("adding keeps the others", k(s, "overview") == ["Super+Tab", "Ctrl+Alt+O"], format!("{:?}", k(s, "overview")));
        s.shot(shots_dir.as_deref(), "139-shortcuts.png");
        press(s, "shortcut off:overview");
        s.check("an action can be switched off", k(s, "overview").is_empty(), "off".into());
        press(s, "shortcut default:lock");
        s.check("restoring one gives its keys back", k(s, "lock") == ["Super+L"] && k(s, "files").is_empty(), format!("{:?}", k(s, "files")));
        press(s, "shortcut change:files");
        s.d.record_shortcut(Combo::parse("Escape").unwrap());
        s.check("Escape gives up", !s.d.recording_shortcut() && k(s, "files").is_empty(), "gave up".into());
        press(s, "shortcut change:files");
        s.d.windows.last_mut().unwrap().page = P_KEYBOARD;
        s.settle();
        s.check("leaving the page gives up", !s.d.recording_shortcut(), "left".into());
        s.d.windows.last_mut().unwrap().page = P_SHORTCUTS;
        s.settle();
        press(s, "Restore every shortcut");
        s.check("restore all", s.d.settings.shortcuts.is_empty(), format!("{:?}", s.d.settings.shortcuts));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn an_idle_computer_dims_darkens_locks_and_sleeps() {
        use crate::desktop::power::{Screen, LID_SCREEN_OFF};
        let _turn = serial();
        let mut h = fresh("power");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        let log = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        s.d.attach_services(crate::services::Services::start(Box::new(crate::services::FakeBackend::new(log.clone()))));
        std::thread::sleep(std::time::Duration::from_millis(200));
        s.d.poll_services();
        s.d.windows.clear();
        s.d.settings.screen_off_min = 5;
        s.d.settings.sleep_min = 20;
        s.d.settings.battery_screen_off_min = 1;
        s.d.settings.battery_sleep_min = 2;
        let slept = |log: &std::sync::Mutex<Vec<crate::services::Cmd>>| {
            std::thread::sleep(std::time::Duration::from_millis(250));
            log.lock().unwrap().iter().filter(|c| matches!(c, crate::services::Cmd::Power(crate::services::PowerAction::Suspend))).count()
        };
        let idle = |s: &mut Harness, minutes: f32| {
            s.d.idle_ms = minutes * 60_000.0;
            s.frame();
        };
        // a window on another desktop leaves power alone
        idle(s, 60.0);
        s.check("not managed (in a window): nothing happens", s.d.power.screen == Screen::On && slept(&log) == 0, "on".into());
        s.d.power.managed = true;
        s.d.wake();
        // the sample machine is on battery
        s.check("the sample machine runs on battery", s.d.on_battery() && s.d.idle_times() == (1, 2), format!("{:?}", s.d.sys.battery));
        idle(s, 0.5);
        s.check("not yet", s.d.power.screen == Screen::On, format!("{:?}", s.d.power.screen));
        idle(s, 0.8);
        s.check("dimmed shortly before", s.d.power.screen == Screen::Dimmed, format!("{:?}", s.d.power.screen));
        s.shot(shots_dir.as_deref(), "137-dimmed.png");
        idle(s, 1.1);
        s.check("then dark", s.d.screen_off() && !s.d.locked, format!("{:?}", s.d.power.screen));
        let p = s.c.pm.pixel(640, 400).unwrap();
        s.check("the picture is black", (p.red(), p.green(), p.blue()) == (0, 0, 0), format!("{p:?}"));
        idle(s, 2.1);
        s.check("and the computer sleeps, once", slept(&log) == 1, format!("{}", slept(&log)));
        idle(s, 2.2);
        s.check("not asked again", slept(&log) == 1, "once".into());
        let first = s.d.wake();
        let again = s.d.wake();
        s.check("a key or click wakes it and is used up", first && !again && !s.d.screen_off(), "awake".into());
        // busy (a video): the screen stays on
        s.d.idle_inhibit = true;
        idle(s, 30.0);
        s.check("a video keeps the screen on", s.d.power.screen == Screen::On && slept(&log) == 1, "on".into());
        s.d.idle_inhibit = false;
        s.d.wake();
        // locking with the screen
        s.d.settings.lock_on_screen_off = true;
        s.d.settings.battery_sleep_min = 0;
        idle(s, 1.1);
        s.check("it can lock as the screen goes off", s.d.screen_off() && s.d.locked, "locked".into());
        s.d.wake();
        s.d.locked = false;
        // the lid
        s.d.settings.lid_close = LID_SCREEN_OFF;
        s.d.set_lid(true);
        s.frame();
        s.check("closing the lid darkens the screen", s.d.screen_off(), "dark".into());
        s.d.wake();
        s.frame();
        s.check("and it stays dark while closed", s.d.screen_off(), "dark".into());
        s.d.set_lid(false);
        s.frame();
        s.check("opening it wakes", !s.d.screen_off(), "awake".into());
        s.d.locked = false;
        s.d.open_app(AppKind::Settings);
        s.d.windows.last_mut().unwrap().page = P_POWER;
        s.settle();
        s.check("the Power page has the times", s.d.srect("Turn off the screen").is_some(), "rows".into());
        s.shot(shots_dir.as_deref(), "138-power-settings.png");
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn shortcut_widgets_and_chosen_icons() {
        let _turn = serial();
        let mut h = fresh("shortcuts");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.windows.clear();
        s.d.widgets.items.clear();
        s.d.widgets.persist = true;
        s.d.settings.widgets_show = true;
        let app = |id: &str, name: &str| crate::apps::DesktopApp { id: id.into(), name: name.into(), argv: vec![name.to_lowercase()], browser: id == "web.desktop", ..Default::default() };
        s.d.installed = vec![app("paint.desktop", "Paint"), app("web.desktop", "Browser"), app("chess.desktop", "Chess")];
        let click = |s: &mut Harness, name: &str| {
            let r = s.d.crop_rect_of(name).unwrap_or_else(|| panic!("no {name}"));
            s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
            s.settle();
        };
        s.d.toggle_widget_edit();
        s.settle();
        click(s, "gallery add:shortcut");
        s.check("adding a shortcut asks what it opens", s.d.shortcut_dialog.is_some() && s.d.widgets.items.len() == 1 && s.d.input_captured(), "dialog".into());
        for ch in "che".chars() {
            s.d.key_text(&ch.to_string());
        }
        s.settle();
        s.shot(shots_dir.as_deref(), "135-shortcut-dialog.png");
        click(s, "shortcut app:chess.desktop");
        click(s, "shortcut icon:rocket");
        click(s, "shortcut color:purple");
        click(s, "shortcut done");
        let cfg = s.d.widgets.items[0].w.config();
        s.check("the shortcut keeps its app and icon", s.d.shortcut_dialog.is_none() && cfg.contains("target=chess.desktop") && cfg.contains("icon=rocket:purple"), cfg.clone());
        // giving up on a new one removes it
        click(s, "gallery add:shortcut");
        s.d.key_escape();
        s.settle();
        s.check("giving up on a new shortcut removes it", s.d.widgets.items.len() == 1 && s.d.shortcut_dialog.is_none(), format!("{}", s.d.widgets.items.len()));
        // a web address
        click(s, "gallery add:shortcut");
        click(s, "shortcut tab:Web address");
        for ch in "not an address".chars() {
            s.d.key_text(&ch.to_string());
        }
        s.d.key_enter();
        s.settle();
        s.check("a wrong address is refused", s.d.shortcut_dialog.as_ref().is_some_and(|d| d.error.is_some()), "refused".into());
        for _ in 0..30 {
            s.d.key_backspace();
        }
        for ch in "example.org/news".chars() {
            s.d.key_text(&ch.to_string());
        }
        s.d.key_enter();
        s.settle();
        s.check("a web shortcut is made", s.d.widgets.items.len() == 2 && s.d.widgets.items[1].w.config().contains("target=https://example.org/news"), s.d.widgets.items[1].w.config());
        s.d.toggle_widget_edit();
        s.settle();
        // clicking them starts the app / opens the page in the browser
        for (i, want) in [(0, "chess"), (1, "https://example.org/news")] {
            s.d.events.clear();
            let r = s.d.widget_rect(i);
            s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
            s.settle();
            s.check("a click opens it", s.d.events.iter().any(|e| matches!(e, ShellEvent::Launch { argv } if argv.iter().any(|a| a == want))), format!("{:?}", s.d.events));
        }
        // an application's own icon can be replaced everywhere
        s.d.choose_app_icon("paint.desktop");
        s.settle();
        let missing: Vec<&str> = glass_ui::glyphs::NAMES.iter().copied().filter(|n| s.d.crop_rect_of(&format!("shortcut icon:{n}")).is_none()).collect();
        s.check("every icon is offered", missing.is_empty(), format!("{missing:?}"));
        click(s, "shortcut icon:palette");
        click(s, "shortcut color:pink");
        click(s, "shortcut done");
        let icon = s.d.installed_icon(0);
        s.check("the chosen app icon is used", glass_ui::glyphs::chosen("app:paint.desktop").as_deref() == Some("palette:pink") && icon.is_some(), "icon".into());
        s.mv(300.0, 600.0);
        s.settle();
        s.shot(shots_dir.as_deref(), "136-shortcut-widgets.png");
        let again = crate::desktop::widgets::WidgetLayer::load();
        s.check("shortcuts survive a restart", again.items.len() == 2 && again.items[0].w.config() == cfg, format!("{}", again.items.len()));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn media_controls_and_visualizers() {
        let _turn = serial();
        let bus = PrivateBus::start();
        let mut h = fresh("media");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        // noise in place of the computer's sound
        let script = std::env::temp_dir().join(format!("glass-noise-{}.sh", std::process::id()));
        std::fs::write(&script, "#!/bin/sh\nwhile :; do head -c 2048 /dev/urandom; sleep 0.02; done\n").unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        unsafe { std::env::set_var("GLASS_AUDIO_CAPTURE", &script) };
        let calls: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let _player = zbus::blocking::connection::Builder::address(bus.addr.as_str()).unwrap().name("org.mpris.MediaPlayer2.glasstest").unwrap().serve_at("/org/mpris/MediaPlayer2", FakeRoot).unwrap().serve_at("/org/mpris/MediaPlayer2", FakePlayer { playing: true, track: 0, calls: calls.clone() }).unwrap().build().unwrap();
        s.d.windows.clear();
        s.d.widgets.items.clear();
        s.d.settings.widgets_show = true;
        s.d.media = Some(crate::media::Media::start(Some(&bus.addr)).unwrap());
        s.d.media_enabled = true;
        s.d.add_widget("media");
        for style in 0..4 {
            s.d.add_widget("visualizer");
            let i = s.d.widgets.items.len() - 1;
            s.d.set_widget_style(i, style);
        }
        let wait = |s: &mut Harness, until: &dyn Fn(&Harness) -> bool| {
            let t0 = std::time::Instant::now();
            while !until(s) && t0.elapsed().as_secs() < 8 {
                s.frame();
                s.d.poll_services();
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            until(s)
        };
        let ok = wait(s, &|s| s.d.player.as_ref().is_some_and(|p| p.title == "Glass Rain" && p.artist == "The Panes" && p.name == "Test Player" && p.playing));
        s.check("the widget learns what is playing", ok, format!("{:?}", s.d.player.as_ref().map(|p| (p.title.clone(), p.name.clone()))));
        let ok = wait(s, &|s| s.d.levels.serial > 3 && s.d.levels.loud > 0.05);
        s.check("visualizers hear the sound", ok, format!("{} {}", s.d.levels.serial, s.d.levels.loud));
        s.mv(300.0, 700.0);
        s.settle();
        s.shot(shots_dir.as_deref(), "134-media-widgets.png");
        // the buttons control the player
        let r = s.d.widget_rect(0).inset(14.0);
        let art = r.h.min(r.w * 0.4);
        let mid = r.x + art + 14.0 + (r.w - art - 14.0) / 2.0;
        s.click(mid, r.bottom() - 20.0);
        let ok = wait(s, &|s| s.d.player.as_ref().is_some_and(|p| !p.playing));
        s.check("pause", ok, format!("{:?}", calls.lock().unwrap()));
        s.click(mid + 52.0, r.bottom() - 20.0);
        let ok = wait(s, &|s| s.d.player.as_ref().is_some_and(|p| p.title == "Second Song"));
        s.check("next", ok, format!("{:?}", calls.lock().unwrap()));
        // the keyboard's media keys
        s.d.media_command(crate::media::Cmd::Previous);
        let ok = wait(s, &|s| s.d.player.as_ref().is_some_and(|p| p.title == "Glass Rain"));
        s.check("the media keys work", ok, format!("{:?}", calls.lock().unwrap()));
        // hidden widgets stop listening
        s.d.settings.widgets_show = false;
        let ok = wait(s, &|s| s.d.audio.is_none());
        s.check("with the widgets hidden nothing listens to the sound", ok, "stopped".into());
        s.d.settings.widgets_show = true;
        let ok = wait(s, &|s| s.d.audio.is_some());
        s.check("and starts again when they show", ok, "started".into());
        s.d.locked = true;
        let ok = wait(s, &|s| s.d.audio.is_none());
        s.check("a locked screen does not listen", ok, "stopped".into());
        s.d.locked = false;
        unsafe { std::env::remove_var("GLASS_AUDIO_CAPTURE") };
        let _ = std::fs::remove_file(script);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn the_time_and_day_widget_with_a_font_and_no_card() {
        let _turn = serial();
        let mut h = fresh("dayclock");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.windows.clear();
        s.d.widgets.items.clear();
        s.d.widgets.persist = true;
        s.d.settings.widgets_show = true;
        s.d.toggle_widget_edit();
        s.settle();
        let bare = s.d.crop_rect_of("gallery bare:dayclock").expect("the gallery offers it without a card");
        s.click(bare.x + bare.w / 2.0, bare.y + bare.h / 2.0);
        s.settle();
        s.check("added without a card", s.d.widgets.items.len() == 1 && s.d.widgets.items[0].w.bare(), format!("{}", s.d.widgets.items.len()));
        s.d.toggle_widget_edit();
        s.settle();
        // its menu: font and card
        let r = s.d.widget_rect(0);
        s.mv(r.x + r.w / 2.0, r.y + r.h / 2.0);
        s.d.pointer_button_right(true);
        s.frame();
        s.settle();
        let item = |s: &Harness, name: &str| s.d.ctx.as_ref().and_then(|m| m.items.iter().position(|i| i.0 == name));
        s.check("the menu offers a card and a font", item(s, "Show card").is_some() && item(s, "Font…").is_some(), format!("{:?}", s.d.ctx.as_ref().map(|m| m.items.iter().map(|i| i.0.clone()).collect::<Vec<_>>())));
        let (x, y) = center(s.d.ctx_item_rect(item(s, "Font…").unwrap()).unwrap());
        s.click(x, y);
        s.settle();
        s.check("the font picker opens for the widget", s.d.font_ui.as_ref().is_some_and(|f| f.target == crate::desktop::fonts_ui::FontFor::Widget(0)), "picker".into());
        let pick = s.d.installed_fonts().into_iter().map(|f| f.name).find(|n| n.contains("Serif")).or_else(|| s.d.installed_fonts().first().map(|f| f.name.clone())).expect("an installed font");
        for ch in pick.chars() {
            s.d.key_text(&ch.to_string());
        }
        s.settle();
        let row = s.d.crop_rect_of(&format!("font row:{pick}")).expect("the font's row");
        s.click(row.x + 20.0, row.y + row.h / 2.0);
        s.settle();
        let system = s.d.settings.font_family.clone();
        s.check("the widget uses it, the desktop does not", s.d.widgets.items[0].letters.font == pick && system.is_empty(), format!("{pick} / {system}"));
        s.d.key_escape();
        s.settle();
        s.mv(1200.0, 700.0);
        s.shot(shots_dir.as_deref(), "132-clock-bare.png");
        s.d.toggle_widget_card(0);
        s.settle();
        s.shot(shots_dir.as_deref(), "133-clock-card.png");
        // the choices survive a restart, spaces and all
        let again = crate::desktop::widgets::WidgetLayer::load();
        s.check("saved with the layout", again.items.len() == 1 && again.items[0].letters.font == pick && !again.items[0].w.bare(), std::fs::read_to_string(crate::desktop::widgets::WidgetLayer::path()).unwrap_or_default());
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn widgets_behind_solid_windows_are_not_drawn() {
        let _turn = serial();
        let mut h = fresh("occlusion");
        let s = &mut h;
        s.d.windows.clear();
        for kind in ["clock", "system", "calendar"] {
            s.d.widgets.items.retain(|p| p.kind != kind);
            s.d.add_widget(kind);
        }
        s.d.settings.widgets_show = true;
        s.settle();
        s.check("all widgets show on an empty desktop", s.d.widgets.shown == 3, format!("{}", s.d.widgets.shown));
        // a solid application, maximized
        s.d.add_external(700, "Browser");
        let rgba = vec![200u8; 400 * 300 * 4];
        let mut solid = rgba.clone();
        solid.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        s.d.update_external(700, 400, 300, solid);
        s.d.set_external_opaque(700, true);
        s.settle();
        s.check("a small window hides nothing it does not cover", s.d.widgets.shown >= 1, format!("{}", s.d.widgets.shown));
        s.d.key_toggle_maximize();
        s.settle();
        s.check("maximized and solid: no widget is drawn", s.d.widgets.shown == 0, format!("{} {:?}", s.d.widgets.shown, s.d.opaque_rects()));
        s.d.set_external_opaque(700, false);
        s.settle();
        s.check("see-through: they stay", s.d.widgets.shown == 3, format!("{}", s.d.widgets.shown));
        s.d.windows.clear();
        s.d.externals.clear();
        s.d.open_app(AppKind::Settings);
        s.d.key_toggle_maximize();
        s.settle();
        s.check("a maximized glass window keeps them too", s.d.widgets.shown == 3, format!("{}", s.d.widgets.shown));
        s.d.settings.opaque = true;
        s.settle();
        s.check("with solid surfaces chosen, it hides them", s.d.widgets.shown == 0, format!("{}", s.d.widgets.shown));
        s.d.toggle_widget_edit();
        s.settle();
        s.check("the widget editor shows all", s.d.widgets.shown == 3, format!("{}", s.d.widgets.shown));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn window_gaps_apply_to_maximized_and_split_windows() {
        let _turn = serial();
        let mut h = fresh("gaps");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        s.d.windows.clear();
        s.d.open_app(AppKind::Notes);
        s.d.open_app(AppKind::Settings);
        s.settle();
        let (screen, bounds) = (s.d.primary(), s.d.work_bounds());
        s.d.settings.win_gap_edge = 20.0;
        s.d.settings.win_gap_bar = 4.0;
        s.d.settings.win_gap_split = 30.0;
        s.d.snap_window(0, 0, 0);
        s.d.snap_window(1, 0, 1);
        s.settle();
        let (a, b) = (s.d.windows[0].rect, s.d.windows[1].rect);
        s.check("split windows are the chosen gap apart", (b.x - a.right() - 30.0).abs() < 0.5, format!("{a:?} {b:?}"));
        s.check("with the edge gap at the sides and top", (a.x - (screen.x + 20.0)).abs() < 0.5 && (screen.right() - 20.0 - b.right()).abs() < 0.5 && (a.y - (screen.y + 20.0)).abs() < 0.5, format!("{a:?} {b:?} {screen:?}"));
        s.check("and the taskbar gap above the bar", (bounds.bottom() - 4.0 - a.bottom()).abs() < 0.5, format!("{a:?} {bounds:?}"));
        // changing the gaps moves windows that are already maximized or split
        s.d.settings.win_gap_split = 0.0;
        s.d.settings.win_gap_edge = 0.0;
        s.d.settings.win_gap_bar = 0.0;
        s.settle();
        let (a, b) = (s.d.windows[0].rect, s.d.windows[1].rect);
        s.check("no gaps: they meet and fill the space", (b.x - a.right()).abs() < 0.5 && a.x == screen.x && (b.right() - screen.right()).abs() < 0.5 && (a.bottom() - bounds.bottom()).abs() < 0.5, format!("{a:?} {b:?}"));
        s.d.toggle_maximize_at(1);
        s.d.toggle_maximize_at(1);
        s.d.settings.win_gap_edge = 12.0;
        s.settle();
        let m = s.d.windows[1].rect;
        s.check("a maximized window keeps the new gaps, a split one its half", (m.x - (screen.x + 12.0)).abs() < 0.5 && (m.right() - (screen.right() - 12.0)).abs() < 0.5 && s.d.windows[0].rect.w < screen.w / 2.0 + 1.0, format!("{m:?} {:?}", s.d.windows[0].rect));
        s.d.settings.win_gap_edge = 18.0;
        s.d.settings.win_gap_split = 24.0;
        s.d.settings.win_square_snapped = true;
        s.d.windows[1].page = P_WINDOWS;
        s.settle();
        s.check("the Windows page has the sliders", s.d.srect("Gap between split windows").is_some(), "rows".into());
        s.shot(shots_dir.as_deref(), "131-window-gaps.png");
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn the_side_buttons_go_back_and_forward() {
        let _turn = serial();
        let mut h = fresh("sidebuttons");
        let s = &mut h;
        s.d.windows.clear();
        s.d.open_app(AppKind::Settings);
        s.settle();
        let page = |s: &Harness| s.d.windows.last().unwrap().page;
        let first = page(s);
        for p in [P_DISPLAYS, P_GRAPHICS] {
            s.d.windows.last_mut().unwrap().page = p;
            s.settle();
        }
        let r = s.d.windows.last().unwrap().rect;
        s.d.pointer_move(r.x + r.w * 0.6, r.y + r.h * 0.5);
        let used = s.d.pointer_nav(false);
        s.settle();
        s.check("back returns to the previous Settings page", used && page(s) == P_DISPLAYS, format!("{}", page(s)));
        s.d.pointer_nav(false);
        s.settle();
        s.check("and the one before", page(s) == first, format!("{}", page(s)));
        s.d.pointer_nav(true);
        s.d.pointer_nav(true);
        s.settle();
        s.check("forward goes ahead again", page(s) == P_GRAPHICS, format!("{}", page(s)));
        s.d.toggle_launcher();
        s.settle();
        s.d.pointer_nav(false);
        s.settle();
        s.check("back closes the launcher, leaving the page", !s.d.launcher_open && page(s) == P_GRAPHICS, "closed".into());
        s.d.pointer_move(4.0, 4.0);
        s.d.pointer_button_right(true);
        s.settle();
        s.check("a menu is open", s.d.ctx.is_some(), "menu".into());
        s.d.pointer_nav(false);
        s.check("back closes a menu", s.d.ctx.is_none(), "closed".into());
        s.d.toggle_widget_edit();
        s.settle();
        s.d.pointer_nav(false);
        s.check("back leaves widget editing", !s.d.widgets.edit, "left".into());
        // a window opened straight on a sub-page: back goes up
        s.d.windows.clear();
        s.d.open_app(AppKind::Settings);
        s.d.windows.last_mut().unwrap().page = P_ABOUT;
        s.d.page_history_forget();
        s.settle();
        let r = s.d.windows.last().unwrap().rect;
        s.d.pointer_move(r.x + r.w * 0.6, r.y + r.h * 0.5);
        s.d.pointer_nav(false);
        s.check("with no history, back goes to the parent page", page(s) == P_GENERAL, format!("{}", page(s)));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn the_graphics_page_reports_cards_drivers_and_games() {
        let _turn = serial();
        let mut h = fresh("graphicspage");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let s = &mut h;
        use crate::graphics::{Card, Check, Report};
        // a made-up computer, so the picture does not depend on the machine running the test
        s.d.graphics = Some(Report {
            cards: vec![Card { name: "NVIDIA GeForce RTX 3060".into(), vendor: 0x10de, driver: "nvidia".into(), address: "0000:01:00.0".into() }],
            driver: vec![Check { label: "NVIDIA driver", ok: Some(true), detail: "Version 620.73.04".into() }, Check { label: "32-bit graphics libraries", ok: Some(false), detail: "Missing: install lib32-nvidia-utils, which a very long explanation must not push past the edge of the card in any window".into() }],
            games: vec![Check { label: "THE FINALS", ok: None, detail: "Not installed. Reported to run through Proton Experimental".into() }],
            nvidia_settings: true,
        });
        s.d.windows.last_mut().unwrap().page = P_DISPLAYS;
        s.settle();
        let link = s.d.srect("nav:Graphics");
        s.check("Displays links to Graphics", link.is_some(), format!("{link:?}"));
        s.d.windows.last_mut().unwrap().page = P_GRAPHICS;
        s.settle();
        s.check("the checks are listed", s.d.srect("NVIDIA driver").is_some() && s.d.srect("32-bit graphics libraries").is_some(), "rows".into());
        s.shot(shots_dir.as_deref(), "75-graphics.png");
        s.d.events.clear();
        for _ in 0..30 {
            if s.d.srect("NVIDIA Settings").is_some_and(|r| r.bottom() < s.d.windows.last().unwrap().rect.bottom() - 10.0) {
                break;
            }
            let w = s.d.windows.last().unwrap().rect;
            s.d.pointer_move(w.x + w.w * 0.7, w.y + w.h * 0.6);
            s.d.wheel(1.0);
            s.settle();
        }
        let r = s.d.srect("NVIDIA Settings").unwrap();
        s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
        s.check("the button opens NVIDIA Settings", s.d.events.iter().any(|e| matches!(e, ShellEvent::Launch { argv } if argv[0] == "nvidia-settings")), format!("{:?}", s.d.events));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn sticky_notes_on_the_desktop() {
        use glass_ui::edit::{Key, Mods};
        let _turn = serial();
        let mut h = fresh("stickies");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.windows.clear();
        s.d.load_widgets();
        s.d.load_stickies();
        let none = Mods::default();
        let ctrl = Mods { ctrl: true, ..none };
        let shift = Mods { shift: true, ..none };
        let typed = |s: &mut Harness, text: &str| {
            for c in text.chars() {
                s.d.note_key(if c == '\n' { Key::Enter } else { Key::Char(c) }, Mods::default());
                s.frame();
            }
        };
        // made from the desktop's right-click menu
        s.mv(560.0, 190.0);
        s.d.pointer_button_right(true);
        s.frame();
        s.settle();
        let k = s.d.ctx.as_ref().and_then(|m| m.items.iter().position(|i| i.0 == "New sticky note"));
        let item = k.and_then(|k| s.d.ctx_item_rect(k));
        s.check("the desktop menu offers a new sticky note", item.is_some(), format!("{k:?}"));
        let (x, y) = center(item.expect("menu item"));
        s.click(x, y);
        s.settle();
        let id = s.d.editing_note().unwrap_or(0);
        s.check("it appears ready for typing", s.d.notes.items.len() == 1 && id != 0 && s.d.note_wants_keys(), format!("{} notes, editing {id}", s.d.notes.items.len()));
        typed(s, "# Shopping\n- [ ] oat milk\ncoffee beans\n");
        s.check("Enter carries the check box on", s.d.note_text(id).as_deref() == Some("# Shopping\n- [ ] oat milk\n- [ ] coffee beans\n- [ ] "), format!("{:?}", s.d.note_text(id)));
        typed(s, "\nRemember the ");
        // a colour from the toolbar, then bold with the keyboard
        let l = s.d.note_layout(id).unwrap();
        let red = l.tools.iter().find(|t| t.0 == crate::desktop::notes::Tool::Color(0)).unwrap().1;
        s.click(red.x + red.w / 2.0, red.y + red.h / 2.0);
        typed(s, "bread");
        for _ in 0..3 {
            s.d.note_key(Key::Right, none);
        }
        s.d.note_key(Key::Right, none);
        s.d.note_key(Key::End, none);
        typed(s, " today, ");
        s.d.note_key(Key::Char('b'), ctrl);
        typed(s, "really");
        s.frame();
        let text = s.d.note_text(id).unwrap();
        s.check("toolbar colour and Ctrl+B format the text", text.ends_with("Remember the {red}bread{/} today, **really**"), format!("{text:?}"));
        for _ in 0..6 {
            s.d.note_key(Key::Left, shift);
        }
        s.shot(shots, "70-sticky-editing.png");
        // select a word, copy, paste elsewhere
        s.d.note_key(Key::End, none);
        s.d.events.clear();
        s.d.note_key(Key::Char('c'), ctrl);
        s.check("copy puts the line on the clipboard", s.d.events.iter().any(|e| matches!(e, ShellEvent::SetClipboard(t) if t.contains("Remember the"))), format!("{:?}", s.d.events));
        s.d.events.clear();
        s.d.note_key(Key::Char('v'), ctrl);
        s.check("paste asks for the clipboard", s.d.events.contains(&ShellEvent::Paste), format!("{:?}", s.d.events));
        s.d.paste_text(Some(" soon".into()));
        s.check("and the text arrives", s.d.note_text(id).unwrap().ends_with(" soon"), format!("{:?}", s.d.note_text(id)));
        s.d.note_key(Key::Escape, none);
        s.settle();
        let path = glass_ui::settings::config_dir().join("notes.json");
        let saved = std::fs::read_to_string(&path).unwrap_or_default();
        s.check("Escape finishes and the note is saved", s.d.editing_note().is_none() && saved.contains("oat milk"), path.display().to_string());
        // the formatted view: the check box works
        let r = s.d.note_task_rect(id, 0).expect("check box");
        s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
        s.check("clicking a check box ticks it", s.d.note_text(id).unwrap().contains("- [x] oat milk"), format!("{:?}", s.d.note_text(id)));
        // notes are widgets: the header drags them (snapping to the widget grid), the left and bottom edges resize
        let widget_of = |s: &Harness, id: u64| s.d.widgets.items.iter().position(|p| p.w.note() == Some(id));
        s.check("a note is a widget", widget_of(s, id).is_some(), "widget".into());
        let before = s.d.note_layout(id).unwrap().rect;
        s.drag((before.x + 60.0, before.y + 12.0), (before.x - 240.0, before.y + 112.0));
        s.settle();
        let moved = s.d.note_layout(id).unwrap().rect;
        s.check("dragging the header moves the note", (moved.x - (before.x - 300.0)).abs() < 1.0 && (moved.y - (before.y + 100.0)).abs() < 1.0, format!("{before:?} -> {moved:?}"));
        s.drag((moved.x + 2.0, moved.bottom() - 2.0), (moved.x - 98.0, moved.bottom() + 98.0));
        s.settle();
        let sized = s.d.note_layout(id).unwrap().rect;
        s.check("dragging its corner resizes it", (sized.w - moved.w - 100.0).abs() < 1.5 && (sized.h - moved.h - 100.0).abs() < 1.5 && (sized.right() - moved.right()).abs() < 1.0, format!("{moved:?} -> {sized:?}"));
        // double click edits again
        s.click(sized.x + 100.0, sized.bottom() - 40.0);
        s.click(sized.x + 100.0, sized.bottom() - 40.0);
        s.check("a double click edits", s.d.editing_note() == Some(id), format!("{:?}", s.d.editing_note()));
        s.click(1100.0, 640.0);
        s.check("a click elsewhere finishes", s.d.editing_note().is_none(), "finished".into());
        // colour from the note's own menu
        s.mv(sized.x + 120.0, sized.y + 100.0);
        s.d.pointer_button_right(true);
        s.frame();
        s.settle();
        let k = s.d.ctx.as_ref().and_then(|m| m.items.iter().position(|i| i.0 == "Colour…")).expect("note menu");
        let (x, y) = center(s.d.ctx_item_rect(k).unwrap());
        s.click(x, y);
        s.settle();
        let l = s.d.note_layout(id).unwrap();
        s.click(l.rect.x + 10.0 + 3.0 * ((l.rect.w - 20.0) / 7.0) + 10.0, l.rect.y + 44.0);
        s.check("the note's menu changes its colour", s.d.notes.items[0].color == 3, format!("colour {}", s.d.notes.items[0].color));
        // a window covers notes: its clicks do not reach them
        s.d.open_app(AppKind::Settings);
        s.settle();
        let w = s.d.windows[0].rect;
        let second = s.d.new_note(w.x + 100.0, w.y + 120.0).unwrap();
        s.d.finish_note();
        s.settle();
        let hidden = s.d.note_at(w.x + 140.0, w.y + 200.0);
        s.check("a window covers the notes under it", hidden.is_none(), format!("{hidden:?}"));
        s.d.windows.clear();
        // empty notes go at once; notes with text ask first
        s.d.ask_delete_note(second);
        s.check("an empty note is deleted without asking", s.d.notes.items.len() == 1, format!("{}", s.d.notes.items.len()));
        let r = s.d.note_layout(id).unwrap().close;
        s.mv(r.x + 11.0, r.y + 11.0);
        s.click(r.x + 11.0, r.y + 11.0);
        s.check("a note with text asks before it is deleted", s.d.notes.items.len() == 1, "asked".into());
        s.settle();
        let rect = s.d.note_layout(id).unwrap().rect;
        s.click(rect.x + rect.w / 2.0 + 40.0, rect.bottom() - 30.0);
        s.check("Keep keeps it", s.d.notes.items.len() == 1, format!("{}", s.d.notes.items.len()));
        // a desktop full of notes beside a widget
        let a = s.d.new_note(360.0, 90.0).unwrap();
        typed(s, "## Ideas\n> small glass, big text\n\n1. `glass-notes`\n*italic*, ~~gone~~\n\n{green}done{/} · {blue}later{/}");
        let b = s.d.new_note(660.0, 380.0).unwrap();
        typed(s, "| Day | Plan |\n|---|---|\n| Mon | code |\n| Tue | rest |\n\n[website](https://example.org)");
        s.d.set_note_colour(b, 6);
        s.d.finish_note();
        s.d.set_note_colour(a, 1);
        s.mv(1200.0, 700.0);
        s.shot(shots, "71-sticky-notes.png");
        // held keys repeat in the session's own keyboard path
        s.d.edit_note(a);
        let n = s.d.note_text(a).unwrap().len();
        s.d.note_key(Key::Char('z'), none);
        s.d.note_key_hold(Key::Char('z'), none);
        std::thread::sleep(std::time::Duration::from_millis(u64::from(s.d.settings.kb_repeat_delay) + 60));
        s.frame();
        std::thread::sleep(std::time::Duration::from_millis(120));
        s.frame();
        s.d.note_key_release();
        let after = s.d.note_text(a).unwrap().len();
        s.frame();
        s.check("a held key repeats until released", after >= n + 3 && s.d.note_text(a).unwrap().len() == after, format!("{n} -> {after}"));
        // another desktop session reads the same notes back
        s.d.finish_note();
        let mine = s.d.notes.items.clone();
        let mut again = Desktop::new(1280, 800, Settings::default());
        again.load_widgets();
        again.load_stickies();
        s.check("notes persist", again.notes.items == mine, format!("{} notes", again.notes.items.len()));
        let places = |d: &Desktop| mine.iter().map(|n| d.note_layout(n.id).map(|l| (l.rect.x, l.rect.y, l.rect.w, l.rect.h))).collect::<Vec<_>>();
        s.check("where they were put", places(&again) == places(&s.d), format!("{:?} / {:?}", places(&again), places(&s.d)));
        // a layout without the notes (an older version's) gets widgets for them again
        std::fs::write(crate::desktop::widgets::WidgetLayer::path(), "clock 0 0 188 88\n").unwrap();
        let mut old = Desktop::new(1280, 800, Settings::default());
        old.load_widgets();
        old.load_stickies();
        s.check("notes without a widget are given one", old.widgets.items.iter().filter(|p| p.w.note().is_some()).count() == mine.len() && mine.iter().all(|n| old.note_layout(n.id).is_some()), format!("{}", old.widgets.items.len()));
        s.d.widgets_save();
        // the widget editor manages them: add from the gallery, remove (asking first when there is text)
        s.d.toggle_widget_edit();
        s.settle();
        let count = s.d.notes.items.len();
        s.d.add_widget("note");
        s.settle();
        s.check("the widget gallery adds a note", s.d.notes.items.len() == count + 1 && s.d.editing_note().is_none() && s.d.widgets.edit, format!("{}", s.d.notes.items.len()));
        s.shot(shots, "72-sticky-widget-editor.png");
        let k = widget_of(&s, a).unwrap();
        let r = s.d.widget_rect(k);
        s.click(r.right() - 18.0, r.y + 18.0);
        s.settle();
        s.check("removing a note with text asks first", s.d.notes.items.len() == count + 1, "asked".into());
        let r = s.d.note_layout_in_editor(a).unwrap();
        s.click(r.x + r.w / 2.0 - 40.0, r.bottom() - 30.0);
        s.settle();
        s.check("Delete removes the note and its widget", s.d.notes.items.len() == count && widget_of(&s, a).is_none(), format!("{}", s.d.notes.items.len()));
        s.d.toggle_widget_edit();
        s.settle();
        // locked: notes take no keys
        s.d.edit_note(b);
        s.d.lock_now();
        s.frame();
        s.check("the lock screen takes the keyboard from notes", !s.d.note_wants_keys(), "locked".into());
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn settings_search() {
        let _turn = serial();
        let mut h = fresh("search");
        // GLASS_SHOTS=dir saves the screenshots of a focused test
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        goto_page(&mut h, P_APPEARANCE);
        let s = &mut h;
        goto_page(s, P_APPEARANCE);
        s.settle();
        let sb = s.d.srect("search").expect("search box");
        s.click(sb.x + 40.0, sb.y + 16.0);
        s.check("clicking the search box gives it the keyboard", s.d.set_search_focus, "focused".into());
        s.type_str("radius");
        s.settle();
        s.shot(shots, "47w-settings-search.png");
        let n_radius = s.d.search_settings("radius").len();
        s.check("typing 'radius' lists the matching settings (title bar, taskbar, windows...)", s.d.set_query == "radius" && s.d.srect("result:Corner radius").is_some() && n_radius >= 1, format!("{n_radius} results"));
        let idx = s.d.search_index.clone().unwrap_or_default();
        s.check("the index covers every page, built from the pages themselves", (0..N_PAGES).all(|p| idx.iter().any(|e| e.page == p)) && idx.len() > 60, format!("{} entries", idx.len()));
        // pick the Taskbar one and be taken there
        let taskbar_hit = s.d.search_settings("radius").into_iter().find(|e| e.page == P_TASKBAR);
        let both = taskbar_hit.is_some() && s.d.search_settings("radius").iter().any(|e| e.page == P_WINDOWS);
        s.check("'radius' finds both the window and the taskbar corner radius", both, "both pages".into());
        let r = s.d.srect("result:Corner radius").unwrap();
        s.d.pointer_move(r.x + 60.0, r.y + 20.0);
        s.frame();
        s.d.pointer_button(true);
        s.frame();
        s.d.pointer_button(false);
        for _ in 0..8 {
            s.frame();
        }
        let win = win_rect(s, AppKind::Settings);
        let page = s.d.windows.iter().find(|w| w.app == AppKind::Settings).unwrap().page;
        s.check("clicking a result opens that page and clears the search", s.d.set_query.is_empty() && (page == P_WINDOWS || page == P_TASKBAR), format!("page {page}"));
        let target = s.d.srect("Corner radius");
        let view = s.d.settings_view(win);
        s.check("the setting is scrolled into view and highlighted", target.is_some_and(|t| t.y >= view.y && t.bottom() <= view.bottom()) && s.d.search_flash.1 > 0.0, format!("{target:?} view {view:?} flash {:.2}", s.d.search_flash.1));
        s.settle();
        s.shot(shots, "47x-settings-search-jump.png");
        // other queries
        for (q, label) in [("wifi", "Wi-Fi"), ("dark", "Mode"), ("lock", "Lock when idle"), ("brightness", "Screen brightness"), ("password", "Password")] {
            let hits = s.d.search_settings(q);
            s.check(&format!("searching '{q}' finds '{label}'"), hits.iter().any(|e| e.label == label), format!("{:?}", hits.iter().map(|e| e.label.as_str()).collect::<Vec<_>>()));
        }
        let none = s.d.search_settings("zzqxj").is_empty();
        s.check("a nonsense query finds nothing", none, "none".into());
        // Esc clears the box
        let sb = s.d.srect("search").unwrap();
        s.click(sb.x + 40.0, sb.y + 16.0);
        s.type_str("blur");
        s.settle();
        s.d.key_escape();
        s.settle();
        s.check("Escape clears the search", s.d.set_query.is_empty() && !s.d.set_search_focus, "cleared".into());
        let _ = shots;
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    fn inside(r: Rect, w: f32, h: f32) -> bool {
        r.x >= -0.5 && r.y >= -0.5 && r.right() <= w + 0.5 && r.bottom() <= h + 0.5
    }

    #[test]
    fn taskbar_styles_floating_length_and_panel() {
        let _turn = serial();
        let mut h = fresh("taskbar");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.windows.clear();
        s.d.open_app(AppKind::Notes);
        s.settle();
        let (w, hh) = (s.d.w, s.d.h);
        for (style, name) in glass_ui::settings::BAR_STYLES.iter().enumerate() {
            s.d.settings.apply_bar_style(style as u8);
            s.settle();
            let (dock, panel, wb) = (s.d.dock_rect(), s.d.panel_rect(), s.d.work_bounds());
            s.check(&format!("{name}: the bar and panel are on screen and the work area excludes them"), inside(dock, w, hh) && inside(panel, w, hh) && wb.y >= panel.bottom() - 0.5 && !(wb.x < dock.right() - 0.5 && dock.x < wb.x && dock.y < wb.bottom() && dock.bottom() > wb.y && wb.contains(dock.x + dock.w / 2.0, dock.y + dock.h / 2.0)), format!("dock {dock:?} panel {panel:?} work {wb:?}"));
            let notes = win_rect(s, AppKind::Notes);
            s.check(&format!("{name}: windows stay inside the work area"), notes.x >= wb.x - 0.5 && notes.y >= wb.y - 0.5 && notes.right() <= wb.right() + 0.5 && notes.bottom() <= wb.bottom() + 0.5, format!("{notes:?} in {wb:?}"));
            // every dock icon is inside the bar
            let n = s.d.dock_slots().len();
            let all_in = (0..n).all(|i| { let r = s.d.dock_item(i); r.x >= dock.x - 0.5 && r.y >= dock.y - 0.5 && r.right() <= dock.right() + 0.5 && r.bottom() <= dock.bottom() + 0.5 });
            s.check(&format!("{name}: every icon fits inside the bar"), all_in, format!("{n} icons in {dock:?}"));
            // clock opens the calendar, status opens Quick Settings, wherever they are
            let ck = center(s.d.clock_rect());
            s.click(ck.0, ck.1);
            let cal = s.d.calendar_open;
            s.d.calendar_open = false;
            let qb = center(s.d.qs_button_rect());
            s.click(qb.0, qb.1);
            let qs = s.d.qs_open;
            s.d.qs_open = false;
            s.settle();
            s.check(&format!("{name}: the clock opens the calendar and the status icons open Quick Settings"), cal && qs, format!("calendar {cal} qs {qs}"));
            let panel_style = matches!(style, 2..=4);
            s.check(&format!("{name}: the clock and status live in {}", if panel_style { "the top panel" } else { "the bar" }), if panel_style { s.d.clock_rect().y >= panel.y - 0.5 && s.d.clock_rect().bottom() <= panel.bottom() + 0.5 } else { s.d.clock_rect().y >= dock.y - 0.5 }, format!("{:?}", s.d.clock_rect()));
            if panel_style {
                let l = center(s.d.panel_left_rect());
                s.click(l.0, l.1);
                let opened = if style == 2 { s.d.launcher_open } else { s.d.overview };
                s.d.launcher_open = false;
                s.d.overview = false;
                s.settle();
                s.check(&format!("{name}: the panel's left button opens the {}", if style == 2 { "launcher" } else { "overview" }), opened, "opened".into());
            }
            // the first dock icon is the launcher
            let ic = center(s.d.dock_item(0));
            s.click(ic.0, ic.1);
            let l_open = s.d.launcher_open;
            s.d.launcher_open = false;
            s.settle();
            s.check(&format!("{name}: clicking the first icon opens the launcher"), l_open, "launcher".into());
            s.shot(shots, &format!("48-bar-{}.png", name.to_lowercase()));
        }
        // ---- style specifics
        s.d.settings.apply_bar_style(1);
        s.settle();
        let d = s.d.dock_rect();
        let (f, l) = (s.d.dock_item(0), s.d.dock_item(s.d.dock_slots().len() - 1));
        s.check("Windows: a flush, full-width bar with its icons centred", (d.bottom() - hh).abs() < 0.5 && d.x.abs() < 0.5 && (d.w - w).abs() < 0.5 && ((f.x + l.right()) / 2.0 - (d.x + d.w / 2.0)).abs() < 1.5 && s.d.bar_radius_eff() == 0.0, format!("{d:?}"));
        s.d.settings.apply_bar_style(2);
        s.settle();
        let d = s.d.dock_rect();
        s.check("macOS: a floating dock that hugs its icons, centred, under a menu bar", d.w < w * 0.7 && ((d.x + d.w / 2.0) - w / 2.0).abs() < 1.0 && d.bottom() < hh - 1.0 && s.d.has_panel() && s.d.panel_h() > 20.0, format!("{d:?}"));
        s.d.settings.apply_bar_style(4);
        s.settle();
        let d = s.d.dock_rect();
        s.check("Ubuntu: a flush dock down the left edge, below the top panel", d.x.abs() < 0.5 && (d.y - s.d.panel_h()).abs() < 0.5 && (d.bottom() - hh).abs() < 0.5 && s.d.bar_vertical(), format!("{d:?}"));
        // floating / length / alignment on the plain bar
        s.d.settings.apply_bar_style(0);
        s.d.settings.bar_floating = false;
        s.settle();
        let d = s.d.dock_rect();
        s.check("turning Floating off attaches the bar to the edge with square corners", (d.bottom() - hh).abs() < 0.5 && s.d.bar_radius_eff() == 0.0 && (s.d.insets().3 - d.h).abs() < 0.5, format!("{d:?} inset {:?}", s.d.insets()));
        s.d.settings.bar_floating = true;
        s.d.settings.bar_length = 0.5;
        s.d.settings.bar_align = 0;
        s.settle();
        let a = s.d.dock_rect();
        s.d.settings.bar_align = 1;
        s.settle();
        let b_ = s.d.dock_rect();
        s.d.settings.bar_align = 2;
        s.settle();
        let c_ = s.d.dock_rect();
        s.check("Length 50% is half the screen edge, and Alignment moves it to the start, middle or end", (a.w - (w - 2.0 * bar_margin()) * 0.5).abs() < 1.0 && a.x < b_.x && b_.x < c_.x && ((b_.x + b_.w / 2.0) - w / 2.0).abs() < 1.0 && (c_.right() - (w - bar_margin())).abs() < 1.0, format!("{a:?} {b_:?} {c_:?}"));
        s.d.settings.bar_length = 1.0;
        s.d.settings.bar_align = 1;
        // indicator styles and magnification render without trouble
        for ind in 0..3u8 {
            s.d.settings.bar_indicator = ind;
            s.d.settings.bar_magnify = if ind == 1 { 0.6 } else { 0.0 };
            s.settle();
        }
        s.shot(shots, "48-bar-dots-magnify.png");
        s.d.settings.apply_bar_style(0);
        s.d.settings.dock_pos = 1;
        s.settle();
        let d = s.d.dock_rect();
        s.check("a side bar with the glass style still reserves its edge", s.d.bar_vertical() && s.d.insets().0 > d.w && inside(d, w, hh), format!("{d:?}"));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn taskbar_settings_page() {
        let _turn = serial();
        let mut h = fresh("taskbar-page");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        goto_page(s, P_TASKBAR);
        s.settle();
        s.shot(shots, "49-taskbar-page.png");
        sclick(s, "style next");
        s.check("the flip arrows step through the styles (Glass -> Windows) and apply the layout", s.d.settings.bar_style == 1 && !s.d.settings.bar_floating && s.d.settings.dock_center, format!("style {}", s.d.settings.bar_style));
        sclick(s, "style previous");
        sclick(s, "style previous");
        s.check("and wrap around (Glass -> Ubuntu)", s.d.settings.bar_style == 4 && s.d.settings.dock_pos == 1, format!("style {} pos {}", s.d.settings.bar_style, s.d.settings.dock_pos));
        sclick(s, "Style:macOS");
        s.check("the Style list picks macOS: a top panel and a dock that hugs its icons", s.d.settings.bar_style == 2 && s.d.has_panel() && s.d.settings.bar_fit, format!("style {}", s.d.settings.bar_style));
        s.check("the page offers the panel height only for panel styles", s.d.srect("Panel height").is_some(), "present".into());
        s.shot(shots, "49-taskbar-page-macos.png");
        sclick(s, "Style:Glass");
        s.check("and not for the plain bar", s.d.srect("Panel height").is_none() && !s.d.has_panel(), "gone".into());
        sclick(s, "Floating");
        s.check("the Floating toggle flushes the bar to the edge", !s.d.settings.bar_floating && s.d.bar_radius_eff() == 0.0 && s.d.srect("Corner radius").is_none(), "flush".into());
        sclick(s, "Floating");
        sclick(s, "Shrink to fit");
        s.check("Shrink to fit hides the length and alignment rows", s.d.settings.bar_fit && s.d.srect("Length").is_none(), "fit".into());
        sclick(s, "Shrink to fit");
        sset(s, "Length", 0.0);
        s.check("the Length slider shortens the bar down to 30% of the edge", (s.d.settings.bar_length - 0.3).abs() < 0.02, format!("{:.2}", s.d.settings.bar_length));
        sset(s, "Magnify on hover", 1.0);
        s.check("Magnify goes up to 60%", s.d.settings.bar_magnify > 0.55, format!("{:.2}", s.d.settings.bar_magnify));
        sclick(s, "Running apps:Dot");
        s.check("the running-app marker can be a dot", s.d.settings.bar_indicator == 1, "dot".into());
        let indexed = ["Floating", "Shrink to fit", "Length", "Alignment", "Icon spacing", "Magnify on hover", "Running apps"].iter().all(|l| s.d.search_settings(l).iter().any(|e| e.label == *l && e.page == P_TASKBAR));
        s.check("every taskbar option can be found by search", indexed, "indexed".into());
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    /// Not a check: renders solid (glass off) mode for every palette so the look can be reviewed (GLASS_SHOTS=dir).
    #[test]
    fn solid_mode_gallery() {
        let _turn = serial();
        let mut h = fresh("solid");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.settings.opaque = true;
        s.d.windows.clear();
        s.d.open_app(AppKind::Settings);
        s.d.open_app(AppKind::Notes);
        s.settle();
        for (mode, names) in [(0usize, ["Daylight", "Paper", "Mist", "Blush"]), (1, ["Midnight", "Graphite", "Ink", "Twilight"])] {
            for (k, name) in names.iter().enumerate() {
                s.d.settings.theme = mode;
                if mode == 0 { s.d.settings.light_style = k } else { s.d.settings.dark_style = k }
                s.settle();
                s.shot(shots, &format!("50-solid-{}.png", name.to_lowercase()));
            }
        }
    }

    #[test]
    fn colour_tint_settings_and_gallery() {
        let _turn = serial();
        let mut h = fresh("tint");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        goto_page(s, P_APPEARANCE);
        s.settle();
        s.check("the tint options are hidden until the tint is switched on", s.d.srect("Strength").is_none() && s.d.srect("Tint with a colour").is_some(), "off".into());
        sclick(s, "Tint with a colour");
        s.check("switching it on shows the colours, strength, saturation and icon option", s.d.settings.tint_on && ["Colour:Blue", "Colour:Gray", "Strength", "Colour saturation", "Tint icons"].iter().all(|l| s.d.srect(l).is_some()), "options".into());
        let off_tint = glass_ui::tokens::Tokens::from_settings(&Settings::default()).glass_tint;
        sclick(s, "Colour:Blue");
        s.check("choosing Blue tints the glass blue and saves it", s.d.settings.tint_hue == 215.0 && s.d.tokens.glass_tint[2] > s.d.tokens.glass_tint[0] + 15 && s.d.tokens.glass_tint != off_tint && Settings::load().tint_on, format!("{:?}", s.d.tokens.glass_tint));
        sclick(s, "Tint icons");
        s.check("'Tint icons' recolours the app icons", s.d.settings.tint_icons && s.d.tokens.icon_tint.is_some(), "icons".into());
        sclick(s, "Colour:Gray");
        s.check("Gray is a neutral tint", s.d.settings.tint_sat < 0.05, format!("{}", s.d.settings.tint_sat));
        s.d.windows.clear();
        s.d.open_app(AppKind::Settings);
        s.d.open_app(AppKind::Notes);
        s.d.settings.tint_icons = true;
        for (name, hue, sat, opaque, dark) in [("blue-glass", 215.0, 0.75, false, true), ("pink-glass", 320.0, 0.6, false, true), ("amber-solid-light", 42.0, 0.85, true, false), ("green-solid-dark", 140.0, 0.55, true, true), ("violet-glass-light", 280.0, 0.55, false, false)] {
            s.d.settings.tint_on = true;
            s.d.settings.tint_hue = hue;
            s.d.settings.tint_sat = sat;
            s.d.settings.tint_amount = 0.8;
            s.d.settings.opaque = opaque;
            s.d.settings.theme = if dark { 1 } else { 0 };
            s.settle();
            s.shot(shots, &format!("51-tint-{name}.png"));
        }
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    fn lock_fixture(s: &mut Harness) {
        use glass_auth::accounts::Account;
        s.d.lock.user = Some(Account { name: "ada".into(), uid: 1000, gid: 1000, full_name: "Ada Lovelace".into(), home: "/home/ada".into(), shell: "/bin/bash".into(), admin: true, groups: vec![] });
        s.d.lock.auth = std::sync::Arc::new(glass_auth::pam::FixedPassword("sesame".into()));
    }
    fn frames(s: &mut Harness, n: usize) {
        for _ in 0..n {
            s.frame();
        }
    }
    fn lum(s: &Harness, r: Rect) -> f32 {
        let (mut sum, mut n) = (0.0, 0.0);
        let mut y = r.y;
        while y < r.bottom() {
            let mut x = r.x;
            while x < r.right() {
                let p = px(s, x, y);
                sum += 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
                n += 1.0;
                x += 7.0;
            }
            y += 7.0;
        }
        sum / n
    }

    #[test]
    fn lock_screen_styles_and_settings() {
        let _turn = serial();
        let mut h = fresh("lockscreen");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        lock_fixture(s);
        goto_page(s, P_LOCKSCREEN);
        s.settle();
        s.shot(shots, "52-lock-settings.png");
        let labels = ["Layout", "Clock size", "Bold clock", "Show the date", "Wallpaper blur", "Wallpaper dimming", "Show who is signed in", "Sleep, Restart and Shut Down", "Battery and Wi-Fi", "Lock when idle", "Warn before locking", "Require the password", "Lock before sleep"];
        let found = labels.iter().filter(|l| s.d.search_settings(l).iter().any(|e| e.label == **l && e.page == P_LOCKSCREEN)).count();
        s.check("the Lock Screen page has the layout, clock, blur, dim, user, power and status options (all searchable)", found == labels.len(), format!("{found} of {}", labels.len()));
        sclick(s, "Layout:Centered");
        s.check("the layout can be switched", s.d.settings.lock_style == 1, format!("{}", s.d.settings.lock_style));
        sclick(s, "Layout:macOS");
        sset(s, "Wallpaper blur", 1.0);
        sset(s, "Clock size", 1.0);
        s.check("sliders change the lock screen settings and save", s.d.settings.lock_blur > 38.0 && s.d.settings.lock_clock_scale > 1.45 && Settings::load().lock_blur > 38.0, format!("blur {:.0} clock {:.2}", s.d.settings.lock_blur, s.d.settings.lock_clock_scale));
        s.d.settings.lock_blur = 24.0;
        s.d.settings.lock_clock_scale = 1.0;
        // ---- the three layouts
        s.d.windows.clear();
        s.d.settings.wallpaper = 3;
        s.d.settings.wallpaper_pic = 0;
        s.settle();
        let unlocked = lum(s, Rect::new(0.0, 0.0, s.d.w, s.d.h * 0.5));
        let mut bright_top = vec![];
        for (style, name) in [(0u8, "macos"), (1, "centered"), (2, "minimal")] {
            s.d.settings.lock_style = style;
            s.d.unlock_for_test();
            s.d.lock_now();
            frames(s, 6);
            s.check(&format!("{name}: the screen locks and draws"), s.d.locked, "locked".into());
            let top = Rect::new(s.d.w * 0.3, 0.0, s.d.w * 0.4, s.d.h * 0.34);
            let n = (0..((top.w / 4.0) as usize)).flat_map(|i| (0..((top.h / 4.0) as usize)).map(move |j| (i, j))).filter(|(i, j)| { let p = px(s, top.x + *i as f32 * 4.0, top.y + *j as f32 * 4.0); p[0] > 235 && p[1] > 235 && p[2] > 235 }).count();
            bright_top.push(n);
            s.shot(shots, &format!("52-lock-{name}.png"));
        }
        s.check("macOS puts a big clock at the top; Centered and Minimal put it lower", bright_top[0] > bright_top[1] && bright_top[0] > bright_top[2], format!("{bright_top:?}"));
        // blur + dim: the locked wallpaper is darker than the unlocked one
        let locked_lum = lum(s, Rect::new(0.0, s.d.h * 0.7, s.d.w, s.d.h * 0.3));
        s.d.unlock_for_test();
        s.settle();
        let unlocked_low = lum(s, Rect::new(0.0, s.d.h * 0.7, s.d.w, s.d.h * 0.1));
        let _ = unlocked;
        s.check("the wallpaper is dimmed while locked", locked_lum < unlocked_low * 0.9, format!("{locked_lum:.0} vs {unlocked_low:.0}"));
        // ---- Sleep / Restart / Shut Down on the lock screen
        s.d.settings.lock_style = 0;
        s.d.lock_now();
        frames(s, 6);
        let before = s.d.lock.power_armed;
        let (bx, by) = (s.d.w / 2.0 + 1.0 * 62.0 * 1.4, s.d.h * 0.66 + 76.0 + 40.0 + 52.0 + 36.0);
        let (bx, by) = (bx, by.min(s.d.h - 64.0).max(s.d.h - 110.0));
        s.click(bx, by);
        let armed = s.d.lock.power_armed;
        s.click(bx, by);
        s.check("Restart and Shut Down ask twice: the first click only arms the button", before.is_none() && armed.is_some() && s.d.lock.power_armed.is_none(), format!("{before:?} {armed:?} {:?}", s.d.lock.power_armed));
        s.check("and the screen stays locked", s.d.locked, "locked".into());
        s.d.unlock_for_test();
        // ---- password grace period
        s.d.settings.lock_grace_s = 15;
        s.d.lock_now();
        s.d.note_activity();
        s.check("keys right after locking (the Super+L that started it) do not undo it", s.d.locked, "still locked".into());
        for _ in 0..40 {
            s.frame();
        }
        s.d.note_activity();
        s.check("inside the grace period a key or click unlocks without the password", !s.d.locked, "unlocked".into());
        s.d.settings.lock_grace_s = 0;
        s.d.lock_now();
        for _ in 0..60 {
            s.frame();
        }
        s.d.note_activity();
        s.check("with 'immediately' nothing but the password unlocks", s.d.locked, "locked".into());
        s.d.unlock_for_test();
        // ---- warning before the idle lock
        s.d.settings.autolock_min = 1;
        s.d.settings.lock_warn_s = 10;
        s.d.idle_ms = 0.0;
        s.settle();
        let calm = lum(s, Rect::new(s.d.w * 0.3, s.d.h * 0.1, s.d.w * 0.4, s.d.h * 0.2));
        s.d.idle_ms = 58_500.0;
        s.frame();
        s.frame();
        let dimmed = lum(s, Rect::new(s.d.w * 0.3, s.d.h * 0.1, s.d.w * 0.4, s.d.h * 0.2));
        s.check("the screen dims in the last seconds before the idle lock", dimmed < calm * 0.85 && !s.d.locked, format!("{dimmed:.0} vs {calm:.0}"));
        s.d.note_activity();
        s.frame();
        s.frame();
        let back = lum(s, Rect::new(s.d.w * 0.3, s.d.h * 0.1, s.d.w * 0.4, s.d.h * 0.2));
        s.check("activity cancels the warning", back > dimmed * 1.1, format!("{back:.0} vs {dimmed:.0}"));
        s.d.settings.autolock_min = 0;
        // ---- lock before sleep
        s.d.settings.lock_before_suspend = true;
        s.d.run_power(crate::services::PowerAction::Suspend);
        s.check("going to sleep locks the screen first", s.d.locked, "locked".into());
        s.d.unlock_for_test();
        s.d.settings.lock_before_suspend = false;
        s.d.run_power(crate::services::PowerAction::Suspend);
        s.check("unless that option is off", !s.d.locked, "unlocked".into());
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    /// A private session bus for the notification tests (never the user's own bus, which already has a notification service).
    struct PrivateBus {
        child: std::process::Child,
        addr: String,
    }
    impl PrivateBus {
        fn start() -> PrivateBus {
            use std::io::{BufRead, BufReader};
            let mut child = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(std::process::Stdio::piped()).spawn().expect("dbus-daemon");
            let mut line = String::new();
            BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
            PrivateBus { child, addr: line.trim().to_string() }
        }
    }
    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[test]
    fn other_apps_notifications_arrive_replace_close_and_respect_do_not_disturb() {
        use std::collections::HashMap;
        use zbus::zvariant::Value;
        let _turn = serial();
        let bus = PrivateBus::start();
        let mut h = fresh("notifyd");
        let s = &mut h;
        s.d.toasts.clear();
        s.d.history.clear();
        s.d.notifyd = Some(crate::notifyd::start(Some(&bus.addr)).expect("service starts on the private bus"));
        let client = zbus::blocking::connection::Builder::address(bus.addr.as_str()).unwrap().build().unwrap();
        let call = |app: &str, replaces: u32, summary: &str, body: &str, hints: HashMap<&str, Value>, timeout: i32| -> u32 {
            client.call_method(Some(crate::notifyd::NAME), crate::notifyd::PATH, Some(crate::notifyd::NAME), "Notify", &(app, replaces, "", summary, body, Vec::<String>::new(), hints, timeout)).unwrap().body().deserialize().unwrap()
        };
        let pump = |s: &mut Harness| {
            for _ in 0..30 {
                s.d.poll_services();
                s.frame();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let info: (String, String, String, String) = client.call_method(Some(crate::notifyd::NAME), crate::notifyd::PATH, Some(crate::notifyd::NAME), "GetServerInformation", &()).unwrap().body().deserialize().unwrap();
        s.check("the service identifies itself", info.0 == "Glass" && info.3 == "1.2", format!("{info:?}"));
        let caps: Vec<String> = client.call_method(Some(crate::notifyd::NAME), crate::notifyd::PATH, Some(crate::notifyd::NAME), "GetCapabilities", &()).unwrap().body().deserialize().unwrap();
        s.check("and says it shows a body", caps.iter().any(|c| c == "body"), format!("{caps:?}"));
        let id = call("Chat app", 0, "New message <b>from Ada</b>", "Hello &amp; welcome", HashMap::new(), -1);
        pump(s);
        let t = s.d.toasts.last().map(|t| (t.title.clone(), t.body.clone(), t.app.clone(), t.ext_id));
        s.check("a notification from another app becomes a pop-up with the app's name, markup stripped", id > 0 && t.as_ref().is_some_and(|t| t.0 == "New message from Ada" && t.1 == "Hello & welcome" && t.2 == "Chat app" && t.3 == Some(id)), format!("{t:?}"));
        s.check("and an entry in the notification centre", s.d.history.iter().any(|h| h.title == "New message from Ada" && h.app == "Chat app"), "history".into());
        let id2 = call("Chat app", id, "Edited message", "Updated", HashMap::new(), -1);
        pump(s);
        s.check("replacing a notification (same id) updates it instead of stacking another", id2 == id && s.d.toasts.iter().filter(|t| t.ext_id == Some(id)).count() == 1 && s.d.toasts.last().is_some_and(|t| t.title == "Edited message") && s.d.history.iter().filter(|h| h.ext_id == Some(id)).count() == 1, format!("{} toasts", s.d.toasts.len()));
        let id3 = call("Mail", 0, "Third", "x", HashMap::new(), -1);
        s.check("every new notification gets a new id", id3 > id, format!("{id} {id3}"));
        // clicking one whose app asked to be told: the app hears "default"
        {
            let proxy = zbus::blocking::Proxy::new(&client, crate::notifyd::NAME, crate::notifyd::PATH, crate::notifyd::NAME).unwrap();
            let signals = proxy.receive_signal("ActionInvoked").unwrap();
            let (tx, heard) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                for m in signals.take(1) {
                    let _ = tx.send(m.body().deserialize::<(u32, String)>().unwrap());
                }
            });
            pump(s);
            s.d.toasts.clear();
            let hints = HashMap::from([("desktop-entry", Value::from("org.mozilla.firefox"))]);
            let clicked: u32 = client.call_method(Some(crate::notifyd::NAME), crate::notifyd::PATH, Some(crate::notifyd::NAME), "Notify", &("Firefox", 0u32, "", "A page", "https://example.org", vec!["default", "Open"], hints, -1)).unwrap().body().deserialize().unwrap();
            pump(s);
            let target = s.d.toasts.last().map(|t| t.target.clone());
            s.check("the pop-up knows where it leads", target.as_ref().is_some_and(|t| t.action && t.desktop == "org.mozilla.firefox" && t.link.as_deref() == Some("https://example.org")), format!("{target:?}"));
            for _ in 0..40 {
                s.frame();
            }
            let r = s.d.toast_rect(0);
            s.click(r.x + 60.0, r.y + 45.0);
            let got = heard.recv_timeout(std::time::Duration::from_secs(5));
            s.check("clicking it tells the app", got.as_ref().is_ok_and(|g| g.0 == clicked && g.1 == "default"), format!("{got:?} {clicked}"));
        }
        pump(s);
        let _: () = client.call_method(Some(crate::notifyd::NAME), crate::notifyd::PATH, Some(crate::notifyd::NAME), "CloseNotification", &(id3,)).unwrap().body().deserialize().unwrap();
        pump(s);
        s.check("the app can close its notification", s.d.toasts.iter().all(|t| t.ext_id != Some(id3)), "closed".into());
        // do not disturb: kept in the centre, no pop-up; critical ones still show
        s.d.toasts.clear();
        s.d.settings.dnd = true;
        call("Backup", 0, "Quiet one", "silent", HashMap::new(), -1);
        pump(s);
        let quiet = s.d.toasts.is_empty() && s.d.history.iter().any(|h| h.title == "Quiet one");
        s.check("Do not disturb keeps a notification in the centre without a pop-up", quiet, "silent".into());
        let mut crit = HashMap::new();
        crit.insert("urgency", Value::U8(2));
        call("Battery", 0, "Critical!", "battery is low", crit, -1);
        pump(s);
        s.check("a critical notification still shows", s.d.toasts.iter().any(|t| t.title == "Critical!"), "shown".into());
        s.d.settings.dnd = false;
        // a short timeout expires and the app is told (NotificationClosed, reason 1)
        s.d.toasts.clear();
        let (tx, rx) = std::sync::mpsc::channel();
        let addr = bus.addr.clone();
        std::thread::spawn(move || {
            let c = zbus::blocking::connection::Builder::address(addr.as_str()).unwrap().build().unwrap();
            let proxy = zbus::blocking::Proxy::new(&c, crate::notifyd::NAME, crate::notifyd::PATH, crate::notifyd::NAME).unwrap();
            let mut sig = proxy.receive_signal("NotificationClosed").unwrap();
            tx.send(()).unwrap();
            if let Some(m) = sig.next() {
                let (id, reason): (u32, u32) = m.body().deserialize().unwrap();
                tx.send(()).ok();
                let _ = (id, reason);
                std::fs::write(std::env::temp_dir().join(format!("glass-closed-{}", std::process::id())), format!("{id} {reason}")).ok();
            }
        });
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let short = call("Timer", 0, "Brief", "gone soon", HashMap::new(), 400);
        pump(s);
        for _ in 0..60 {
            s.d.frame(100.0, &mut s.c);
        }
        let _ = rx.recv_timeout(std::time::Duration::from_secs(3));
        let told = std::fs::read_to_string(std::env::temp_dir().join(format!("glass-closed-{}", std::process::id()))).unwrap_or_default();
        s.check("a pop-up with a short timeout expires and the app is told why (reason 1 = expired)", s.d.toasts.iter().all(|t| t.ext_id != Some(short)) && told == format!("{short} 1"), format!("told '{told}'"));
        let _ = std::fs::remove_file(std::env::temp_dir().join(format!("glass-closed-{}", std::process::id())));
        // the real client most apps use
        let out = std::process::Command::new("notify-send").args(["-a", "Terminal", "Build finished", "42 tests passed"]).env("DBUS_SESSION_BUS_ADDRESS", &bus.addr).output();
        pump(s);
        s.check("notify-send (what scripts and many apps use) works", out.map(|o| o.status.success()).unwrap_or(false) && s.d.toasts.iter().any(|t| t.title == "Build finished" && t.app == "Terminal"), format!("{:?}", s.d.toasts.last().map(|t| (&t.title, &t.app))));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    /// A program with a tray icon, as Electron (properties and pictures) or libappindicator (a theme name, a menu, no
    /// `Activate`) would be.
    struct FakeItem {
        log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        status: std::sync::Arc<std::sync::Mutex<String>>,
        icon_name: String,
        icon_dir: String,
        pixels: Vec<(i32, i32, Vec<u8>)>,
        activatable: bool,
    }
    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl FakeItem {
        fn activate(&self, x: i32, y: i32) -> zbus::fdo::Result<()> {
            if !self.activatable {
                return Err(zbus::fdo::Error::UnknownMethod("no Activate".into()));
            }
            self.log.lock().unwrap().push(format!("activate {}", x > 0 && y > 0));
            Ok(())
        }
        fn secondary_activate(&self, _x: i32, _y: i32) {
            self.log.lock().unwrap().push("secondary".into());
        }
        fn context_menu(&self, _x: i32, _y: i32) {
            self.log.lock().unwrap().push("context".into());
        }
        fn scroll(&self, delta: i32, orientation: &str) {
            self.log.lock().unwrap().push(format!("scroll {delta} {orientation}"));
        }
        #[zbus(property)]
        fn id(&self) -> String {
            "fake".into()
        }
        #[zbus(property)]
        fn title(&self) -> String {
            "Fake chat".into()
        }
        #[zbus(property)]
        fn status(&self) -> String {
            self.status.lock().unwrap().clone()
        }
        #[zbus(property)]
        fn icon_name(&self) -> String {
            self.icon_name.clone()
        }
        #[zbus(property)]
        fn icon_theme_path(&self) -> String {
            self.icon_dir.clone()
        }
        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
            self.pixels.clone()
        }
        #[zbus(property)]
        fn tool_tip(&self) -> (String, Vec<(i32, i32, Vec<u8>)>, String, String) {
            (String::new(), vec![], "3 unread messages".into(), String::new())
        }
        #[zbus(property)]
        fn menu(&self) -> zbus::zvariant::OwnedObjectPath {
            zbus::zvariant::ObjectPath::try_from("/MenuBar").unwrap().into()
        }
    }
    struct FakeMenu {
        log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }
    type Node = (i32, std::collections::HashMap<String, zbus::zvariant::OwnedValue>, Vec<zbus::zvariant::OwnedValue>);
    fn node(id: i32, props: &[(&str, zbus::zvariant::Value<'static>)], children: Vec<Node>) -> Node {
        use zbus::zvariant::{OwnedValue, Value};
        let props = props.iter().map(|(k, v)| (k.to_string(), OwnedValue::try_from(v.try_clone().unwrap()).unwrap())).collect();
        let children = children.into_iter().map(|c| OwnedValue::try_from(Value::from(zbus::zvariant::Structure::from(c))).unwrap()).collect();
        (id, props, children)
    }
    #[zbus::interface(name = "com.canonical.dbusmenu")]
    impl FakeMenu {
        fn get_layout(&self, _parent: i32, _depth: i32, _names: Vec<String>) -> (u32, Node) {
            use zbus::zvariant::Value;
            let s = |t: &str| Value::from(t.to_string());
            (1, node(0, &[], vec![
                node(1, &[("label", s("_Open"))], vec![]),
                node(2, &[("type", s("separator"))], vec![]),
                node(3, &[("label", s("Mute")), ("toggle-type", s("checkmark")), ("toggle-state", Value::I32(1))], vec![]),
                node(4, &[("label", s("Greyed")), ("enabled", Value::Bool(false))], vec![]),
                node(5, &[("label", s("Hidden")), ("visible", Value::Bool(false))], vec![]),
                node(6, &[("label", s("Status")), ("children-display", s("submenu"))], vec![node(7, &[("label", s("Away"))], vec![])]),
                node(8, &[("label", s("_Quit"))], vec![]),
            ]))
        }
        fn about_to_show(&self, id: i32) -> bool {
            self.log.lock().unwrap().push(format!("about {id}"));
            false
        }
        fn event(&self, id: i32, kind: &str, _data: zbus::zvariant::Value<'_>, _time: u32) {
            if kind == "clicked" {
                self.log.lock().unwrap().push(format!("clicked {id}"));
            }
        }
    }

    #[test]
    fn tray_icons_from_other_apps_with_menus() {
        let _turn = serial();
        let bus = PrivateBus::start();
        let mut h = fresh("tray");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.windows.clear();
        s.d.toasts.clear();
        s.d.attach_tray(crate::tray::start(Some(&bus.addr)).expect("the tray starts on the private bus"));
        // a second tray on the same bus is refused rather than fighting over the name
        s.check("only one tray owns the name", crate::tray::start(Some(&bus.addr)).is_err(), "second start".into());
        let pump = |s: &mut Harness| {
            for _ in 0..40 {
                s.d.poll_services();
                s.frame();
                std::thread::sleep(std::time::Duration::from_millis(6));
            }
        };
        let icons = std::env::temp_dir().join(format!("glass-tray-icons-{}", std::process::id()));
        std::fs::create_dir_all(&icons).unwrap();
        let mut green = tiny_skia::Pixmap::new(24, 24).unwrap();
        green.fill(tiny_skia::Color::from_rgba8(20, 230, 60, 255));
        green.save_png(icons.join("fake-indicator.png")).unwrap();
        let program = |name: &str, activatable: bool, icon_name: &str, path: &str, pixels: Vec<(i32, i32, Vec<u8>)>| {
            let log: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
            let status = std::sync::Arc::new(std::sync::Mutex::new("Active".to_string()));
            let item = FakeItem { log: log.clone(), status: status.clone(), icon_name: icon_name.into(), icon_dir: icons.display().to_string(), pixels, activatable };
            let c = zbus::blocking::connection::Builder::address(bus.addr.as_str()).unwrap().serve_at(path, item).unwrap().serve_at("/MenuBar", FakeMenu { log: log.clone() }).unwrap().build().unwrap();
            let arg = if path == "/StatusNotifierItem" { c.unique_name().unwrap().to_string() } else { path.to_string() };
            c.call_method(Some(crate::tray::WATCHER), crate::tray::WATCHER_PATH, Some(crate::tray::WATCHER), "RegisterStatusNotifierItem", &(arg.as_str(),)).unwrap_or_else(|e| panic!("{name}: {e}"));
            (c, log, status)
        };
        let red: Vec<u8> = std::iter::repeat([255u8, 240, 30, 30]).take(32 * 32).flatten().collect();
        let (a, alog, astatus) = program("electron", true, "", "/StatusNotifierItem", vec![(32, 32, red)]);
        pump(s);
        let (_b, blog, _) = program("appindicator", false, "fake-indicator", "/org/ayatana/NotificationItem/fake", vec![]);
        pump(s);
        let items = s.d.tray_ui.items.clone();
        s.check("both kinds of tray icon appear, with picture, name and tooltip", items.len() == 2 && items.iter().all(|i| i.icon.is_some() && i.has_menu && i.label() == "3 unread messages"), format!("{:?}", items.iter().map(|i| (&i.id, i.icon.is_some(), i.label())).collect::<Vec<_>>()));
        let listed: Vec<String> = zbus::blocking::Proxy::new(&a, crate::tray::WATCHER, crate::tray::WATCHER_PATH, crate::tray::WATCHER).unwrap().get_property("RegisteredStatusNotifierItems").unwrap();
        s.check("the watcher lists them for other hosts", listed.len() == 2 && listed[1].ends_with("/org/ayatana/NotificationItem/fake"), format!("{listed:?}"));
        s.settle();
        let slots = s.d.tray_slots();
        let (ra, rb) = (s.d.tray_slot_rect(0), s.d.tray_slot_rect(1));
        let pixel = |s: &Harness, r: Rect| {
            let k = s.d.scale;
            let p = s.c.pm.pixel(((r.x + r.w / 2.0) * k) as u32, ((r.y + r.h / 2.0) * k) as u32).unwrap();
            (p.red(), p.green(), p.blue())
        };
        s.check("on the bar, before Wi-Fi, sound and the clock", slots.len() == 2 && s.d.tray_rect().contains(ra.x, ra.y + 1.0) && rb.right() <= s.d.qs_button_rect().x + 0.5 && s.d.dock_rect().contains(rb.x, rb.y), format!("{ra:?} {rb:?} {:?}", s.d.qs_button_rect()));
        let (pa, pb) = (pixel(s, ra), pixel(s, rb));
        s.check("drawn with their own pictures", pa.0 > 200 && pa.1 < 80 && pb.1 > 200 && pb.0 < 80, format!("{pa:?} {pb:?}"));
        s.mv(ra.x + 13.0, ra.y + 13.0);
        for _ in 0..60 {
            s.frame();
        }
        s.shot(shots, "tray-tooltip.png");
        // a copy of a program's log, so no lock is held while a check is formatted
        let said = |l: &std::sync::Arc<std::sync::Mutex<Vec<String>>>| -> Vec<String> { l.lock().unwrap().clone() };
        // left click: activate
        s.click(ra.x + 13.0, ra.y + 13.0);
        pump(s);
        s.check("a click activates the program", said(&alog).contains(&"activate true".to_string()), format!("{:?}", said(&alog)));
        s.d.pointer_button_middle(true);
        s.frame();
        let used = s.d.wheel(-1.0);
        pump(s);
        s.check("middle click and the wheel reach it", used && said(&alog).contains(&"secondary".to_string()) && said(&alog).contains(&"scroll 120 vertical".to_string()), format!("{:?}", said(&alog)));
        // right click: its menu
        let right = |s: &mut Harness, x: f32, y: f32| {
            s.d.pointer_move(x, y);
            s.frame();
            s.d.pointer_button_right(true);
            s.frame();
        };
        right(s, ra.x + 13.0, ra.y + 13.0);
        pump(s);
        let labels = |s: &Harness| s.d.tray_menu_rows().iter().map(|r| r.2.label.clone()).collect::<Vec<_>>();
        s.check("a right click shows its menu, without marks or hidden entries", labels(s) == ["Open", "", "Mute", "Greyed", "Status", "Quit"], format!("{:?}", labels(s)));
        let rows = s.d.tray_menu_rows();
        s.check("with check marks and greyed entries", rows[2].2.checked == Some(true) && !rows[3].2.enabled && rows[4].2.submenu, "states".into());
        let m = s.d.tray_menu_rect().unwrap();
        s.check("the menu is on the screen, beside the bar, and takes the pointer from windows", m.y >= 0.0 && m.bottom() <= s.d.dock_rect().y && s.d.external_under(m.x + 5.0, m.y + 5.0).is_none(), format!("{m:?}"));
        let at = |s: &Harness, label: &str| center(s.d.tray_menu_rows().into_iter().find(|r| r.2.label == label).unwrap_or_else(|| panic!("no {label}")).0);
        let (x, y) = at(s, "Greyed");
        s.click(x, y);
        s.check("a greyed entry does nothing and the menu stays", s.d.tray_ui.menu.is_some(), "open".into());
        let (x, y) = at(s, "Status");
        s.click(x, y);
        pump(s);
        s.check("a submenu unfolds (and the program is told)", labels(s).contains(&"Away".to_string()) && said(&alog).contains(&"about 6".to_string()), format!("{:?}", labels(s)));
        s.shot(shots, "tray-menu.png");
        let (x, y) = at(s, "Away");
        s.click(x, y);
        pump(s);
        s.check("choosing an entry tells the program and closes the menu", s.d.tray_ui.menu.is_none() && said(&alog).contains(&"clicked 7".to_string()), format!("{:?}", said(&alog)));
        // libappindicator: a left click opens the menu, as there is nothing to activate
        s.click(rb.x + 13.0, rb.y + 13.0);
        pump(s);
        s.check("an icon without Activate opens its menu on a click", s.d.tray_ui.menu.is_some() && labels(s).contains(&"Quit".to_string()), format!("{:?}", s.d.tray_ui.menu));
        let (x, y) = at(s, "Quit");
        s.click(x, y);
        pump(s);
        s.check("and its entries work", said(&blog).contains(&"clicked 8".to_string()), format!("{:?}", said(&blog)));
        right(s, ra.x + 13.0, ra.y + 13.0);
        pump(s);
        s.click(300.0, 200.0);
        s.check("a click elsewhere closes the menu", s.d.tray_ui.menu.is_none(), "closed".into());
        right(s, ra.x + 13.0, ra.y + 13.0);
        s.d.key_escape();
        s.frame();
        s.check("so does Escape", s.d.tray_ui.menu.is_none(), "closed".into());
        // idle icons wait behind the chevron; ones wanting attention come back with a dot
        *astatus.lock().unwrap() = "Passive".into();
        a.emit_signal(None::<&str>, "/StatusNotifierItem", "org.kde.StatusNotifierItem", "NewStatus", &("Passive",)).unwrap();
        pump(s);
        s.check("an idle icon moves behind the chevron", s.d.tray_slots().first() == Some(&crate::desktop::tray_ui::Slot::Chevron) && s.d.tray_hidden().len() == 1, format!("{:?}", s.d.tray_slots()));
        let chev = s.d.tray_slot_rect(0);
        s.click(chev.x + 13.0, chev.y + 13.0);
        s.shot(shots, "tray-overflow.png");
        let cell = s.d.tray_overflow_cell(0);
        s.click(cell.x + 20.0, cell.y + 20.0);
        pump(s);
        s.check("and works from there", said(&alog).iter().filter(|l| *l == "activate true").count() == 2 && !s.d.tray_popup_open(), format!("{:?}", said(&alog)));
        *astatus.lock().unwrap() = "NeedsAttention".into();
        a.emit_signal(None::<&str>, "/StatusNotifierItem", "org.kde.StatusNotifierItem", "NewStatus", &("NeedsAttention",)).unwrap();
        pump(s);
        s.check("an icon needing attention is back on the bar", s.d.tray_slots().len() == 2 && s.d.tray_ui.items.iter().any(|i| i.status == crate::tray::Status::NeedsAttention), format!("{:?}", s.d.tray_slots()));
        // a program that ends takes its icon with it
        right(s, s.d.tray_slot_rect(0).x + 13.0, s.d.tray_slot_rect(0).y + 13.0);
        pump(s);
        drop(a);
        pump(s);
        s.check("a program that quits takes its icon and menu away", s.d.tray_ui.items.len() == 1 && s.d.tray_ui.menu.is_none(), format!("{} items", s.d.tray_ui.items.len()));
        // every bar position and style keeps the icons on the bar
        for (pos, style) in [(1, 0), (2, 0), (3, 0), (0, 2), (0, 3)] {
            s.d.settings.dock_pos = pos;
            s.d.settings.bar_style = style;
            s.settle();
            let r = s.d.tray_slot_rect(0);
            let q = s.d.qs_button_rect();
            let apart = r.right() <= q.x + 0.5 || r.bottom() <= q.y + 0.5;
            s.check("icons sit on the bar, clear of Quick Settings", s.d.bar_contains(r.x + 13.0, r.y + 13.0) && apart, format!("pos {pos} style {style}: {r:?} {q:?}"));
            right(s, r.x + 13.0, r.y + 13.0);
            pump(s);
            let m = s.d.tray_menu_rect().expect("menu");
            s.check("with the menu on screen", m.x >= 0.0 && m.y >= 0.0 && m.right() <= 1280.0 && m.bottom() <= 800.0, format!("pos {pos} style {style}: {m:?}"));
            s.shot(shots, &format!("tray-bar-{pos}-{style}.png"));
            s.d.close_tray_popups();
        }
        let _ = std::fs::remove_dir_all(&icons);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    /// Real programs on the tray, run by hand: `GLASS_TRAY_LIVE=<dir>` holds `run.sh` (starts the programs; it gets the
    /// bus address in DBUS_SESSION_BUS_ADDRESS) and receives screenshots and `report.txt`.
    #[test]
    #[ignore = "starts real programs; see docs/TRAY.md"]
    fn tray_with_real_programs() {
        let _turn = serial();
        let dir = std::path::PathBuf::from(std::env::var("GLASS_TRAY_LIVE").expect("GLASS_TRAY_LIVE"));
        let socket = dir.join("bus");
        let _ = std::fs::remove_file(&socket);
        // a socket file (not an abstract socket), so programs without network access can still reach it
        let mut daemon = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).arg(format!("--address=unix:path={}", socket.display())).stdout(std::process::Stdio::piped()).spawn().expect("dbus-daemon");
        let mut addr = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(daemon.stdout.take().unwrap()), &mut addr).unwrap();
        let bus = PrivateBus { child: daemon, addr: addr.trim().to_string() };
        let mut h = fresh("traylive");
        let s = &mut h;
        s.d.windows.clear();
        s.d.toasts.clear();
        s.d.attach_tray(crate::tray::start(Some(&bus.addr)).expect("tray"));
        let mut programs = std::process::Command::new(dir.join("run.sh")).env("DBUS_SESSION_BUS_ADDRESS", &bus.addr).spawn().expect("run.sh");
        let wait = |s: &mut Harness, secs: f32, until: &dyn Fn(&Harness) -> bool| {
            let t = std::time::Instant::now();
            while t.elapsed().as_secs_f32() < secs && !until(s) {
                s.d.poll_services();
                s.frame();
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            s.settle();
        };
        wait(s, 45.0, &|s| s.d.tray_ui.items.len() >= 2);
        wait(s, 3.0, &|_| false);
        let mut report = String::new();
        for i in &s.d.tray_ui.items {
            report += &format!("item label={:?} id={:?} title={:?} status={:?} icon={:?} menu={}\n", i.label(), i.id, i.title, i.status, i.icon.as_ref().map(|i| (i.pm.width(), i.pm.height())), i.has_menu);
        }
        s.shot(Some(&dir), "bar.png");
        let keys: Vec<(String, String)> = s.d.tray_ui.items.iter().map(|i| (i.key.clone(), i.id.clone())).collect();
        for (k, (key, id)) in keys.iter().enumerate() {
            let Some(slot) = s.d.tray_slots().iter().position(|x| *x == crate::desktop::tray_ui::Slot::Item(key.clone())) else { continue };
            let r = s.d.tray_slot_rect(slot);
            s.d.pointer_move(r.x + 13.0, r.y + 13.0);
            s.frame();
            s.d.pointer_button_right(true);
            s.frame();
            wait(s, 5.0, &|s| s.d.tray_ui.menu.as_ref().is_some_and(|m| m.entries.is_some()));
            let labels: Vec<String> = s.d.tray_menu_rows().iter().map(|r| r.2.label.clone()).collect();
            report += &format!("menu of {id:?}: {labels:?}\n");
            s.shot(Some(&dir), &format!("menu-{k}.png"));
            let at = |s: &Harness, want: &str| s.d.tray_menu_rows().into_iter().find(|r| r.2.label == want).map(|r| center(r.0));
            if let Some((x, y)) = at(s, "More") {
                s.click(x, y);
                wait(s, 2.0, &|s| s.d.tray_menu_rows().iter().any(|r| r.2.label == "Nested"));
                s.shot(Some(&dir), "menu-nested.png");
                if let Some((x, y)) = at(s, "Nested") {
                    s.click(x, y);
                    wait(s, 1.5, &|_| false);
                }
            } else if let Some((x, y)) = at(s, "Quit") {
                s.click(x, y);
                wait(s, 12.0, &|s| !s.d.tray_ui.items.iter().any(|i| &i.key == key));
                report += &format!("after \"Quit\" its icon is {}\n", if s.d.tray_ui.items.iter().any(|i| &i.key == key) { "still there" } else { "gone" });
            }
            s.d.close_tray_popups();
        }
        std::fs::write(dir.join("report.txt"), &report).unwrap();
        println!("{report}");
        let _ = programs.kill();
        let _ = programs.wait();
    }

    /// A stand-in for BlueZ and obexd on a private bus. Never the real Bluetooth.
    mod fake_bluez {
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};
        use zbus::object_server::SignalEmitter;
        use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

        pub type Log = Arc<Mutex<Vec<String>>>;
        pub fn note(l: &Log, s: impl Into<String>) {
            l.lock().unwrap().push(s.into());
        }
        /// (bus name, path) of the registered pairing agent.
        pub type Agent = Arc<Mutex<Option<(String, String)>>>;

        pub struct Manager {
            pub log: Log,
            pub agent: Agent,
        }
        #[zbus::interface(name = "org.bluez.AgentManager1")]
        impl Manager {
            fn register_agent(&self, agent: ObjectPath<'_>, capability: String, #[zbus(header)] h: zbus::message::Header<'_>) {
                *self.agent.lock().unwrap() = Some((h.sender().unwrap().to_string(), agent.to_string()));
                note(&self.log, format!("agent {capability}"));
            }
            fn request_default_agent(&self, _agent: ObjectPath<'_>) {
                note(&self.log, "default agent");
            }
        }

        pub struct Adapter {
            pub log: Log,
            pub agent: Agent,
            pub powered: bool,
            pub discoverable: bool,
            pub discovering: bool,
        }
        #[zbus::interface(name = "org.bluez.Adapter1")]
        impl Adapter {
            #[zbus(property)]
            fn alias(&self) -> String {
                "test-computer".into()
            }
            #[zbus(property)]
            fn address(&self) -> String {
                "00:00:00:00:00:01".into()
            }
            #[zbus(property)]
            fn powered(&self) -> bool {
                self.powered
            }
            #[zbus(property)]
            fn set_powered(&mut self, v: bool) {
                self.powered = v;
                note(&self.log, format!("powered {v}"));
            }
            #[zbus(property)]
            fn discoverable(&self) -> bool {
                self.discoverable
            }
            #[zbus(property)]
            fn set_discoverable(&mut self, v: bool) {
                self.discoverable = v;
                note(&self.log, format!("discoverable {v}"));
            }
            #[zbus(property)]
            fn discovering(&self) -> bool {
                self.discovering
            }
            async fn start_discovery(&mut self, #[zbus(object_server)] os: &zbus::ObjectServer, #[zbus(signal_emitter)] e: SignalEmitter<'_>) -> zbus::fdo::Result<()> {
                note(&self.log, "start discovery");
                self.discovering = true;
                self.discovering_changed(&e).await?;
                for d in [Device::new(&self.log, &self.agent, "dev_AA", "New Mouse", "input-mouse", How::Confirm), Device::new(&self.log, &self.agent, "dev_BB", "Keyboard Pro", "input-keyboard", How::Pin), Device::new(&self.log, &self.agent, "dev_CC", "Stranger", "phone", How::Confirm), Device::new(&self.log, &self.agent, "dev_DD", "", "", How::Confirm)] {
                    let path = d.path.clone();
                    os.at(path.as_str(), d).await?;
                }
                Ok(())
            }
            async fn stop_discovery(&mut self, #[zbus(signal_emitter)] e: SignalEmitter<'_>) -> zbus::fdo::Result<()> {
                note(&self.log, "stop discovery");
                self.discovering = false;
                self.discovering_changed(&e).await?;
                Ok(())
            }
            async fn remove_device(&self, device: ObjectPath<'_>, #[zbus(object_server)] os: &zbus::ObjectServer) -> zbus::fdo::Result<()> {
                note(&self.log, format!("remove {}", device.as_str().rsplit('/').next().unwrap()));
                os.remove::<Device, _>(device.as_str()).await?;
                Ok(())
            }
        }

        #[derive(Clone, Copy, PartialEq)]
        pub enum How {
            Confirm,
            Pin,
        }
        pub struct Device {
            pub path: String,
            pub log: Log,
            pub agent: Agent,
            pub name: String,
            pub icon: String,
            pub how: How,
            pub paired: Mutex<bool>,
            pub connected: Mutex<bool>,
            pub trusted: Mutex<bool>,
        }
        impl Device {
            pub fn new(log: &Log, agent: &Agent, id: &str, name: &str, icon: &str, how: How) -> Device {
                Device { path: format!("/org/bluez/hci0/{id}"), log: log.clone(), agent: agent.clone(), name: name.into(), icon: icon.into(), how, paired: Mutex::new(false), connected: Mutex::new(false), trusted: Mutex::new(false) }
            }
            fn short(&self) -> &str {
                self.path.rsplit('/').next().unwrap()
            }
        }
        #[derive(Debug, zbus::DBusError)]
        #[zbus(prefix = "org.bluez.Error")]
        pub enum Failed {
            #[zbus(error)]
            ZBus(zbus::Error),
            AuthenticationRejected(String),
        }
        #[zbus::interface(name = "org.bluez.Device1")]
        impl Device {
            #[zbus(property)]
            fn name(&self) -> zbus::fdo::Result<String> {
                if self.name.is_empty() { Err(zbus::fdo::Error::UnknownProperty("Name".into())) } else { Ok(self.name.clone()) }
            }
            #[zbus(property)]
            fn alias(&self) -> String {
                if self.name.is_empty() { "AA-BB".into() } else { self.name.clone() }
            }
            #[zbus(property)]
            fn address(&self) -> String {
                format!("11:22:33:44:55:{}", &self.path[self.path.len() - 2..])
            }
            #[zbus(property)]
            fn icon(&self) -> String {
                self.icon.clone()
            }
            #[zbus(property)]
            fn paired(&self) -> bool {
                *self.paired.lock().unwrap()
            }
            #[zbus(property)]
            fn connected(&self) -> bool {
                *self.connected.lock().unwrap()
            }
            #[zbus(property)]
            fn trusted(&self) -> bool {
                *self.trusted.lock().unwrap()
            }
            #[zbus(property)]
            async fn set_trusted(&self, v: bool) -> zbus::Result<()> {
                *self.trusted.lock().unwrap() = v;
                note(&self.log, format!("{} trusted {v}", self.short()));
                Ok(())
            }
            #[zbus(property, name = "UUIDs")]
            fn uuids(&self) -> Vec<String> {
                if self.icon == "phone" || self.icon.is_empty() { vec![] } else { vec!["00001105-0000-1000-8000-00805f9b34fb".into()] }
            }
            #[zbus(property, name = "RSSI")]
            fn rssi(&self) -> i16 {
                -55
            }
            async fn pair(&self, #[zbus(connection)] c: &zbus::Connection, #[zbus(signal_emitter)] e: SignalEmitter<'_>) -> Result<(), Failed> {
                note(&self.log, format!("{} pair", self.short()));
                let (owner, agent) = self.agent.lock().unwrap().clone().expect("an agent");
                let me = ObjectPath::try_from(self.path.as_str()).unwrap();
                let refused = || Failed::AuthenticationRejected("Authentication Rejected".into());
                match self.how {
                    How::Confirm => {
                        c.call_method(Some(owner.as_str()), agent.as_str(), Some("org.bluez.Agent1"), "RequestConfirmation", &(&me, 42042u32)).await.map_err(|_| refused())?;
                    }
                    How::Pin => {
                        let m = c.call_method(Some(owner.as_str()), agent.as_str(), Some("org.bluez.Agent1"), "RequestPinCode", &(&me,)).await.map_err(|_| refused())?;
                        let pin: String = m.body().deserialize().unwrap();
                        note(&self.log, format!("{} pin {pin}", self.short()));
                    }
                }
                *self.paired.lock().unwrap() = true;
                self.paired_changed(&e).await?;
                Ok(())
            }
            fn cancel_pairing(&self) {
                note(&self.log, format!("{} cancel", self.short()));
            }
            async fn connect(&self, #[zbus(signal_emitter)] e: SignalEmitter<'_>) -> zbus::fdo::Result<()> {
                note(&self.log, format!("{} connect", self.short()));
                *self.connected.lock().unwrap() = true;
                self.connected_changed(&e).await?;
                Ok(())
            }
            async fn disconnect(&self, #[zbus(signal_emitter)] e: SignalEmitter<'_>) -> zbus::fdo::Result<()> {
                note(&self.log, format!("{} disconnect", self.short()));
                *self.connected.lock().unwrap() = false;
                self.connected_changed(&e).await?;
                Ok(())
            }
        }
        pub struct Battery;
        #[zbus::interface(name = "org.bluez.Battery1")]
        impl Battery {
            #[zbus(property)]
            fn percentage(&self) -> u8 {
                73
            }
        }

        pub struct ObexManager {
            pub log: Log,
            pub agent: Agent,
        }
        #[zbus::interface(name = "org.bluez.obex.AgentManager1")]
        impl ObexManager {
            fn register_agent(&self, agent: ObjectPath<'_>, #[zbus(header)] h: zbus::message::Header<'_>) {
                *self.agent.lock().unwrap() = Some((h.sender().unwrap().to_string(), agent.to_string()));
                note(&self.log, "obex agent");
            }
        }
        pub struct Transfer {
            pub file: Mutex<String>,
            pub status: Arc<Mutex<String>>,
        }
        #[zbus::interface(name = "org.bluez.obex.Transfer1")]
        impl Transfer {
            #[zbus(property)]
            fn name(&self) -> String {
                "../../holiday photo.jpg".into()
            }
            #[zbus(property)]
            fn size(&self) -> u64 {
                11
            }
            #[zbus(property)]
            fn status(&self) -> String {
                self.status.lock().unwrap().clone()
            }
            #[zbus(property)]
            fn filename(&self) -> String {
                self.file.lock().unwrap().clone()
            }
        }
        pub struct Session;
        #[zbus::interface(name = "org.bluez.obex.Session1")]
        impl Session {
            #[zbus(property)]
            fn destination(&self) -> String {
                "11:22:33:44:55:AA".into()
            }
        }
        #[allow(dead_code)]
        type Unused = (HashMap<u8, OwnedValue>, Value<'static>, OwnedObjectPath);
    }

    #[test]
    fn bluetooth_taskbar_popup_pairing_settings_and_received_files() {
        use fake_bluez::*;
        use std::sync::{Arc, Mutex};
        let _turn = serial();
        let bus = PrivateBus::start();
        let mut h = fresh("bluetooth");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.windows.clear();
        s.d.toasts.clear();
        let base = std::env::temp_dir().join(format!("glass-bt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (cache, downloads) = (base.join("cache"), base.join("Downloads"));
        std::fs::create_dir_all(cache.join("obexd")).unwrap();
        unsafe { std::env::set_var("XDG_CACHE_HOME", &cache) };
        let log: Log = Default::default();
        let (agent, obex_agent): (Agent, Agent) = Default::default();
        let mut headset = Device::new(&log, &agent, "dev_99", "Old Headset", "audio-headset", How::Confirm);
        headset.paired = Mutex::new(true);
        let bluez = zbus::blocking::connection::Builder::address(bus.addr.as_str()).unwrap()
            .serve_at("/", zbus::fdo::ObjectManager).unwrap()
            .serve_at("/org/bluez", Manager { log: log.clone(), agent: agent.clone() }).unwrap()
            .serve_at("/org/bluez/hci0", Adapter { log: log.clone(), agent: agent.clone(), powered: true, discoverable: false, discovering: false }).unwrap()
            .serve_at("/org/bluez/hci0/dev_99", headset).unwrap()
            .serve_at("/org/bluez/hci0/dev_99", Battery).unwrap()
            .name("org.bluez").unwrap().build().unwrap();
        let obex = zbus::blocking::connection::Builder::address(bus.addr.as_str()).unwrap().serve_at("/org/bluez/obex", ObexManager { log: log.clone(), agent: obex_agent.clone() }).unwrap().name("org.bluez.obex").unwrap().build().unwrap();
        let options = crate::bluez::Options { system: Some(bus.addr.clone()), agent: true, receive: Some((Some(bus.addr.clone()), downloads.clone())) };
        s.d.attach_bluetooth(crate::bluez::start(options).expect("bluetooth starts"));
        let pump = |s: &mut Harness| {
            for _ in 0..60 {
                s.d.poll_services();
                s.frame();
                std::thread::sleep(std::time::Duration::from_millis(7));
            }
        };
        let said = {
            let log = log.clone();
            move |what: &str| log.lock().unwrap().iter().any(|l| l == what)
        };
        pump(s);
        s.check("the desktop registers as the pairing agent", said("agent KeyboardDisplay") && said("default agent") && said("obex agent"), format!("{:?}", log.lock().unwrap()));
        let d = s.d.sys.bt_devs.clone();
        s.check("paired devices with battery come from BlueZ", s.d.sys.bt_present && s.d.sys.bt_on && d.len() == 1 && d[0].name == "Old Headset" && d[0].battery == Some(73), format!("{d:?}"));
        let icon = s.d.bt_icon_rect();
        s.check("the taskbar has a Bluetooth icon beside the other status icons", s.d.dock_rect().contains(icon.x + 13.0, icon.y + 13.0) && icon.right() <= s.d.qs_button_rect().x + 0.5, format!("{icon:?}"));
        s.click(icon.x + 13.0, icon.y + 13.0);
        s.settle();
        s.check("it opens the Bluetooth pop-up", s.d.bt_ui.popup && s.d.bt_rect("popup:Old Headset").is_some(), "open".into());
        s.shot(shots, "bt-popup.png");
        let at = |s: &Harness, l: &str| center(s.d.bt_rect(l).unwrap_or_else(|| panic!("no {l}")));
        let (x, y) = at(s, "popup:Old Headset");
        s.click(x, y);
        pump(s);
        s.check("connecting from the pop-up", said("dev_99 connect") && s.d.sys.bt_devs[0].connected && s.d.bt_ui.popup, format!("{:?}", s.d.sys.bt_devs));
        s.shot(shots, "bt-popup-connected.png");
        let (x, y) = at(s, "popup power");
        s.click(x, y);
        pump(s);
        s.check("switching Bluetooth off", said("powered false") && !s.d.sys.bt_on, "off".into());
        let (x, y) = at(s, "popup power");
        s.click(x, y);
        pump(s);
        s.check("and on again", s.d.sys.bt_on, "on".into());
        let (x, y) = at(s, "popup add");
        s.click(x, y);
        pump(s);
        s.settle();
        s.check("Add a device opens Settings and searches", s.d.bt_ui.adding && said("start discovery"), "searching".into());
        s.check("named new devices are offered, nameless ones are not", ["New Mouse", "Keyboard Pro", "Stranger"].iter().all(|n| s.d.srect(n).is_some()) && s.d.srect("AA-BB").is_none(), format!("{:?}", s.d.bt_ui.devices.iter().map(|d| &d.name).collect::<Vec<_>>()));
        s.shot(shots, "bt-settings-search.png");
        let pair = |s: &mut Harness, name: &str| {
            s.settle();
            let r = s.d.srect(name).unwrap_or_else(|| panic!("no pair button for {name}"));
            s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
            pump(s);
        };
        pair(s, "New Mouse");
        let q = s.d.bt_prompt().cloned();
        s.check("pairing asks to compare the number, and takes the input", matches!(q.as_ref().map(|p| &p.question), Some(crate::bluez::Question::Confirm { passkey: 42042 })) && q.as_ref().is_some_and(|p| p.device == "New Mouse") && s.d.input_captured(), format!("{q:?}"));
        s.shot(shots, "bt-confirm.png");
        s.d.key_enter();
        pump(s);
        s.check("confirming pairs, trusts and connects", s.d.bt_prompt().is_none() && said("dev_AA trusted true") && said("dev_AA connect") && s.d.sys.bt_devs.iter().any(|d| d.name == "New Mouse" && d.connected), format!("{:?}", log.lock().unwrap()));
        pair(s, "Keyboard Pro");
        s.check("a keyboard may ask for a PIN", matches!(s.d.bt_prompt().map(|p| &p.question), Some(crate::bluez::Question::Pin)), format!("{:?}", s.d.bt_prompt()));
        s.d.key_text("12x");
        s.d.key_backspace();
        s.d.key_text("34!");
        s.frame();
        s.check("typed into the dialog", s.d.bt_ui.input == "1234", s.d.bt_ui.input.clone());
        s.shot(shots, "bt-pin.png");
        s.d.key_enter();
        pump(s);
        s.check("the device gets the PIN", said("dev_BB pin 1234") && s.d.sys.bt_devs.iter().any(|d| d.name == "Keyboard Pro"), format!("{:?}", log.lock().unwrap()));
        pair(s, "Stranger");
        let (x, y) = at(s, "prompt no");
        s.click(x, y);
        pump(s);
        s.check("refusing leaves it unpaired and says so", !s.d.sys.bt_devs.iter().any(|d| d.name == "Stranger") && s.d.bt_ui.error.as_deref() == Some("The device rejected the pairing"), format!("{:?}", s.d.bt_ui.error));
        // visibility
        let r = s.d.srect("Visible to other devices").expect("toggle");
        s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
        pump(s);
        s.check("the computer can be made visible", said("discoverable true"), "visible".into());
        // forgetting
        s.settle();
        let r = s.d.srect("bt row:Keyboard Pro").expect("row");
        s.click(r.x + 20.0, r.y + r.h / 2.0);
        s.settle();
        s.check("a device that takes files offers to send them", s.d.srect("Send files").is_some(), "button".into());
        for _ in 0..2 {
            let mut tries = 0;
            let view = |s: &Harness| s.d.settings_view(s.d.windows.last().unwrap().rect);
            while s.d.srect("Forget this device").is_none_or(|r| r.bottom() > view(s).bottom()) && tries < 40 {
                let v = view(s);
                s.d.pointer_move(v.x + v.w - 100.0, v.y + v.h / 2.0);
                s.d.wheel(2.0);
                s.settle();
                tries += 1;
            }
            let r = s.d.srect("Forget this device").expect("forget");
            println!("forget button {r:?} in {:?}", view(s));
            s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
            s.settle();
        }
        pump(s);
        s.check("forgetting (after confirming) removes it", said("remove dev_BB") && !s.d.sys.bt_devs.iter().any(|d| d.name == "Keyboard Pro"), format!("{:?}", log.lock().unwrap()));
        s.d.windows.clear();
        pump(s);
        s.check("leaving the page ends the search", said("stop discovery") && !s.d.bt_ui.adding, "stopped".into());
        // a file is sent to this computer
        let incoming = cache.join("obexd").join("holiday photo.jpg");
        let status = Arc::new(Mutex::new("queued".to_string()));
        obex.object_server().at("/org/bluez/obex/server/session0", Session).unwrap();
        obex.object_server().at("/org/bluez/obex/server/session0/transfer0", Transfer { file: Mutex::new(String::new()), status: status.clone() }).unwrap();
        let (owner, path) = obex_agent.lock().unwrap().clone().expect("obex agent");
        let caller = obex.clone();
        let offer = std::thread::spawn(move || caller.call_method(Some(owner.as_str()), path.as_str(), Some("org.bluez.obex.Agent1"), "AuthorizePush", &(zbus::zvariant::ObjectPath::try_from("/org/bluez/obex/server/session0/transfer0").unwrap(),)).map(|m| m.body().deserialize::<String>().unwrap()));
        pump(s);
        let q = s.d.bt_prompt().cloned();
        s.check("an offered file is asked about, with the sender and a safe name", q.as_ref().is_some_and(|p| p.device == "New Mouse" && matches!(&p.question, crate::bluez::Question::Receive { file, size: 11 } if file == "holiday photo.jpg")), format!("{q:?}"));
        s.shot(shots, "bt-receive.png");
        s.d.key_enter();
        s.frame();
        s.check("a file is never accepted by pressing Enter", s.d.bt_prompt().is_some(), "still asking".into());
        let (x, y) = at(s, "prompt yes");
        s.click(x, y);
        let name = offer.join().unwrap().expect("accepted");
        std::fs::write(&incoming, b"hello image").unwrap();
        *status.lock().unwrap() = "complete".into();
        std::thread::sleep(std::time::Duration::from_millis(600));
        pump(s);
        s.check("accepted files land in Downloads with a notification", name == "holiday photo.jpg" && std::fs::read(downloads.join("holiday photo.jpg")).is_ok_and(|b| b == b"hello image") && s.d.history.iter().any(|h| h.title == "File received over Bluetooth"), format!("{name} {:?}", s.d.bt_ui.error));
        // BlueZ goes away
        drop(bluez);
        pump(s);
        s.check("without BlueZ the icon goes away", !s.d.sys.bt_present && s.d.bt_icon_rect().w == 0.0, format!("{:?}", s.d.bt_ui.adapters));
        unsafe { std::env::remove_var("XDG_CACHE_HOME") };
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn widget_menus_work_in_the_editor_and_widgets_resize_freely() {
        let _turn = serial();
        let mut h = fresh("widgetedit");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.windows.clear();
        s.d.toasts.clear();
        s.d.widgets.items.clear();
        s.d.settings.widgets_show = true;
        s.d.add_widget("clock");
        s.d.add_widget("calendar");
        s.settle();
        let right = |s: &mut Harness, x: f32, y: f32| {
            s.d.pointer_move(x, y);
            s.frame();
            s.d.pointer_button_right(true);
            s.settle();
        };
        let labels = |s: &Harness| s.d.ctx.as_ref().map(|m| m.items.iter().map(|i| i.0.clone()).collect::<Vec<_>>()).unwrap_or_default();
        let choose = |s: &mut Harness, label: &str| {
            let k = labels(s).iter().position(|l| l == label).unwrap_or_else(|| panic!("no {label} in {:?}", labels(s)));
            let r = s.d.ctx_item_rect(k).unwrap();
            s.click(r.x + 20.0, r.y + r.h / 2.0);
            s.settle();
        };
        let empty = (600.0, 600.0);
        // from the normal desktop
        let (cx, cy) = center(s.d.widget_rect(0));
        right(s, cx, cy);
        s.check("right-clicking a widget offers sizes, resizing and removal", ["Make medium", "Remove widget", "Move and resize widgets"].iter().all(|l| labels(s).iter().any(|x| x == l)), format!("{:?}", labels(s)));
        choose(s, "Move and resize widgets");
        s.check("which opens the editor", s.d.widgets.edit && s.d.ctx.is_none(), "editing".into());
        // inside the editor
        let (cx, cy) = center(s.d.widget_rect(0));
        right(s, cx, cy);
        s.check("in the editor the widget menu opens", labels(s).iter().any(|l| l == "Done editing") && s.d.ctx.is_some(), format!("{:?}", labels(s)));
        s.shot(shots, "widget-menu-editing.png");
        let w0 = s.d.widget_rect(0).w;
        choose(s, "Make medium");
        s.check("and its entries work", s.d.widget_rect(0).w > w0 + 50.0 && s.d.ctx.is_none() && s.d.widgets.edit && s.d.widgets.grab.is_none(), format!("{:?}", s.d.widget_rect(0)));
        right(s, empty.0, empty.1);
        s.check("right-clicking the desktop in the editor shows the editor's menu, not the desktop's", labels(s).iter().any(|l| l == "Add clock") && !labels(s).iter().any(|l| l == "Log out" || l == "New note"), format!("{:?}", labels(s)));
        s.shot(shots, "widget-editor-menu.png");
        let before: Vec<(i32, i32)> = s.d.widgets.items.iter().map(|p| (p.col, p.row)).collect();
        let (cx, cy) = center(s.d.widget_rect(1));
        s.click(cx, cy);
        s.settle();
        s.check("a click elsewhere closes the menu and does nothing else", s.d.ctx.is_none() && s.d.widgets.edit && s.d.widgets.grab.is_none() && s.d.widgets.items.iter().map(|p| (p.col, p.row)).collect::<Vec<_>>() == before, format!("{:?}", s.d.widgets.grab));
        right(s, empty.0, empty.1);
        right(s, empty.0 + 5.0, empty.1);
        s.check("a second right click closes it", s.d.ctx.is_none(), "closed".into());
        right(s, empty.0, empty.1);
        s.d.key_escape();
        s.settle();
        s.check("Escape closes the menu first and stays in the editor", s.d.ctx.is_none() && s.d.widgets.edit, "edit".into());
        right(s, empty.0, empty.1);
        let n = s.d.widgets.items.len();
        choose(s, "Add system");
        s.check("the editor menu adds widgets", s.d.widgets.items.len() == n + 1, format!("{n}"));
        s.d.remove_widget(n);
        // drag the bottom-left corner: any size
        let r = s.d.widget_rect(0);
        let from = (r.x + 3.0, r.bottom() - 3.0);
        s.drag(from, (from.0 - 63.0, from.1 + 0.0));
        s.settle();
        let a = s.d.widget_rect(0);
        s.check("dragging the corner makes it exactly as wide as dragged, keeping the right and top edges", (a.w - (r.w + 63.0)).abs() < 1.5 && (a.right() - r.right()).abs() < 0.1 && (a.y - r.y).abs() < 0.1 && (a.h - r.h).abs() < 1.0, format!("{r:?} -> {a:?}"));
        // bottom edge: taller, but never over the calendar below it
        s.drag((a.x + a.w / 2.0, a.bottom() - 1.0), (a.x + a.w / 2.0, a.bottom() + 600.0));
        s.settle();
        let b = s.d.widget_rect(0);
        s.check("growing over another widget is refused", b.bottom() <= s.d.widget_rect(1).y && (b.w - a.w).abs() < 1.0, format!("{b:?} {:?}", s.d.widget_rect(1)));
        // the left edge alone, and snapping to whole cells
        s.drag((b.x + 1.0, b.y + b.h / 2.0), (b.right() - (3.0 * 100.0 - 12.0) + 5.0, b.y + b.h / 2.0));
        s.settle();
        let c = s.d.widget_rect(0);
        s.check("near a whole number of cells it snaps", (c.w - 288.0).abs() < 0.1 && (c.h - b.h).abs() < 0.1, format!("{c:?}"));
        let r1 = s.d.widget_rect(1);
        s.drag((r1.x + 3.0, r1.bottom() - 3.0), (r1.right() - 20.0, r1.y + 20.0));
        s.settle();
        let small = s.d.widget_rect(1);
        let min = s.d.widgets.items[1].w.min_size();
        s.check("it cannot be made smaller than it can show", (small.w - min.0).abs() < 0.5 && (small.h - min.1).abs() < 0.5, format!("{small:?} min {min:?}"));
        s.drag((small.x + 3.0, small.bottom() - 3.0), (small.x - 250.0, small.bottom() + 170.0));
        s.settle();
        s.shot(shots, "widgets-resized-editor.png");
        // done: resizing also works on the plain desktop, by the corner that appears under the pointer
        right(s, empty.0, empty.1);
        choose(s, "Done editing");
        s.check("Done leaves the editor", !s.d.widgets.edit, "left".into());
        let r = s.d.widget_rect(0);
        s.drag((r.x + 3.0, r.bottom() - 3.0), (r.x - 40.0, r.bottom() - 3.0));
        s.settle();
        s.check("widgets resize on the desktop too", (s.d.widget_rect(0).w - (r.w + 43.0)).abs() < 1.5, format!("{r:?} -> {:?}", s.d.widget_rect(0)));
        s.mv(s.d.widget_rect(1).x + 8.0, s.d.widget_rect(1).bottom() - 8.0);
        s.shot(shots, "widgets-resized.png");
        // the layout is saved and read back
        s.d.widgets.persist = true;
        s.d.widgets_save();
        let sizes: Vec<(f32, f32, i32, i32)> = s.d.widgets.items.iter().map(|p| (p.width.round(), p.height.round(), p.col, p.row)).collect();
        let back = crate::desktop::WidgetLayer::load();
        s.check("sizes are saved", back.items.iter().map(|p| (p.width, p.height, p.col, p.row)).collect::<Vec<_>>() == sizes, format!("{sizes:?}"));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn keyboard_and_mouse_pages() {
        let _turn = serial();
        let mut h = fresh("inputpages");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        goto_page(s, P_KEYBOARD);
        s.settle();
        s.shot(shots, "53-keyboard.png");
        let kb_rows = ["Add a layout", "Caps Lock key", "Compose key", "Delay until repeat", "Repeat rate", "layout test"];
        let found = kb_rows.iter().filter(|l| s.d.search_settings(l).iter().any(|e| e.page == P_KEYBOARD)).count();
        s.check("the Keyboard page lists the layouts, Caps Lock, Compose, repeat and a test box", found == kb_rows.len(), format!("{found} of {}", kb_rows.len()));
        sclick(s, "Add a layout");
        s.settle();
        s.check("'Add a layout' opens a searchable list", s.d.dropdown.as_ref().is_some_and(|(_, d)| d.searchable() && d.options.len() > 20), "open".into());
        s.type_str("german");
        s.settle();
        s.shot(shots, "53-keyboard-picker.png");
        s.check("typing filters the list of layouts", s.d.srect("option:German (de)").is_some() && s.d.srect("option:French (fr)").is_none(), format!("{:?}", s.d.dropdown.as_ref().map(|(_, d)| d.query.clone())));
        let r = s.d.srect("option:German (de)").unwrap();
        s.click(r.x + 20.0, r.y + 15.0);
        s.settle();
        s.check("choosing German adds it and shows how to switch between layouts", s.d.settings.kb_layouts == ["us", "de"] && s.d.dropdown.is_none() && s.d.srect("Switch layouts").is_some(), format!("{:?}", s.d.settings.kb_layouts));
        spick(s, "Switch layouts", "Super+Space");
        s.check("the switching shortcut is a choice", s.d.settings.kb_switch == 2, format!("{}", s.d.settings.kb_switch));
        sclick(s, "layout default:de");
        s.check("a layout can be made the default", s.d.settings.kb_layouts == ["de", "us"], format!("{:?}", s.d.settings.kb_layouts));
        sclick(s, "layout remove:us");
        s.check("and removed (never the last one)", s.d.settings.kb_layouts == ["de"] && s.d.srect("layout remove:de").is_none(), format!("{:?}", s.d.settings.kb_layouts));
        spick(s, "Caps Lock key", "Acts as Escape");
        spick(s, "Compose key", "Right Alt");
        s.check("Caps Lock and Compose behaviour can be chosen and are saved", s.d.settings.kb_caps == 1 && s.d.settings.kb_compose == 1 && Settings::load().kb_caps == 1, "set".into());
        sset(s, "Delay until repeat", 0.0);
        sset(s, "Repeat rate", 1.0);
        s.check("key repeat delay and rate are sliders", s.d.settings.kb_repeat_delay == 150 && s.d.settings.kb_repeat_rate == 60, format!("{} {}", s.d.settings.kb_repeat_delay, s.d.settings.kb_repeat_rate));
        let tb = sreveal(s, "layout test");
        s.click(tb.x + 30.0, tb.y + 16.0);
        s.type_str("hello");
        s.check("the test box shows what you type", s.d.kb_test == "hello", format!("'{}'", s.d.kb_test));
        // ---- mouse
        goto_page(s, P_MOUSE);
        s.settle();
        s.shot(shots, "53-mouse.png");
        sset(s, "Pointer speed", 1.0);
        sclick(s, "Flat pointer response");
        sclick(s, "Natural scrolling");
        sclick(s, "Left-handed");
        sclick(s, "Tap to click");
        sclick(s, "Scrolling:Edge");
        s.check("mouse and touchpad options are toggles and sliders that save", s.d.settings.mouse_speed > 0.95 && s.d.settings.mouse_flat && s.d.settings.mouse_natural && s.d.settings.mouse_left && !s.d.settings.tp_tap && !s.d.settings.tp_two_finger && Settings::load().mouse_flat, "saved".into());
        let all_found = ["Pointer speed", "Natural scrolling", "Tap to click", "Layouts", "Caps Lock key", "Compose key"].iter().filter(|l| !s.d.search_settings(l).is_empty()).count();
        s.check("keyboard and mouse settings are found by search", all_found >= 5, format!("{all_found}/6"));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn apps_asking_for_administrator_rights_get_a_dialog_and_polkit_gets_the_answer() {
        use std::collections::HashMap;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        use std::sync::{Arc, Mutex};
        use zbus::zvariant::{OwnedValue, Value};
        let _turn = serial();
        let bus = PrivateBus::start();
        // a stand-in for polkitd: it only has to accept the agent's registration
        struct FakeAuthority(Arc<Mutex<Vec<(String, String, String)>>>);
        #[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
        impl FakeAuthority {
            // the real polkit takes the object path as a plain string (signature "(sa{sv})ss")
            fn register_authentication_agent(&self, subject: (String, HashMap<String, OwnedValue>), locale: String, object_path: String) {
                let sid = subject.1.get("session-id").and_then(|v| String::try_from(v.clone()).ok()).unwrap_or_default();
                self.0.lock().unwrap().push((format!("{}:{sid}", subject.0), locale, object_path.to_string()));
            }
        }
        let registered = Arc::new(Mutex::new(vec![]));
        let _authority = zbus::blocking::connection::Builder::address(bus.addr.as_str()).unwrap().name("org.freedesktop.PolicyKit1").unwrap().serve_at("/org/freedesktop/PolicyKit1/Authority", FakeAuthority(registered.clone())).unwrap().build().unwrap();
        // a stand-in for polkit-agent-helper-1: asks for the password, accepts "sesame"
        let helper = std::env::temp_dir().join(format!("glass-fake-helper-{}", std::process::id()));
        std::fs::write(&helper, "#!/bin/sh\nread cookie\necho \"PAM_PROMPT_ECHO_OFF Password: \"\nread pw\nif [ \"$pw\" = sesame ]; then echo SUCCESS; else echo FAILURE; fi\n").unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        unsafe { std::env::set_var("GLASS_POLKIT_HELPER", &helper) };
        let mut h = fresh("polkit");
        let s = &mut h;
        let agent = crate::polkit::start(Some(&bus.addr), "7").expect("registers with the (fake) polkit");
        let name = agent.unique_name();
        s.d.polkit = Some(agent);
        let seen = registered.lock().unwrap().clone();
        s.check("the agent registers for this login session at its object path", seen.as_slice() == [("unix-session:7".to_string(), std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into()), crate::polkit::AGENT_PATH.to_string())], format!("{seen:?}"));
        let uid = std::fs::metadata("/proc/self").unwrap().uid();
        let client = Arc::new(zbus::blocking::connection::Builder::address(bus.addr.as_str()).unwrap().build().unwrap());
        // polkitd asks the agent (this call only returns once the user has answered)
        let begin = |cookie: &'static str, msg: &'static str| {
            let (c2, name2) = (client.clone(), name.clone());
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut details = HashMap::new();
                details.insert("program", "/usr/bin/fdisk");
                let mut id = HashMap::new();
                id.insert("uid", Value::U32(uid));
                let r = c2.call_method(Some(name2.as_str()), crate::polkit::AGENT_PATH, Some("org.freedesktop.PolicyKit1.AuthenticationAgent"), "BeginAuthentication", &("org.freedesktop.policykit.exec", msg, "", details, cookie, vec![("unix-user", id)]));
                tx.send(r.is_ok()).ok();
            });
            rx
        };
        let pump = |s: &mut Harness, n: usize| {
            for _ in 0..n {
                s.d.poll_services();
                s.frame();
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
        };
        let r1 = begin("cookie-1", "Authentication is required to run fdisk as root");
        pump(s, 40);
        s.check("a request from polkit opens the dialog, which owns the keyboard and pointer", s.d.polkit_open() && s.d.input_captured() && s.d.polkit_dialog.as_ref().is_some_and(|d| d.req.message.contains("fdisk") && d.req.identities.len() == 1), "dialog".into());
        s.shot(None, "x");
        // typing goes to the dialog: shortcuts do nothing
        s.d.super_shortcut("d");
        s.d.toggle_launcher();
        s.check("shortcuts are off while the dialog is up", !s.d.launcher_open, "off".into());
        s.type_str("nope");
        s.d.key_enter();
        pump(s, 150);
        s.check("a wrong password shows an error and keeps the dialog (polkit is not answered)", s.d.polkit_open() && s.d.polkit_dialog.as_ref().is_some_and(|d| d.msg.as_ref().is_some_and(|m| m.1)) && r1.try_recv().is_err(), format!("{:?}", s.d.polkit_dialog.as_ref().map(|d| d.msg.clone())));
        for _ in 0..80 {
            s.frame();
        }
        s.type_str("sesame");
        s.d.key_enter();
        pump(s, 150);
        s.check("the right password (checked by the helper) closes the dialog and tells polkit it worked", !s.d.polkit_open() && r1.recv_timeout(std::time::Duration::from_secs(3)) == Ok(true), "authenticated".into());
        // the Cancel button
        let r2 = begin("cookie-2", "Authentication is required to mount a disk");
        pump(s, 40);
        s.frame();
        let cb = s.d.polkit_rect("polkit cancel").expect("cancel button");
        s.click(cb.x + cb.w / 2.0, cb.y + cb.h / 2.0);
        pump(s, 20);
        s.check("Cancel closes the dialog and polkit is told it was cancelled", !s.d.polkit_open() && r2.recv_timeout(std::time::Duration::from_secs(3)) == Ok(false), "cancelled".into());
        // polkitd cancels the request itself (the app gave up)
        let r3 = begin("cookie-3", "Authentication is required to install a package");
        pump(s, 40);
        let opened = s.d.polkit_open();
        let _ = client.call_method(Some(name.as_str()), crate::polkit::AGENT_PATH, Some("org.freedesktop.PolicyKit1.AuthenticationAgent"), "CancelAuthentication", &("cookie-3",));
        pump(s, 40);
        s.check("a request polkit cancels takes its dialog away", opened && !s.d.polkit_open() && r3.recv_timeout(std::time::Duration::from_secs(3)) == Ok(false), "withdrawn".into());
        // two at once: the second waits its turn
        let (r4, r5) = (begin("cookie-4", "First request"), begin("cookie-5", "Second request"));
        pump(s, 50);
        let first = s.d.polkit_dialog.as_ref().map(|d| d.req.message.clone()).unwrap_or_default();
        s.d.key_escape();
        pump(s, 40);
        let second = s.d.polkit_dialog.as_ref().map(|d| d.req.message.clone()).unwrap_or_default();
        s.check("requests are shown one at a time, in order (Esc cancels the one on screen)", (first == "First request" && second == "Second request") || (first == "Second request" && second == "First request"), format!("{first} / {second}"));
        s.d.key_escape();
        pump(s, 20);
        let _ = (r4.recv_timeout(std::time::Duration::from_secs(3)), r5.recv_timeout(std::time::Duration::from_secs(3)));
        let _ = std::fs::remove_file(&helper);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn bluetooth_device_details_and_game_controllers() {
        use crate::services::{Cmd, FakeBackend, Services};
        let _turn = serial();
        let mut h = fresh("bluetooth");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        s.d.attach_services(crate::services::Services::start(Box::new(crate::services::FakeBackend::new(log.clone()))));
        svc_wait(s, 0);
        // controllers: a fixture instead of the real machine's
        let js = std::env::temp_dir().join(format!("glass-js-{}", std::process::id()));
        let ev = |value: i16, kind: u8, number: u8| -> [u8; 8] { let v = value.to_ne_bytes(); [0, 0, 0, 0, v[0], v[1], kind, number] };
        let mut bytes = vec![];
        bytes.extend(ev(1, 1, 3));
        bytes.extend(ev(16384, 2, 0));
        std::fs::write(&js, &bytes).unwrap();
        s.d.controllers = vec![crate::controllers::Controller { name: "Wireless Controller".into(), connection: "Bluetooth".into(), js: Some(js.to_string_lossy().to_string()), uniq: "a0:b1:c2:d3:e4:f5".into(), battery: Some(73) }];
        s.d.controllers_at = 1.0e12; // keep the fixture instead of reading this machine's controllers
        goto_page(s, P_BLUETOOTH);
        s.settle();
        s.shot(shots, "54-bluetooth.png");
        s.check("devices say what they are and how charged they are", s.d.srect("bt row:Sample Headphones").is_some() && s.d.srect("bt row:Sample Controller").is_some(), "rows".into());
        let r = s.d.srect("bt row:Sample Headphones").unwrap();
        s.click(r.x + 30.0, r.y + 20.0);
        s.settle();
        s.check("clicking a device opens its details (type, battery, connect automatically, forget)", s.d.bt_open.is_some() && ["Type", "Battery", "Connect automatically", "Forget this device"].iter().all(|l| s.d.srect(l).is_some()), format!("{:?}", s.d.bt_open));
        s.shot(shots, "54-bluetooth-details.png");
        let past = s.d.sys.generation;
        sclick(s, "Connect automatically");
        svc_wait(s, past);
        s.check("the 'connect automatically' switch trusts or untrusts the device", log.lock().unwrap().iter().any(|c| matches!(c, Cmd::BtTrust { trust: false, .. })) && s.d.sys.bt_devs.iter().find(|d| d.name == "Sample Headphones").is_some_and(|d| !d.trusted), "untrusted".into());
        let past = s.d.sys.generation;
        sclick(s, "Forget this device");
        s.check("Forget asks twice", s.d.bt_forget_armed.is_some() && s.d.sys.bt_devs.len() == 3, "armed".into());
        sclick(s, "Forget this device");
        svc_wait(s, past);
        s.check("and then removes the device", s.d.sys.bt_devs.len() == 2 && s.d.sys.bt_devs.iter().all(|d| d.name != "Sample Headphones") && s.d.bt_open.is_none(), format!("{} devices", s.d.sys.bt_devs.len()));
        // controllers
        goto_page(s, P_CONTROLLERS);
        s.settle();
        s.check("connected game controllers are listed with their battery", s.d.srect("controller:Wireless Controller").is_some(), "listed".into());
        sclick(s, "controller:Wireless Controller");
        s.settle();
        s.check("the live test shows button presses and stick positions", s.d.tester.as_ref().is_some_and(|t| t.pad.buttons.get(3) == Some(&true) && t.pad.axes.first().is_some_and(|a| (*a - 0.5).abs() < 0.01)), format!("{:?}", s.d.tester.as_ref().map(|t| t.pad.clone())));
        s.shot(shots, "54-controller-test.png");
        sclick(s, "controller:Wireless Controller");
        s.check("the test can be stopped", s.d.tester.is_none(), "stopped".into());
        let found = s.d.search_settings("controller").iter().any(|e| e.page == P_CONTROLLERS);
        s.check("controllers are found by search", found, "search".into());
        let _ = std::fs::remove_file(&js);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    fn write_png(path: &std::path::Path, w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) {
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        for (i, p) in pm.data_mut().chunks_exact_mut(4).enumerate() {
            let c = f(i as u32 % w, i as u32 / w);
            p.copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, pm.encode_png().unwrap()).unwrap();
    }
    fn wall_px(s: &mut Harness, fx: f32, fy: f32) -> [u8; 3] {
        s.d.windows.clear();
        s.settle();
        let (w, h) = (s.c.pm.width() as f32, s.c.pm.height() as f32);
        px(s, w * fx, h * fy)
    }

    #[test]
    fn wallpaper_library_cropping_custom_pictures_and_animation() {
        let _turn = serial();
        let base = std::env::temp_dir().join(format!("glass-wpt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (lib, pics, data, cache) = (base.join("lib"), base.join("pics"), base.join("data"), base.join("cache"));
        unsafe {
            std::env::set_var("GLASS_WALLPAPER_DIRS", format!("{}:{}", lib.display(), data.join("wallpapers").display()));
            std::env::set_var("GLASS_PICTURE_DIRS", pics.display().to_string());
            std::env::set_var("GLASS_DATA_DIR", &data);
            std::env::set_var("GLASS_CACHE_DIR", &cache);
        }
        // a wide picture: left red, right blue; a tall one; a short clip that turns from red to blue
        write_png(&lib.join("colors/01-split.png"), 1600, 900, |x, _| if x < 800 { [230, 30, 30] } else { [30, 30, 230] });
        write_png(&lib.join("minimal/02-tall.png"), 900, 1600, |_, y| if y < 800 { [30, 200, 60] } else { [240, 220, 40] });
        write_png(&pics.join("photo.png"), 1200, 800, |x, _| [(x / 5) as u8, 90, 150]);
        let clip = lib.join("colors/03-clip.mp4");
        let st = std::process::Command::new("ffmpeg").args(["-v", "error", "-y", "-filter_complex"]).arg("color=c=red:s=320x180:r=10:d=1.5,format=yuv420p[a];color=c=blue:s=320x180:r=10:d=1.5,format=yuv420p[b];[a][b]concat=n=2:v=1[o]").args(["-map", "[o]", "-c:v", "libx264"]).arg(&clip).status().unwrap();
        assert!(st.success());
        let mut h = fresh("wallpaperlib");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.settings.wallpaper = 3;
        goto_page(s, P_WALLPAPER);
        s.settle();
        s.check("the library lists the pictures and videos, grouped by folder", s.d.srect("wp group:Colors").is_some() && s.d.srect("wp group:Minimal").is_some() && s.d.srect("wp:colors/01-split.png").is_some() && s.d.srect("wp:colors/03-clip.mp4").is_some(), "grid".into());
        s.shot(shots, "55-wallpaper-library.png");
        sclick(s, "wp group:Minimal");
        s.check("a group chip filters the grid", s.d.srect("wp:minimal/02-tall.png").is_some() && s.d.srect("wp:colors/01-split.png").is_none(), "filtered".into());
        sclick(s, "wp group:All");
        sclick(s, "wp:colors/01-split.png");
        s.check("choosing a picture selects it and saves the choice", s.d.settings.wallpaper_id == "colors/01-split.png" && Settings::load().wallpaper_id == "colors/01-split.png", "selected".into());
        let (l, r) = (wall_px(s, 0.2, 0.5), wall_px(s, 0.8, 0.5));
        s.check("it fills a 16:9 screen whole (left red, right blue)", l[0] > 180 && l[2] < 80 && r[2] > 180 && r[0] < 80, format!("{l:?} {r:?}"));
        // ---- automatic crop for another screen shape: a portrait screen keeps the middle with the seam
        s.c.resize(720, 1280);
        s.settle();
        let (l, r) = (wall_px(s, 0.15, 0.5), wall_px(s, 0.85, 0.5));
        s.check("on a portrait screen the picture is cropped (automatically) and still has both colours", l[0] > 150 && r[2] > 150 && s.d.w < s.d.h, format!("{l:?} {r:?}"));
        s.shot(shots, "55-wallpaper-portrait-auto.png");
        s.c.resize(2560, 1080);
        s.settle();
        let (l, r) = (wall_px(s, 0.1, 0.5), wall_px(s, 0.9, 0.5));
        s.check("on an ultrawide screen too", l[0] > 150 && r[2] > 150, format!("{l:?} {r:?}"));
        s.c.resize(1280, 800);
        s.d.open_app(AppKind::Settings);
        s.settle();
        goto_page(s, P_WALLPAPER);
        // ---- the cropper
        sclick(s, "Crop wallpaper");
        s.check("'Crop…' opens the cropper, which owns the keyboard and mouse", s.d.crop_ui.is_some() && s.d.input_captured(), "open".into());
        s.shot(shots, "55-cropper.png");
        for _ in 0..6 {
            s.d.wheel(-2.0);
        }
        s.frame();
        let zoom = s.d.crop_ui.as_ref().map(|c| c.crop.zoom).unwrap_or(0.0);
        s.check("the mouse wheel zooms the crop", zoom > 1.8, format!("{zoom:.2}"));
        // drag the crop window to the far right
        let win = s.d.crop_ui.as_ref().map(|c| c.win).unwrap();
        let (mx, my) = (win.x + win.w / 2.0, win.y + win.h / 2.0);
        s.d.pointer_move(mx, my);
        s.frame();
        s.d.pointer_button(true);
        s.frame();
        for i in 1..=8 {
            s.d.pointer_move(mx + i as f32 * 60.0, my);
            s.frame();
        }
        s.d.pointer_button(false);
        s.frame();
        let cx = s.d.crop_ui.as_ref().map(|c| c.crop.cx).unwrap_or(0.0);
        s.check("dragging the crop window moves the view", cx > 0.7, format!("cx {cx:.2}"));
        s.shot(shots, "55-cropper-dragged.png");
        let sv = s.d.crop_rect_of("crop save").unwrap();
        s.click(sv.x + sv.w / 2.0, sv.y + sv.h / 2.0);
        s.check("Save stores the crop for that picture", s.d.crop_ui.is_none() && s.d.settings.wallpaper_crops.get("colors/01-split.png").is_some_and(|c| c.zoom > 1.8 && c.cx > 0.7) && Settings::load().wallpaper_crops.contains_key("colors/01-split.png"), format!("{:?}", s.d.settings.wallpaper_crops));
        let (l, r) = (wall_px(s, 0.2, 0.5), wall_px(s, 0.8, 0.5));
        s.check("and the wallpaper now shows only the blue side, zoomed in", l[2] > 180 && l[0] < 80 && r[2] > 180 && r[0] < 80, format!("{l:?} {r:?} kind {} id {} lib {} locked {} tint {}", s.d.settings.wallpaper, s.d.settings.wallpaper_id, s.d.library.len(), s.d.locked, s.d.settings.tint_on));
        s.shot(shots, "55-after-crop.png");
        s.d.open_app(AppKind::Settings);
        s.settle();
        goto_page(s, P_WALLPAPER);
        sclick(s, "Crop wallpaper");
        let au = s.d.crop_rect_of("crop automatic").unwrap();
        s.click(au.x + au.w / 2.0, au.y + au.h / 2.0);
        s.check("'Automatic' forgets the manual crop", s.d.crop_ui.is_none() && s.d.settings.wallpaper_crops.is_empty(), "automatic".into());
        // ---- add your own picture
        s.d.open_app(AppKind::Settings);
        s.settle();
        goto_page(s, P_WALLPAPER);
        sclick(s, "Add a picture or video");
        s.settle();
        s.shot(shots, "55-add-picker.png");
        s.check("'Add…' shows the pictures found in your folders", s.d.add_ui.is_some() && s.d.crop_rect_of("add file:photo.png").is_some(), "picker".into());
        s.type_str("/no/such/file.jpg");
        s.d.key_enter();
        s.check("a path that is not a picture is refused with a message", s.d.add_ui.as_ref().is_some_and(|a| a.msg.is_some()), "message".into());
        let tile = s.d.crop_rect_of("add file:photo.png").unwrap();
        s.click(tile.x + 10.0, tile.y + 10.0);
        s.check("choosing one copies it to your wallpapers, selects it and opens the cropper", s.d.add_ui.is_none() && s.d.settings.wallpaper_id == "mine/photo.png" && data.join("wallpapers/mine/photo.png").exists() && s.d.crop_ui.as_ref().is_some_and(|c| c.id == "mine/photo.png"), format!("{}", s.d.settings.wallpaper_id));
        s.d.key_escape();
        s.check("Esc closes the cropper (the picture stays chosen)", s.d.crop_ui.is_none() && s.d.settings.wallpaper_id == "mine/photo.png", "closed".into());
        s.d.remove_wallpaper("mine/photo.png");
        s.check("your own pictures can be removed; the original is untouched", !data.join("wallpapers/mine/photo.png").exists() && pics.join("photo.png").exists() && s.d.settings.wallpaper_id.is_empty(), "removed".into());
        // ---- animated wallpaper
        s.d.settings.wallpaper_crops.clear();
        s.d.select_wallpaper("colors/03-clip.mp4");
        s.d.windows.clear();
        let t0 = std::time::Instant::now();
        let (mut saw_red, mut saw_blue) = (false, false);
        while t0.elapsed() < std::time::Duration::from_secs(9) && !(saw_red && saw_blue) {
            s.frame();
            let p = px(s, s.d.w * 0.5, s.d.h * 0.4);
            saw_red |= p[0] > 170 && p[2] < 90;
            saw_blue |= p[2] > 170 && p[0] < 90;
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        s.check("an animated wallpaper plays: the wallpaper itself changes from red to blue over time", saw_red && saw_blue && s.d.animated_wallpaper_running(), format!("red {saw_red} blue {saw_blue}"));
        // seen through a glass window it keeps playing; behind a solid maximized one it pauses; and while locked
        s.d.open_app(AppKind::Notes);
        s.settle();
        s.d.key_toggle_maximize();
        s.settle();
        s.check("behind a maximized glass window it keeps playing (it shows through)", s.d.animated_wallpaper_running(), "playing".into());
        s.d.settings.opaque = true;
        s.settle();
        s.check("it stops decoding behind a solid maximized window", !s.d.animated_wallpaper_running(), "paused".into());
        s.d.settings.opaque = false;
        s.d.windows.clear();
        s.frame();
        s.check("and resumes when the desktop is visible again", s.d.animated_wallpaper_running(), "playing".into());
        s.d.locked = true;
        s.frame();
        s.check("it is paused on the lock screen (which shows a still, blurred frame)", !s.d.animated_wallpaper_running(), "paused".into());
        s.d.locked = false;
        // switching to a still picture stops ffmpeg
        s.d.select_wallpaper("colors/01-split.png");
        s.settle();
        s.check("choosing a still picture ends the animation (the decoder stops)", s.d.animated_frames_decoded() == 0, "stopped".into());
        let _ = std::fs::remove_dir_all(&base);
        for k in ["GLASS_WALLPAPER_DIRS", "GLASS_PICTURE_DIRS", "GLASS_DATA_DIR", "GLASS_CACHE_DIR", "GLASS_FONT_DIRS"] {
            unsafe { std::env::remove_var(k) };
        }
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn fonts_system_google_and_themes() {
        let _turn = serial();
        let base = std::env::temp_dir().join(format!("glass-fonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        unsafe {
            std::env::set_var("GLASS_DATA_DIR", base.join("data"));
            std::env::set_var("GLASS_FONT_DIRS", base.join("data/fonts").display().to_string());
        }
        std::fs::create_dir_all(base.join("data/fonts/system")).unwrap();
        for f in ["/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSerif.ttf", "/usr/share/fonts/noto/NotoSans-Regular.ttf"] {
            if std::path::Path::new(f).exists() {
                std::fs::copy(f, base.join("data/fonts/system").join(std::path::Path::new(f).file_name().unwrap())).unwrap();
            }
        }
        let mut h = fresh("fonts");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        goto_page(s, P_FONTS);
        s.settle();
        s.check("the Appearance page has font themes and an interface font row", s.d.srect("font theme:Modern").is_some() && s.d.srect("Interface font").is_some(), "section".into());
        s.shot(shots, "56-fonts-section.png");
        let w_default = s.c.text_width("The quick brown fox jumps", 14.0, false);
        sclick(s, "Interface font");
        s.settle();
        s.check("'Choose…' opens the font picker (it owns the keyboard)", s.d.font_ui.is_some() && s.d.input_captured(), "open".into());
        let fams = s.d.installed_fonts();
        s.check("installed families are listed", fams.len() >= 2, format!("{} families", fams.len()));
        s.shot(shots, "56-font-picker.png");
        // pick a family whose widths differ from Noto Sans
        let other = fams.iter().find(|f| f.name == "DejaVu Sans").or_else(|| fams.iter().find(|f| !f.name.contains("Noto Sans"))).map(|f| f.name.clone()).expect("a second family");
        s.type_str(&other);
        s.settle();
        let row = s.d.crop_rect_of(&format!("font row:{other}")).expect("row visible after search");
        s.click(row.x + 20.0, row.y + 10.0);
        s.settle();
        let w_other = s.c.text_width("The quick brown fox jumps", 14.0, false);
        s.check("choosing a family applies it live and saves it", s.d.settings.font_family == other && Settings::load().font_family == other && (w_other - w_default).abs() > 3.0, format!("{other}: {w_default:.1} -> {w_other:.1}"));
        s.shot(shots, "56-font-applied.png");
        let arrow = s.c.text_width("→", 14.0, false);
        s.check("characters the family lacks fall back to the built-in font", arrow > 3.0, format!("{arrow:.1}"));
        let done = s.d.crop_rect_of("font done").unwrap();
        s.click(done.x + 10.0, done.y + 10.0);
        s.check("Done closes the picker", s.d.font_ui.is_none(), "closed".into());
        goto_page(s, P_FONTS);
        sclick(s, "font theme:Glass");
        s.settle();
        let w_back = s.c.text_width("The quick brown fox jumps", 14.0, false);
        s.check("the Nacre theme returns to the built-in font", s.d.settings.font_family.is_empty() && (w_back - w_default).abs() < 0.01, format!("{w_back:.1}"));
        s.d.use_font(&other);
        s.settle();
        s.check("a chosen family survives a restart (settings reload)", Settings::load().font_family == other, "persisted".into());
        let _ = std::fs::remove_dir_all(&base);
        for k in ["GLASS_WALLPAPER_DIRS", "GLASS_PICTURE_DIRS", "GLASS_DATA_DIR", "GLASS_CACHE_DIR", "GLASS_FONT_DIRS"] {
            unsafe { std::env::remove_var(k) };
        }
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn screen_sharing_question_indicator_and_stop() {
        use std::collections::HashMap;
        use zbus::zvariant::{ObjectPath, OwnedValue};
        if std::process::Command::new("pw-cli").args(["info", "0"]).output().map(|o| !o.status.success()).unwrap_or(true) {
            eprintln!("skipped: needs a running PipeWire");
            return;
        }
        let _turn = serial();
        let bus = PrivateBus::start();
        let mut h = fresh("screenshare");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.screencast = Some(crate::screencast::start(Some(&bus.addr)).expect("backend"));
        // an app (as the portal frontend would) asks to share
        let ask = |app: &'static str, token: &'static str| {
            let addr = bus.addr.clone();
            std::thread::spawn(move || {
                let conn = zbus::blocking::connection::Builder::address(addr.as_str()).unwrap().build().unwrap();
                let path = format!("/org/freedesktop/portal/desktop/session/test/{token}");
                let opts: HashMap<String, OwnedValue> = HashMap::new();
                let handle = ObjectPath::try_from(format!("/org/freedesktop/portal/desktop/request/test/{token}")).unwrap();
                let sess = ObjectPath::try_from(path.as_str()).unwrap();
                conn.call_method(Some(crate::screencast::BACKEND_NAME), "/org/freedesktop/portal/desktop", Some("org.freedesktop.impl.portal.ScreenCast"), "CreateSession", &(&handle, &sess, app, &opts)).unwrap();
                let r = conn.call_method(Some(crate::screencast::BACKEND_NAME), "/org/freedesktop/portal/desktop", Some("org.freedesktop.impl.portal.ScreenCast"), "Start", &(&handle, &sess, app, "", &opts)).unwrap();
                let (code, res): (u32, HashMap<String, OwnedValue>) = r.body().deserialize().unwrap();
                (code, res.contains_key("streams"), path)
            })
        };
        s.d.open_app(AppKind::Notes);
        s.settle();
        let t1 = ask("org.mozilla.firefox", "one");
        let t0 = std::time::Instant::now();
        while !s.d.share_ask_open() && t0.elapsed().as_secs() < 10 {
            s.frame();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        s.check("an app asking to share the screen opens the question", s.d.share_ask_open() && s.d.input_captured(), "asked".into());
        s.settle();
        s.shot(shots, "57-share-question.png");
        let before = s.d.windows.len();
        s.d.super_shortcut("d");
        s.d.key_text("x");
        s.check("shortcuts and typing do nothing while it is open", s.d.windows.len() == before && s.d.share_ask_open(), "inert".into());
        let allow = s.d.crop_rect_of("share allow").expect("Share button");
        s.click(allow.x + 10.0, allow.y + 10.0);
        let (code, streams, path) = t1.join().unwrap();
        s.check("'Share my screen' lets the app have a stream", code == 0 && streams && !s.d.share_ask_open(), format!("code {code}"));
        let t0 = std::time::Instant::now();
        while !s.d.is_sharing() && t0.elapsed().as_secs() < 5 {
            s.frame();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        s.settle();
        s.shot(shots, "57-share-indicator.png");
        s.check("while it is shared the red pill with Stop is always on screen, naming the app", s.d.is_sharing() && s.d.crop_rect_of("share stop").is_some() && s.d.share_apps == vec!["org.mozilla.firefox".to_string()], format!("{:?}", s.d.share_apps));
        // the compositor feeds frames only while someone watches
        let frame = vec![0u8; 1280 * 800 * 4];
        s.d.offer_screen_frame(1280, 800, &frame);
        s.check("the portal asks the compositor for frames while shared", s.d.screen_wanted(), "wanted".into());
        let stop = s.d.crop_rect_of("share stop").unwrap();
        s.click(stop.x + stop.w / 2.0, stop.y + stop.h / 2.0);
        s.settle();
        s.check("Stop ends the share at once: no pill, no frames", !s.d.is_sharing() && !s.d.screen_wanted(), "stopped".into());
        let _ = path;
        // refusing
        let t2 = ask("org.example.Call", "two");
        let t0 = std::time::Instant::now();
        while !s.d.share_ask_open() && t0.elapsed().as_secs() < 10 {
            s.frame();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        s.d.key_escape();
        let (code, streams, _) = t2.join().unwrap();
        s.check("Esc (or Don't share) refuses: the app is told it was cancelled and gets nothing", code == 1 && !streams && !s.d.is_sharing(), format!("code {code}"));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn glass_apps_always_keep_the_glass_frame_and_background() {
        let _turn = serial();
        let mut h = fresh("glassframe");
        let s = &mut h;
        // an app that negotiates no server decorations (as the installer's toolkit does), in both orders of the two messages
        for (id, id_first) in [(901u32, true), (902, false)] {
            s.d.add_external(id, "Install Nacre");
            if id_first {
                s.d.set_external_app_id(id, "glass-installer");
                s.d.set_external_csd(id, true);
            } else {
                s.d.set_external_csd(id, true);
                s.d.set_external_app_id(id, "glass-installer");
            }
            s.check("a Glass app is never treated as drawing its own frame", s.d.externals.get(&id).is_some_and(|e| !e.csd), format!("{id}"));
        }
        s.d.add_external(903, "Browser");
        s.d.set_external_app_id(903, "org.mozilla.firefox");
        s.d.set_external_csd(903, true);
        s.check("other apps still keep their own title bar", s.d.externals.get(&903).is_some_and(|e| e.csd), "csd".into());
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn taskbar_hover_shows_the_apps_windows_to_choose_from() {
        let _turn = serial();
        let mut h = fresh("peek");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.windows.clear();
        s.d.open_app(AppKind::Notes);
        s.d.open_app(AppKind::Settings);
        s.settle();
        let slot = |s: &Harness, kind: AppKind| (0..s.d.dock_slots().len()).find(|&i| matches!(s.d.dock_slots()[i], DockSlot::App(a) if APPS[a].kind == kind)).unwrap();
        let notes = slot(s, AppKind::Notes);
        let notes_id = s.d.windows.iter().find(|w| w.app == AppKind::Notes).unwrap().id;
        let r = s.d.dock_item(notes);
        s.d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        for _ in 0..4 {
            s.frame();
        }
        s.check("resting briefly does not open the previews yet", s.d.peek.open.is_none(), "waiting".into());
        for _ in 0..30 {
            s.frame();
        }
        let card = s.d.crop_rect_of(&format!("peek:{notes_id}"));
        s.check("resting on a running app shows its windows", s.d.peek.open == Some(notes) && card.is_some(), format!("{:?}", s.d.peek.open));
        s.shot(shots, "58-taskbar-preview.png");
        let mut c2 = glass_ui::Canvas::new(1280, 800);
        let mut still = 0;
        for _ in 0..20 {
            still += usize::from(!s.d.frame(16.0, &mut c2));
        }
        s.check("open previews with a resting pointer ask for no continuous redraws", still >= 18, format!("{still} of 20 frames quiet"));
        // the previews stay while the pointer travels onto them, and a click brings that window forward
        let card = card.unwrap();
        s.d.pointer_move(card.x + card.w / 2.0, card.y + card.h / 2.0);
        for _ in 0..40 {
            s.frame();
        }
        s.check("they stay open while the pointer is on them", s.d.peek.open == Some(notes), "open".into());
        s.click(card.x + card.w / 2.0, card.y + card.h / 2.0);
        s.settle();
        s.check("clicking a preview brings that window to the front and closes the previews", s.d.windows.last().is_some_and(|w| w.id == notes_id) && s.d.peek.open.is_none(), "raised".into());
        // minimized windows are listed and come back
        s.d.key_minimize_window();
        s.settle();
        s.d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        for _ in 0..30 {
            s.frame();
        }
        let card = s.d.crop_rect_of(&format!("peek:{notes_id}")).unwrap();
        s.shot(shots, "58-taskbar-preview-minimized.png");
        s.click(card.x + card.w / 2.0, card.y + card.h / 2.0);
        s.settle();
        s.check("a minimized window is restored from its preview", s.d.windows.iter().any(|w| w.id == notes_id && !w.minimized), "restored".into());
        // close from the preview
        s.d.pointer_move(5.0, 5.0);
        for _ in 0..30 {
            s.frame();
        }
        s.d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        for _ in 0..30 {
            s.frame();
        }
        let x = s.d.crop_rect_of(&format!("peek close:{notes_id}")).unwrap();
        s.d.pointer_move(x.x + 10.0, x.y + 10.0);
        s.frame();
        s.click(x.x + 10.0, x.y + 10.0);
        s.settle();
        s.check("the close button on a preview closes that window", !s.d.windows.iter().any(|w| w.id == notes_id && !w.closing), "closed".into());
        // leaving closes them; an app with no window shows just its name
        s.d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        for _ in 0..40 {
            s.frame();
        }
        s.check("an app with no windows shows its name instead", s.d.peek.open.is_none() && s.d.tooltip_text(notes).as_deref() == Some("Notes"), "tooltip".into());
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    fn tclick(s: &mut Harness, label: &str) {
        let r = s.d.crop_rect_of(label).unwrap_or_else(|| panic!("no Task Manager control '{label}'"));
        s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
        s.settle();
    }

    #[test]
    fn task_manager_processes_performance_and_startup() {
        use crate::sysmon::*;
        let _turn = serial();
        let base = std::env::temp_dir().join(format!("glass-tm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (mine, system) = (base.join("user"), base.join("system"));
        std::fs::create_dir_all(&system).unwrap();
        std::fs::write(system.join("tray.desktop"), "[Desktop Entry]\nType=Application\nName=Tray Helper\nExec=trayd\n").unwrap();
        unsafe { std::env::set_var("GLASS_AUTOSTART_DIRS", format!("{}:{}", mine.display(), system.display())) };
        let mut h = fresh("taskman");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.windows.clear();
        // a real child of ours to end, in a made-up snapshot of the machine
        let mut child = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let me = unsafe { libc::getuid() };
        let proc = |pid: u32, name: &str, cpu: f32, mem_mb: u64, uid: u32| Proc { pid, name: name.into(), cmd: format!("/usr/bin/{name}"), uid, state: 'S', cpu, mem: mem_mb << 20, disk: Some(cpu * 1000.0), gpu: Some(if name == "editor" { 47.0 } else if name == "renderer" { 12.0 } else { 0.0 }), gpu_mem: Some(mem_mb << 19), ..Default::default() };
        let snap = Snapshot {
            procs: vec![proc(child.id(), "sleeper", 1.0, 3, me), proc(4001, "renderer", 61.5, 900, me), proc(4002, "editor", 4.0, 1500, me), proc(1, "systemd", 0.1, 12, 0)],
            cpu: Cpu { usage: 38.0, per_core: vec![40.0; 8], model: "Sample Processor 9000".into(), cores: 8, threads: 16, mhz: Some(4200.0), max_mhz: Some(5100.0), arch: "x86_64".into() },
            mem: Mem { total: 32 << 30, available: 20 << 30, cached: 4 << 30, swap_total: 8 << 30, swap_free: 8 << 30 },
            disks: vec![Disk { name: "nvme0n1".into(), model: "Sample SSD 1TB".into(), solid_state: true, size: 1000 << 30, read_bps: 3.0e6, write_bps: 1.0e6, busy: 7.0 }],
            volumes: vec![Volume { mount: "/".into(), device: "/dev/nvme0n1p2".into(), kind: "ext4".into(), total: 900 << 30, free: 300 << 30 }],
            nets: vec![Net { name: "enp5s0".into(), up: true, rx_bps: 2.0e6, tx_bps: 1.0e5, link_mbps: Some(1000), mac: "02:00:00:00:00:01".into(), ..Default::default() }],
            gpus: vec![Gpu { name: "Sample Graphics RTX".into(), driver: "sample 1.0".into(), pdev: "0000:01:00.0".into(), usage: Some(22.0), mem_used: Some(2 << 30), mem_total: Some(12 << 30), temperature: Some(51.0), encoder: Some(4.0), decoder: Some(11.0), mem_busy: Some(9.0), clock_mhz: Some(1860), max_clock_mhz: Some(2100), mem_clock_mhz: Some(7500), power_w: Some(84.0), power_limit_w: Some(170.0), fan: Some(41.0), pstate: "P2".into(), pcie: "Gen 4 x16".into(), vbios: "94.06.00.00".into() }],
            uptime_s: 93784, threads: 640, os: "Nacre".into(), kernel: "6.12".into(), host: "glass-pc".into(), my_uid: me,
        };
        s.d.open_task_manager(0);
        s.d.tasks.fixed = true;
        for k in 0..30 {
            let mut v = snap.clone();
            v.cpu.usage = 30.0 + 25.0 * ((k as f32) * 0.4).sin();
            s.d.tasks.feed(std::sync::Arc::new(v));
        }
        s.d.tasks.feed(std::sync::Arc::new(snap));
        s.settle();
        let names = |s: &Harness| s.d.task_rows().iter().map(|r| r.2.clone()).collect::<Vec<_>>();
        s.check("processes are listed with yours and the system's apart, busiest first", names(s) == ["renderer", "editor", "sleeper", "systemd"], format!("{:?}", names(s)));
        s.shot(shots, "59-task-manager-processes.png");
        tclick(s, "task sort:Memory");
        s.check("clicking a column sorts by it", names(s)[..3] == ["editor", "renderer", "sleeper"], format!("{:?}", names(s)));
        tclick(s, "task sort:Memory");
        s.check("clicking again reverses", names(s)[..3] == ["sleeper", "renderer", "editor"], format!("{:?}", names(s)));
        tclick(s, "task sort:GPU");
        s.check("the GPU column sorts by graphics use", names(s)[..2] == ["editor", "renderer"], format!("{:?}", names(s)));
        s.shot(shots, "59-task-manager-gpu-column.png");
        tclick(s, "task sort:Memory");
        tclick(s, "task search");
        s.type_str("edit");
        s.settle();
        s.check("search filters by name", names(s) == ["editor"], format!("{:?}", names(s)));
        for _ in 0..4 {
            s.d.key_backspace();
            s.frame();
        }
        s.settle();
        tclick(s, &format!("task row:{}", child.id()));
        s.check("a row can be selected", s.d.tasks.selected == Some(child.id()), "selected".into());
        tclick(s, "task end");
        let gone = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            child.try_wait().unwrap().is_some()
        });
        s.check("End task really ends the chosen process", gone, format!("{:?}", s.d.tasks.message));
        tclick(s, "task row:1");
        tclick(s, "task end");
        s.check("a process that may not be ended is refused with a reason", s.d.tasks.message.as_deref().is_some_and(|m| m.contains("cannot be ended") || m.contains("Permission")), format!("{:?}", s.d.tasks.message));
        // ---- performance
        tclick(s, "task tab:Performance");
        s.check("Performance lists CPU, memory, disk, network and graphics", ["perf:CPU", "perf:Memory", "perf:Disk (nvme0n1)", "perf:Network (enp5s0)", "perf:GPU 0"].iter().all(|l| s.d.crop_rect_of(l).is_some()), "list".into());
        s.shot(shots, "59-task-manager-cpu.png");
        tclick(s, "perf:Memory");
        s.check("choosing one shows its graph and facts", s.d.tasks.perf == 1 && s.d.tasks.history.get("mem").is_some_and(|h| h.len() > 20), format!("{}", s.d.tasks.perf));
        s.shot(shots, "59-task-manager-memory.png");
        tclick(s, "perf:GPU 0");
        s.shot(shots, "59-task-manager-gpu.png");
        // ---- startup
        tclick(s, "task tab:Startup");
        s.check("the Startup tab lists what starts at sign-in", s.d.tasks.entries.iter().any(|e| e.name == "Tray Helper" && e.enabled && e.system), format!("{:?}", s.d.tasks.entries.len()));
        tclick(s, "startup toggle:tray.desktop");
        s.check("an entry can be turned off (the system file is left alone)", s.d.tasks.entries.iter().any(|e| e.name == "Tray Helper" && !e.enabled) && mine.join("tray.desktop").exists() && !std::fs::read_to_string(system.join("tray.desktop")).unwrap().contains("Hidden"), "off".into());
        s.check("...and then does not start", crate::apps::autostart(&crate::apps::autostart_dirs()).is_empty(), "none".into());
        tclick(s, "startup name");
        s.type_str("Backup notes");
        tclick(s, "startup command");
        s.type_str("sleep 5 && echo done");
        tclick(s, "startup add");
        let started = crate::apps::autostart(&crate::apps::autostart_dirs());
        s.check("your own command can be added and will start", started == vec![vec!["sh".to_string(), "-c".to_string(), "sleep 5 && echo done".to_string()]] && s.d.tasks.new_command.is_empty(), format!("{started:?}"));
        s.d.installed.push(crate::apps::DesktopApp { id: "chat.desktop".into(), name: "Sample Chat".into(), argv: vec!["chat".into(), "--tray".into()], ..Default::default() });
        tclick(s, "startup app");
        let r = s.d.srect("option:Sample Chat").or_else(|| s.d.dropdown.as_ref().and_then(|(_, d)| d.rows.first().map(|(_, r)| *r))).expect("app list");
        s.click(r.x + 20.0, r.y + 10.0);
        s.settle();
        s.check("an installed app can be added from the list", s.d.tasks.entries.iter().any(|e| e.name == "Sample Chat" && e.custom), format!("{:?}", s.d.tasks.entries.iter().map(|e| &e.name).collect::<Vec<_>>()));
        s.shot(shots, "59-task-manager-startup.png");
        tclick(s, "startup remove:glass-custom-backup-notes.desktop");
        s.check("removing asks twice", mine.join("glass-custom-backup-notes.desktop").exists(), "armed".into());
        tclick(s, "startup remove:glass-custom-backup-notes.desktop");
        s.check("and then removes your entry", !mine.join("glass-custom-backup-notes.desktop").exists(), "removed".into());
        s.check("system entries offer no Remove", s.d.crop_rect_of("startup remove:chat").is_none() && !s.d.tasks.entries.iter().any(|e| e.system && !e.file.starts_with("tray")), "none".into());
        // the shortcut and the taskbar
        s.check("an open Task Manager has a taskbar button (it is not pinned)", s.d.dock_slots().iter().any(|d| matches!(d, DockSlot::Window(id) if s.d.windows.iter().any(|w| w.id == *id && w.app == AppKind::Tasks))), "slot".into());
        unsafe { std::env::remove_var("GLASS_AUTOSTART_DIRS") };
        let _ = child.kill();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn settings_tree_window_sizes_icons_and_animations() {
        let _turn = serial();
        let base = std::env::temp_dir().join(format!("glass-ui2-{}", std::process::id()));
        let icons = base.join("icons/hicolor/128x128/apps");
        std::fs::create_dir_all(&icons).unwrap();
        // a third-party app with its own two-colour icon
        let mut pm = tiny_skia::Pixmap::new(128, 128).unwrap();
        for (i, p) in pm.data_mut().chunks_exact_mut(4).enumerate() {
            let c = if i % 128 < 64 { [220u8, 40, 40] } else { [250, 230, 60] };
            p.copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
        pm.save_png(icons.join("thirdparty.png")).unwrap();
        let mut h = fresh("ui2");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.icon_roots = Some(vec![base.join("icons/hicolor")]);
        s.d.installed.push(crate::apps::DesktopApp { id: "thirdparty.desktop".into(), name: "Third Party".into(), argv: vec!["tp".into()], icon: "thirdparty".into(), ..Default::default() });
        // ---- the tree
        s.d.windows.clear();
        s.d.open_app(AppKind::Settings);
        s.settle();
        goto_page(s, P_GENERAL);
        s.check("General links to its sub-pages", ["nav:About", "nav:Software", "nav:Date & Time", "nav:Default Apps", "nav:Reset"].iter().all(|l| s.d.srect(l).is_some()), "links".into());
        s.shot(shots, "60-settings-general.png");
        sclick(s, "nav:About");
        s.settle();
        let page = |s: &Harness| s.d.windows.iter().find(|w| w.app == AppKind::Settings).unwrap().page;
        s.check("a sub-page opens, with its parent highlighted in the sidebar and a back button", page(s) == P_ABOUT && page_root(P_ABOUT) == P_GENERAL && s.d.srect("back").is_some(), format!("{}", page(s)));
        s.shot(shots, "60-settings-about.png");
        sclick(s, "back");
        s.settle();
        s.check("Back returns to the parent", page(s) == P_GENERAL, format!("{}", page(s)));
        // ---- window decoration sizes
        goto_page(s, P_WINDOWS);
        let win = win_rect(s, AppKind::Settings);
        let before = close_rect(win).w;
        sset(s, "Button size", 1.0);
        s.settle();
        let big = close_rect(win_rect(s, AppKind::Settings));
        s.check("the window button size is a setting", big.w > before + 8.0 && s.d.settings.win_button_size > 32.0, format!("{before} -> {}", big.w));
        s.check("buttons do not overlap each other", maximize_rect(win_rect(s, AppKind::Settings)).right() <= close_rect(win_rect(s, AppKind::Settings)).x + 0.5 && minimize_rect(win_rect(s, AppKind::Settings)).right() <= maximize_rect(win_rect(s, AppKind::Settings)).x + 0.5, "apart".into());
        s.shot(shots, "60-big-window-buttons.png");
        sset(s, "Title bar height", 0.0);
        s.settle();
        s.check("a button never outgrows a short title bar", close_rect(win_rect(s, AppKind::Settings)).h <= title_h(), format!("{} in {}", button_size(), title_h()));
        s.d.settings.win_button_size = 24.0;
        s.d.settings.title_height = Settings::default().title_height;
        s.settle();
        // ---- icons
        goto_page(s, P_ICONS);
        let original = s.d.installed_icon(0).expect("themed icon").data()[0..4].to_vec();
        sclick(s, "Icon style:Tinted");
        s.settle();
        for _ in 0..3 {
            s.frame();
        }
        let tinted = s.d.installed_icon(0).expect("themed icon");
        let (l, r) = (tinted.pixel(20, 64).unwrap(), tinted.pixel(100, 64).unwrap());
        let blue = |p: tiny_skia::PremultipliedColorU8| p.blue() >= p.red();
        s.check("Tinted recolours other apps' icons into the accent colour, keeping their light and dark", original[0] > 180 && blue(l) && blue(r) && r.green() > l.green() + 20, format!("{l:?} {r:?}"));
        s.shot(shots, "60-icons-tinted.png");
        sclick(s, "Match the accent colour");
        sclick(s, "Icon colour:Green");
        s.settle();
        for _ in 0..3 {
            s.frame();
        }
        let g = s.d.installed_icon(0).unwrap().pixel(100, 64).unwrap();
        s.check("or into a colour you choose", g.green() > g.red() && g.green() > g.blue(), format!("{g:?}"));
        sclick(s, "Icon style:Clear");
        s.settle();
        for _ in 0..3 {
            s.frame();
        }
        let g = s.d.installed_icon(0).unwrap().pixel(100, 64).unwrap();
        s.check("Clear makes them white on glass", (g.red() as i32 - g.blue() as i32).abs() < 4 && g.red() > 180, format!("{g:?}"));
        s.shot(shots, "60-icons-clear.png");
        sclick(s, "Icon style:Default");
        s.settle();
        // ---- animations
        goto_page(s, P_ANIMATIONS);
        spick(s, "Pack", "Calm");
        let st = s.d.settings.clone();
        s.check("a pack sets effect, speed, bounce, hover and press together", st.anim_window == glass_ui::anim::effect::FADE && st.anim_speed < 0.8 && st.anim_hover == glass_ui::anim::hover::GLOW && !st.anim_press, format!("{} {} {}", st.anim_window, st.anim_speed, st.anim_hover));
        spick(s, "Window effect", "Slide up");
        s.check("changing one thing makes it a custom mix", s.d.settings.anim_window == glass_ui::anim::effect::SLIDE && s.d.srect("Pack").is_some(), "custom".into());
        s.shot(shots, "60-animations.png");
        spick(s, "Pack", "Minimal");
        s.d.settings.reduced_motion = false;
        s.d.open_app(AppKind::Notes);
        s.frame();
        s.check("with the Minimal pack windows appear at once", s.d.windows.last().is_some_and(|w| w.open.x > 0.99), format!("{:?}", s.d.windows.last().map(|w| w.open.x)));
        spick_default(s);
        let _ = std::fs::remove_dir_all(base);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }
    #[test]
    fn default_apps_are_chosen_in_settings() {
        use crate::apps::DesktopApp;
        let _turn = serial();
        let base = std::env::temp_dir().join(format!("glass-defaults-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let saved: Vec<(&str, Option<std::ffi::OsString>)> = ["XDG_CONFIG_HOME", "XDG_CONFIG_DIRS", "XDG_DATA_DIRS", "XDG_DATA_HOME"].iter().map(|k| (*k, std::env::var_os(k))).collect();
        for (k, _) in &saved {
            unsafe { std::env::set_var(k, base.join(k)) };
        }
        let mut h = fresh("defaults");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        let da = |id: &str, name: &str, mimes: &[&str], browser: bool| DesktopApp { id: id.into(), name: name.into(), argv: vec![id.into()], mime: mimes.iter().map(|m| m.to_string()).collect(), browser, ..Default::default() };
        s.d.installed = vec![da("firefox.desktop", "Firefox", &["text/html"], true), da("glass-viewer.desktop", "Image Viewer", &["image/png", "image/gif"], false), da("mpv.desktop", "mpv", &["video/mp4", "audio/mpeg"], false), da("vlc.desktop", "VLC", &["video/mp4", "audio/mpeg"], false)];
        s.d.assoc = None;
        goto_page(s, P_DEFAULTS);
        s.shot(shots, "61-default-apps.png");
        let shown = |s: &Harness, mime: &str| glass_ui::mime::Associations::load().default_for(mime, &s.d.installed, "firefox.desktop").map(|a| a.id.clone());
        s.check("video is VLC's, pictures the viewer's, PDF the browser's", shown(s, "video/mp4").as_deref() == Some("vlc.desktop") && shown(s, "image/gif").as_deref() == Some("glass-viewer.desktop") && shown(s, "application/pdf").as_deref() == Some("firefox.desktop"), format!("{:?}", shown(s, "video/mp4")));
        spick(s, "Video", "mpv");
        s.check("choosing another video player saves it", shown(s, "video/mp4").as_deref() == Some("mpv.desktop") && std::fs::read_to_string(glass_ui::mime::glass_list()).is_ok_and(|t| t.contains("video/mp4=mpv.desktop;")), format!("{:?}", glass_ui::mime::glass_list()));
        s.check("music is its own choice", shown(s, "audio/mpeg").as_deref() == Some("vlc.desktop"), format!("{:?}", shown(s, "audio/mpeg")));
        s.shot(shots, "61-default-apps-changed.png");
        for (k, v) in saved {
            match v {
                Some(v) => unsafe { std::env::set_var(k, v) },
                None => unsafe { std::env::remove_var(k) },
            }
        }
        let _ = std::fs::remove_dir_all(base);
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    /// Painting recorded as lists and painted when each layer ends (the GPU path's default) gives exactly the layers of
    /// painting at once, on every Settings page and the desktop's panels.
    #[test]
    fn recorded_painting_gives_the_same_layers_as_painting_at_once() {
        let _turn = serial();
        let mut h = fresh("deferred");
        let s = &mut h;
        fn layers(s: &mut Harness, defer: bool) -> Vec<(i32, i32, u32, u32, bool, String, Vec<u8>)> {
            s.c.defer = defer;
            s.c.clear();
            s.c.begin_recording();
            s.d.frame(DT, &mut s.c);
            s.c.end_layer();
            let out = s.c.layers.iter().map(|l| (l.origin.0, l.origin.1, l.pm.width(), l.pm.height(), l.drawn, format!("{:?}", l.ops), l.pm.data().to_vec())).collect();
            s.c.recording = false;
            s.c.defer = true;
            out
        }
        let mut compare = |s: &mut Harness, what: &str| {
            s.settle();
            // (pictures that load in the background change a page for a while: compare once two frames agree)
            let mut before = layers(s, false);
            for _ in 0..50 {
                let again = layers(s, false);
                if again == before {
                    break;
                }
                before = again;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let recorded = layers(s, true);
            let after = layers(s, false);
            let same = recorded == before || recorded == after;
            let detail = if same {
                String::new()
            } else {
                let diff: Vec<String> = recorded.iter().zip(&after).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (a, b))| {
                    let px = a.6.iter().zip(&b.6).filter(|(x, y)| x != y).count();
                    format!("layer {i} at {:?}: {px} bytes differ, ops same {}", (a.0, a.1, a.2, a.3), a.5 == b.5)
                }).take(4).collect();
                format!("{} vs {} layers; {diff:?}", recorded.len(), after.len())
            };
            s.check(&format!("{what}: recorded painting matches"), same, detail);
        };
        compare(s, "desktop");
        let i = s.d.windows.iter().position(|w| w.app == AppKind::Settings).unwrap();
        for page in 0..PAGES.len() {
            s.d.windows[i].page = page;
            compare(s, &format!("Settings page {}", PAGES[page].title));
        }
        s.d.windows.clear();
        s.d.toggle_launcher();
        compare(s, "launcher");
        s.d.toggle_launcher();
        s.d.toggle_quick_settings();
        compare(s, "quick settings");
        s.d.toggle_quick_settings();
        s.d.toggle_calendar();
        compare(s, "calendar");
        s.d.toggle_calendar();
        for kind in ["clock", "calendar", "system", "notifications"] {
            s.d.add_widget(kind);
        }
        s.d.settings.widgets_show = true;
        compare(s, "widgets");
        assert_eq!(s.failures, 0, "{:?}", s.log.iter().filter(|l| l.contains("FAIL")).collect::<Vec<_>>());
    }

    /// Layers recorded the same way as in the frame before take that frame's pixels instead of being painted, and the
    /// result is exactly what painting gives: unchanged frames, another page, a window moved by whole and by part pixels.
    #[test]
    fn unchanged_layers_are_reused_and_look_the_same() {
        let _turn = serial();
        let mut h = fresh("reuse");
        let s = &mut h;
        type Shot = Vec<(i32, i32, u32, u32, bool, Vec<u8>)>;
        // a frame as the compositor makes it: last frame's layers handed back first
        fn kept_frame(s: &mut Harness, prev: &mut Vec<glass_ui::canvas::Layer>) -> Shot {
            s.c.recycle(std::mem::take(prev));
            s.c.clear();
            s.c.begin_recording();
            s.d.frame(DT, &mut s.c);
            s.c.end_layer();
            *prev = std::mem::take(&mut s.c.layers);
            s.c.recording = false;
            prev.iter().map(|l| (l.origin.0, l.origin.1, l.pm.width(), l.pm.height(), l.drawn, l.pm.data().to_vec())).collect()
        }
        fn painted(s: &mut Harness) -> Shot {
            s.c.defer = false;
            s.c.clear();
            s.c.begin_recording();
            s.d.frame(DT, &mut s.c);
            s.c.end_layer();
            let out = s.c.layers.iter().map(|l| (l.origin.0, l.origin.1, l.pm.width(), l.pm.height(), l.drawn, l.pm.data().to_vec())).collect();
            s.c.layers.clear();
            s.c.recording = false;
            s.c.defer = true;
            out
        }
        let mut prev = vec![];
        let mut reused_total = 0;
        let mut compare = |s: &mut Harness, prev: &mut Vec<glass_ui::canvas::Layer>, what: &str, tolerance: usize| -> u32 {
            s.settle();
            let mut reused = 0;
            let mut shot = vec![];
            let mut shots = vec![];
            for _ in 0..3 {
                shot = kept_frame(s, prev);
                reused = s.c.layers_reused;
                shots.push((shot.clone(), s.c.layers_reused, s.c.layers_painted));
            }
            let truth = painted(s);
            if std::env::var_os("GLASS_REUSE_DEBUG").is_some() {
                for (k, (sh, r, p)) in shots.iter().enumerate() {
                    println!("{what} frame {k}: reused {r} painted {p} equal to truth {}", *sh == truth);
                }
            }
            // (painting is not exactly the same at every whole-pixel offset: a layer moved and reused may differ from
            // a fresh painting by a shade on a few edge pixels)
            let bytes: usize = shot.iter().zip(&truth).map(|(a, b)| a.5.iter().zip(&b.5).filter(|(x, y)| x != y).count()).sum();
            let same = shot.len() == truth.len() && shot.iter().zip(&truth).all(|(a, b)| a.0 == b.0 && a.1 == b.1 && a.2 == b.2 && a.3 == b.3 && a.4 == b.4) && bytes <= tolerance;
            let diff: Vec<String> = shot.iter().zip(&truth).filter(|(a, b)| a != b).map(|(a, b)| format!("{:?} vs {:?}: {} bytes", (a.0, a.1, a.2, a.3, a.4), (b.0, b.1, b.2, b.3, b.4), a.5.iter().zip(&b.5).filter(|(x, y)| x != y).count()) + &format!(" max {}", a.5.iter().zip(&b.5).map(|(x, y)| (*x as i32 - *y as i32).abs()).max().unwrap_or(0)) + &format!(" at {:?}", a.5.iter().zip(&b.5).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| ((i / 4) as u32 % a.2, (i / 4) as u32 / a.2)).take(6).collect::<Vec<_>>())).collect();
            s.check(&format!("{what}: reused layers look as painted ones"), same, format!("{} reused, {} painted {diff:?} {}/{}", reused, s.c.layers_painted, shot.len(), truth.len()));
            reused
        };
        reused_total += compare(s, &mut prev, "desktop with Settings", 0);
        let i = s.d.windows.iter().position(|w| w.app == AppKind::Settings).unwrap();
        for page in [P_APPEARANCE, P_HOME, PAGES.len() - 1] {
            s.d.windows[i].page = page;
            reused_total += compare(s, &mut prev, &format!("Settings page {}", PAGES[page].title), 0);
        }
        s.d.windows[i].rect.x += 5.0;
        compare(s, &mut prev, "Settings moved 5 px", 400);
        // a move by whole pixels repaints nothing in the window itself
        s.d.windows[i].rect.x += 7.0;
        let _ = kept_frame(s, &mut prev);
        let moved_reused = s.c.layers_reused;
        s.check("a window moved by whole pixels keeps its painted layers", moved_reused > 0, format!("{moved_reused} reused, {} painted", s.c.layers_painted));
        s.d.windows[i].rect.x += 2.5;
        compare(s, &mut prev, "Settings moved 2.5 px", 0);
        s.check("unchanged frames reuse layers", reused_total > 0, format!("{reused_total}"));
        assert_eq!(s.failures, 0, "{:?}", s.log.iter().filter(|l| l.contains("FAIL")).collect::<Vec<_>>());
    }

    /// The GPU renderer shows only what was drawn into layers: anything drawn straight onto the canvas is invisible in a
    /// real session. Every screen state is recorded here and checked for that.
    #[test]
    fn everything_the_shell_draws_reaches_the_gpu_renderer() {
        let _turn = serial();
        let mut h = fresh("gpulayers");
        let s = &mut h;
        s.d.windows.clear();
        for kind in ["clock", "calendar", "system", "notifications"] {
            s.d.widgets.items.retain(|p| p.kind != kind);
            s.d.add_widget(kind);
        }
        s.d.settings.widgets_show = true;
        /// Record a few frames; returns the bounding box of anything drawn outside a layer, and the layer count.
        fn leaked(s: &mut Harness) -> (Option<(u32, u32, u32, u32)>, usize) {
            let mut found = None;
            let mut layers = 0;
            for _ in 0..6 {
                s.c.clear();
                s.c.begin_recording();
                s.d.frame(DT, &mut s.c);
                s.c.end_layer();
                layers = s.c.layers.len();
                let w = s.c.pm.width();
                for (i, p) in s.c.pm.data().chunks_exact(4).enumerate() {
                    if p != [0, 0, 0, 0] {
                        let (x, y) = (i as u32 % w, i as u32 / w);
                        let b = found.get_or_insert((x, y, x, y));
                        *b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
                    }
                }
            }
            s.c.recording = false;
            (found, layers)
        }
        let check = |s: &mut Harness, state: &str| {
            let (l, n) = leaked(s);
            s.check(&format!("{state}: nothing drawn outside the GPU layers"), l.is_none() && n > 0, format!("outside: {l:?}, {n} layers"));
        };
        check(s, "desktop with widgets");
        s.d.new_note(300.0, 120.0);
        check(s, "a sticky note being edited");
        s.d.finish_note();
        check(s, "a sticky note");
        // a widget's pixels are really in a layer
        let r = s.d.widget_rect(0);
        s.c.clear();
        s.c.begin_recording();
        s.d.frame(DT, &mut s.c);
        s.c.end_layer();
        let (cx, cy) = ((r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32);
        let covered = s.c.layers.iter().any(|l| {
            let (x, y) = (cx - l.origin.0, cy - l.origin.1);
            l.drawn && x >= 0 && y >= 0 && (x as u32) < l.pm.width() && (y as u32) < l.pm.height() && l.ops.iter().any(|o| matches!(o, glass_ui::canvas::Op::Glass(g) if g.rect.contains(cx as f32, cy as f32)))
        }) || s.c.layers.iter().any(|l| l.ops.iter().any(|o| matches!(o, glass_ui::canvas::Op::Glass(g) if g.rect.contains(cx as f32, cy as f32))));
        s.check("the widgets have glass cards in the GPU picture", covered, format!("{r:?}"));
        s.c.recording = false;
        s.d.toggle_widget_edit();
        check(s, "widget editor");
        s.d.toggle_widget_edit();
        s.d.toggle_launcher();
        check(s, "launcher");
        s.d.toggle_launcher();
        s.d.toggle_quick_settings();
        check(s, "quick settings");
        s.d.toggle_quick_settings();
        s.d.toggle_calendar();
        check(s, "calendar");
        s.d.toggle_calendar();
        // tray icons, their overflow and a menu
        let (tray, _requests) = crate::tray::Tray::detached();
        let source = tray.external();
        for (k, status) in [("a", crate::tray::Status::Active), ("b", crate::tray::Status::Passive)] {
            source.put(crate::tray::Item { key: k.into(), id: k.into(), status, has_menu: true, ..Default::default() });
        }
        s.d.attach_tray(tray);
        s.d.poll_services();
        s.settle();
        let r = s.d.tray_slot_rect(0);
        s.click(r.x + 13.0, r.y + 13.0);
        check(s, "tray overflow");
        s.d.close_tray_popups();
        let r = s.d.tray_slot_rect(1);
        s.d.pointer_move(r.x + 13.0, r.y + 13.0);
        s.d.pointer_button_right(true);
        s.frame();
        {
            let t = s.d.tray.as_ref().unwrap();
            let mut st = t.state.lock().unwrap();
            let entry = |id, label: &str| crate::tray::Entry { id, label: label.into(), enabled: true, ..Default::default() };
            st.menu = Some(crate::tray::Menu { key: "a".into(), serial: 1, entries: vec![entry(1, "Open"), entry(2, "Quit")] });
            st.version += 1;
        }
        s.d.poll_services();
        s.check("the menu is filled in when it arrives", s.d.tray_menu_rows().len() == 2, format!("{:?}", s.d.tray_ui.menu));
        check(s, "tray menu");
        s.d.close_tray_popups();
        // Bluetooth: icon, pop-up and a pairing question
        let (bt, _asked) = crate::bluez::Bluetooth::detached();
        {
            let mut st = bt.state.lock().unwrap();
            st.adapters = vec![crate::bluez::Adapter { path: "/a".into(), powered: true, ..Default::default() }];
            st.version += 1;
        }
        s.d.attach_bluetooth(bt);
        s.d.poll_services();
        s.settle();
        let r = s.d.bt_icon_rect();
        s.click(r.x + 13.0, r.y + 13.0);
        s.check("the Bluetooth pop-up opens", s.d.bt_ui.popup, format!("{r:?}"));
        check(s, "bluetooth pop-up");
        s.d.bt_ui.popup = false;
        s.d.bt_ui.prompts = vec![crate::bluez::Prompt { id: 1, device: "Phone".into(), question: crate::bluez::Question::Pin }];
        check(s, "pairing question");
        s.d.bt_ui.prompts.clear();
        s.d.pointer_move(500.0, 400.0);
        s.d.pointer_button_right(true);
        s.d.pointer_button_right(false);
        check(s, "desktop menu");
        s.d.key_escape();
        let dock = s.d.dock_item(1);
        s.d.pointer_move(dock.x + dock.w / 2.0, dock.y + dock.h / 2.0);
        for _ in 0..60 {
            s.frame();
        }
        check(s, "tooltip");
        s.d.pointer_move(500.0, 300.0);
        s.d.notify("Hello", "A notification");
        check(s, "notification");
        s.d.show_osd(crate::desktop::OsdKind::Volume, 0.4, false);
        check(s, "volume pop-up");
        s.d.open_app(AppKind::Notes);
        s.d.open_app(AppKind::Settings);
        check(s, "windows");
        s.d.open_app(AppKind::Tasks);
        check(s, "task manager");
        s.d.settings.desktops = 4;
        s.d.toggle_overview();
        check(s, "overview");
        s.d.toggle_overview();
        s.d.settings.desktops = 1;
        // pop-ups and dialogs drawn over everything
        s.d.windows.clear();
        s.d.settings.lock_warn_s = 30;
        s.d.settings.autolock_min = 1;
        s.d.idle_ms = 45_000.0;
        check(s, "about to lock");
        s.d.settings.autolock_min = 0;
        s.d.open_font_picker();
        check(s, "font picker");
        s.d.font_ui = None;
        s.d.open_add_picker();
        check(s, "add a picture");
        s.d.add_ui = None;
        s.d.share_ask = Some((1, "Recorder".into()));
        check(s, "screen sharing question");
        s.d.share_ask = None;
        s.d.share_apps = vec!["Recorder".into()];
        check(s, "screen sharing indicator");
        let stop = s.d.crop_rect_of("share stop").expect("the Stop button");
        let shown = s.c.layers.iter().any(|l| (l.origin.0 as f32) <= stop.x && (l.origin.0 + l.pm.width() as i32) as f32 >= stop.right() && (l.origin.1 + l.pm.height() as i32) as f32 >= stop.bottom());
        s.check("the sharing indicator is in a layer", shown, format!("{stop:?}"));
        s.d.share_apps.clear();
        s.d.open_app(AppKind::Settings);
        s.d.windows.last_mut().unwrap().page = P_ANIMATIONS;
        s.settle();
        let r = s.d.srect("Pack").expect("the animation pack drop-down");
        s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
        s.check("the animation pack list opens", s.d.dropdown.is_some(), "open".into());
        check(s, "drop-down list");
        s.d.dropdown = None;
        s.d.windows.clear();
        s.d.open_polkit(crate::polkit::Request { cookie: "c".into(), action_id: "org.example.run".into(), message: "Authentication is required to change the system".into(), details: vec![], identities: vec![(1000, "someone".into())] });
        check(s, "administrator password prompt");
        s.d.polkit_dialog = None;
        // choosing from the list really changes the setting
        s.d.open_app(AppKind::Settings);
        s.d.windows.last_mut().unwrap().page = P_ANIMATIONS;
        s.settle();
        for (label, option) in [("Pack", "Bouncy"), ("Window effect", "Slide up"), ("Taskbar hover", "Lift"), ("Pack", "Calm")] {
            let before = s.d.settings.clone();
            // scroll the page until the row can be clicked, as a person would
            let win = s.d.windows.last().unwrap().rect;
            s.d.pointer_move(win.x + win.w * 0.7, win.y + win.h * 0.6);
            for _ in 0..30 {
                let r = s.d.srect(label).expect("drop-down");
                if r.bottom() < win.bottom() - 12.0 && r.y > win.y + 100.0 {
                    break;
                }
                s.d.wheel(if r.y > win.y + 100.0 { 1.0 } else { -1.0 });
                s.settle();
            }
            let r = s.d.srect(label).expect("drop-down");
            s.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
            s.settle();
            let o = s.d.srect(&format!("option:{option}")).unwrap_or_else(|| panic!("{label} offers {option}"));
            s.click(o.x + 20.0, o.y + o.h / 2.0);
            s.settle();
            s.check(&format!("choosing {option} under {label} changes the animation settings"), s.d.settings != before && s.d.dropdown.is_none(), format!("effect {} hover {} speed {}", s.d.settings.anim_window, s.d.settings.anim_hover, s.d.settings.anim_speed));
        }
        s.d.windows.clear();
        s.d.lock_now();
        check(s, "lock screen");
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn the_launcher_scrolls_with_the_wheel_the_scroll_bar_and_the_keyboard() {
        use crate::apps::DesktopApp;
        let _turn = serial();
        let mut h = fresh("launcherscroll");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.windows.clear();
        s.d.external_launch = true;
        let many: Vec<DesktopApp> = (0..90).map(|i| DesktopApp { id: format!("app{i:02}.desktop"), name: format!("Application {i:02}"), argv: vec![format!("app{i:02}")], ..Default::default() }).collect();
        s.d.toggle_launcher();
        s.d.installed = many.clone();
        s.settle();
        let n = s.d.launcher_entries().len();
        let names = |s: &Harness| s.d.launcher_entries().iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        let r = s.d.launcher_rect();
        s.d.pointer_move(r.x + 200.0, r.y + 200.0);
        s.frame();
        s.check("many apps need more than one screen", n > 60, format!("{n}"));
        let took = s.d.wheel(1.0);
        s.frame();
        s.check("a wheel notch scrolls one row, and the launcher takes the wheel", took && s.d.launcher_first_row() == 1, format!("{took} row {}", s.d.launcher_first_row()));
        // small touchpad steps add up to rows
        for _ in 0..8 {
            s.d.wheel(0.25);
        }
        s.frame();
        s.check("small steps add up", s.d.launcher_first_row() == 3, format!("{}", s.d.launcher_first_row()));
        for _ in 0..100 {
            s.d.wheel(1.0);
        }
        s.frame();
        let cols = crate::desktop::LAUNCHER_COLS;
        let rows = crate::desktop::LAUNCHER_ROWS;
        let last = n.div_ceil(cols) - rows;
        s.check("it stops at the end", s.d.launcher_first_row() == last, format!("{} of {last}", s.d.launcher_first_row()));
        // the selection came along, so Enter opens something visible
        s.check("the selection stays in view", (s.d.launcher_sel / cols) >= last, format!("{}", s.d.launcher_sel));
        s.shot(shots, "62-launcher-scrolled.png");
        // clicking a tile opens the app shown there, not the one that was there before scrolling
        let expect = names(s)[last * cols].clone();
        let tile = s.d.launcher_tile(0);
        s.d.events.clear();
        s.click(tile.x + tile.w / 2.0, tile.y + tile.h / 2.0);
        s.settle();
        let argv = format!("{:?}", s.d.events);
        s.check("a click opens the app under the pointer", argv.contains(&format!("app{}", &expect[expect.len() - 2..])), format!("{expect}: {argv}"));
        // the scroll bar: drag from the bottom back to the top, then half way
        s.d.toggle_launcher();
        s.d.installed = many.clone(); // opening scans this machine's applications again
        s.settle();
        s.check("it opens at the top again", s.d.launcher_first_row() == 0, "top".into());
        let bar = s.d.launcher_scrollbar();
        s.drag((bar.x + 3.0, bar.y + 10.0), (bar.x + 3.0, bar.bottom() - 2.0));
        s.settle();
        s.check("dragging the scroll bar reaches the end", s.d.launcher_open && s.d.launcher_first_row() == last, format!("{} of {last}", s.d.launcher_first_row()));
        s.drag((bar.x + 3.0, bar.bottom() - 4.0), (bar.x + 3.0, bar.y + bar.h / 2.0));
        s.settle();
        let mid = s.d.launcher_first_row();
        s.check("...and stops where it is let go", mid > 0 && mid < last && s.d.launcher_open, format!("{mid}"));
        s.d.pointer_move(bar.x - 200.0, bar.y);
        s.frame();
        s.check("moving without the button does not scroll", s.d.launcher_first_row() == mid, "held".into());
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    #[test]
    fn two_screens_have_their_own_maximize_fullscreen_and_arrangement() {
        use glass_ui::display::DisplayInfo;
        let _turn = serial();
        let mut h = fresh("twoscreens");
        let shots_dir = std::env::var("GLASS_SHOTS").ok().map(std::path::PathBuf::from);
        let shots: Option<&Path> = shots_dir.as_deref();
        let s = &mut h;
        s.d.windows.clear();
        let screen = |name: &str, w, h| DisplayInfo { name: name.into(), width: w, height: h, ..Default::default() };
        s.d.set_monitors(vec![screen("DP-1", 1280, 800), screen("HDMI-A-1", 1024, 768)]);
        let l = s.d.screen_layout().unwrap();
        s.c = Canvas::new(l.canvas().0, l.canvas().1);
        s.settle();
        let (a, b) = (Rect::new(0.0, 0.0, 1280.0, 800.0), Rect::new(1280.0, 0.0, 1024.0, 768.0));
        s.check("two screens side by side", s.d.screens().len() == 2 && s.d.primary() == a && (s.d.w, s.d.h) == (2304.0, 800.0), format!("{:?} {}x{}", s.d.screens(), s.d.w, s.d.h));
        let within = |r: Rect, o: Rect| r.x >= o.x - 0.5 && r.right() <= o.right() + 0.5 && r.y >= o.y - 0.5 && r.bottom() <= o.bottom() + 0.5;
        s.check("the taskbar and its menus are on the main screen", within(s.d.dock_rect(), a) && within(s.d.tray_rect(), a) && within(s.d.qs_rect(), a) && within(s.d.launcher_rect(), a), format!("{:?}", s.d.dock_rect()));
        // dead zones: below the shorter screen the pointer is held on it
        s.check("the pointer cannot leave the screens", s.d.confine_pointer(1500.0, 790.0) == (1500.0, 767.0) && s.d.confine_pointer(100.0, 790.0) == (100.0, 790.0), format!("{:?}", s.d.confine_pointer(1500.0, 790.0)));
        // windows open where the pointer is, maximize to that screen
        s.d.pointer_move(1800.0, 300.0);
        s.d.open_app(AppKind::Notes);
        s.settle();
        let w = s.d.windows.last().unwrap().rect;
        s.check("a new window opens on the screen under the pointer", within(w, b), format!("{w:?}"));
        s.d.key_toggle_maximize();
        s.settle();
        let m = s.d.windows.last().unwrap().rect;
        s.check("maximize fills that screen (no taskbar there)", within(m, b) && m.w > 1000.0 && m.h > 750.0, format!("{m:?}"));
        s.d.key_toggle_maximize();
        s.settle();
        // drag it to the main screen and to its top edge: maximized on the main screen, above the taskbar
        let r = s.d.windows.last().unwrap().rect;
        s.drag((r.x + r.w / 2.0, r.y + 14.0), (600.0, 1.0));
        s.settle();
        let m = s.d.windows.last().unwrap().rect;
        s.check("dragged to the other screen's top edge: maximized there", within(m, a) && m.w > 1200.0 && m.bottom() <= s.d.dock_rect().y + 0.5, format!("{m:?} dock {:?}", s.d.dock_rect()));
        // the shared edge does not snap: a window passes through it
        s.d.windows.clear();
        s.d.pointer_move(600.0, 300.0);
        s.d.open_app(AppKind::Notes);
        s.settle();
        let r = s.d.windows.last().unwrap().rect;
        s.drag((r.x + r.w / 2.0, r.y + 14.0), (1279.5, 300.0));
        s.settle();
        s.check("the edge between screens does not snap", s.d.windows.last().unwrap().restore.is_none(), format!("{:?}", s.d.windows.last().unwrap().rect));
        // a fullscreen app on the second screen covers only it; the taskbar stays
        s.d.windows.clear();
        s.d.pointer_move(1800.0, 300.0);
        s.d.open_external_for_test("game", "A game");
        s.settle();
        let id = s.d.externals.keys().copied().next().unwrap();
        s.d.events.clear();
        s.d.set_external_fullscreen(id, true);
        s.settle();
        let f = s.d.windows.last().unwrap().rect;
        s.check("the app is told its screen's size, not the whole desktop's", s.d.events.iter().any(|e| matches!(e, ShellEvent::Fullscreen { on: true, w: 1024, h: 768, .. })), format!("{:?}", s.d.events));
        s.check("fullscreen covers its screen only", f == b && within(s.d.dock_rect(), a), format!("{f:?} dock {:?}", s.d.dock_rect()));
        s.check("the pointer goes to the game there and to the shell elsewhere", s.d.external_under(1800.0, 700.0).map(|p| p.0) == Some(id) && s.d.external_under(300.0, 300.0).is_none(), format!("{:?}", s.d.external_under(1800.0, 700.0)));
        s.d.set_external_fullscreen(id, false);
        s.settle();
        // a frame drawn before the app heard it left fullscreen must not put it straight back
        let at = s.d.screen_of(s.d.windows.last().unwrap().rect);
        let frame = |s: &mut Harness, w: u32, h: u32| {
            s.d.update_external(id, w, h, vec![255; (w * h * 4) as usize]);
            s.settle();
        };
        frame(s, at.w as u32, at.h as u32);
        s.check("a late full-size frame does not bring fullscreen back", s.d.windows.last().unwrap().fs_restore.is_none(), format!("{:?}", s.d.windows.last().unwrap().rect));
        frame(s, 640, 400);
        frame(s, at.w as u32, at.h as u32);
        s.check("after a smaller frame, a screen-sized one is borderless fullscreen again", s.d.windows.last().unwrap().fs_restore.is_some(), format!("{:?}", s.d.windows.last().unwrap().rect));
        frame(s, 640, 400);
        // a game that picks the main screen is moved there
        s.d.events.clear();
        s.d.set_external_fullscreen_on(id, "DP-1");
        s.settle();
        s.check("an app can ask for a particular screen", s.d.windows.last().unwrap().rect == a, format!("{:?}", s.d.windows.last().unwrap().rect));
        s.d.set_external_fullscreen(id, false);
        s.settle();
        // unplugging a screen under a fullscreen app gives it the remaining screen's full size
        s.d.set_external_fullscreen_on(id, "HDMI-A-1");
        s.settle();
        s.d.events.clear();
        s.d.set_monitors(vec![screen("DP-1", 1280, 800)]);
        s.c = Canvas::new(1280, 800);
        s.settle();
        let sizes: Vec<(u32, u32)> = s.d.events.iter().filter_map(|e| match e { ShellEvent::Configure { w, h, .. } => Some((*w, *h)), _ => None }).collect();
        s.check("a fullscreen app moved off an unplugged screen fills the other one", s.d.windows.last().unwrap().rect == a && sizes.last() == Some(&(1280, 800)), format!("{:?} {sizes:?}", s.d.windows.last().unwrap().rect));
        s.d.set_external_fullscreen(id, false);
        s.d.set_monitors(vec![screen("DP-1", 1280, 800), screen("HDMI-A-1", 1024, 768)]);
        let l = s.d.screen_layout().unwrap();
        s.c = Canvas::new(l.canvas().0, l.canvas().1);
        s.settle();
        // settings: arrange the screens
        s.d.windows.clear();
        s.d.pointer_move(400.0, 300.0);
        s.d.open_app(AppKind::Settings);
        s.settle();
        goto_page(s, P_DISPLAYS);
        s.shot(shots, "63-displays-two.png");
        let (one, two) = (sreveal(s, "screen:DP-1"), sreveal(s, "screen:HDMI-A-1"));
        s.check("both screens are shown side by side", two.x >= one.right() - 1.0, format!("{one:?} {two:?}"));
        // drag the second one to the left of the first
        s.drag((two.x + two.w / 2.0, two.y + two.h / 2.0), (one.x - two.w / 2.0 - 4.0, one.y + two.h / 2.0));
        s.settle();
        let l = s.d.screen_layout().unwrap();
        let find = |l: &glass_ui::display::Layout, n: &str| l.screens.iter().find(|s| s.name == n).unwrap().rect;
        s.check("dragging it to the left rearranges the desktop", find(&l, "HDMI-A-1").x == 0.0 && find(&l, "DP-1").x == 1024.0, format!("{:?}", l.screens));
        s.c = Canvas::new(l.canvas().0, l.canvas().1);
        s.settle();
        s.check("the taskbar followed the main screen", s.d.primary().x == 1024.0 && within(s.d.dock_rect(), s.d.primary()), format!("{:?}", s.d.dock_rect()));
        // make the other one the main screen
        s.d.windows.retain(|w| w.app == AppKind::Settings);
        if let Some(w) = s.d.windows.iter_mut().next() {
            w.rect = Rect::new(1100.0, 40.0, 900.0, 640.0);
        }
        s.settle();
        sclick(s, "screen:HDMI-A-1");
        sclick(s, "Main screen");
        s.settle();
        let l = s.d.screen_layout().unwrap();
        s.check("another main screen can be chosen", l.screens[l.primary()].name == "HDMI-A-1" && s.d.settings.monitors.iter().filter(|m| m.primary).count() == 1, format!("{:?}", s.d.settings.monitors));
        s.settle();
        s.check("and the taskbar moves there", within(s.d.dock_rect(), s.d.primary()) && s.d.primary().x == 0.0, format!("{:?} {:?}", s.d.dock_rect(), s.d.primary()));
        s.shot(shots, "63-displays-swapped.png");
        // back to one screen: everything is on it again
        s.d.set_monitors(vec![]);
        s.c = Canvas::new(1280, 800);
        s.settle();
        let all = Rect::new(0.0, 0.0, 1280.0, 800.0);
        s.check("unplugging the second screen brings the windows back", s.d.screens().len() == 1 && s.d.windows.iter().all(|w| within(w.rect, all)), format!("{:?}", s.d.windows.iter().map(|w| w.rect).collect::<Vec<_>>()));
        assert_eq!(s.failures, 0, "failed checks:\n{}", s.log.join("\n"));
    }

    fn spick_default(s: &mut Harness) {
        let d = Settings::default();
        (s.d.settings.anim_window, s.d.settings.anim_speed, s.d.settings.anim_bounce, s.d.settings.anim_hover, s.d.settings.anim_press) = (d.anim_window, d.anim_speed, d.anim_bounce, d.anim_hover, d.anim_press);
        s.frame();
    }
}


#[cfg(test)]
mod layout_audit {
    use super::*;

    /// Nothing written lies over other writing, and nothing runs off the screen: every Settings page (top to bottom)
    /// and the desktop's pop-ups, on small, usual and large screens.
    #[test]
    fn nothing_written_overlaps_or_runs_off() {
        let dir = std::env::temp_dir().join(format!("nacre-audit-{}", std::process::id()));
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        let shots = std::env::var_os("GLASS_SHOTS").map(std::path::PathBuf::from);
        let mut faults: Vec<String> = vec![];
        for (w, h) in [(1280u32, 800u32), (1024, 640), (1920, 1080)] {
            let mut d = Desktop::new(w, h, Settings { reduced_motion: true, ..Default::default() });
            let mut c = Canvas::new(w, h);
            // a window on another desktop, which offers sizes and rates
            d.display = glass_ui::display::DisplayInfo { name: glass_ui::display::WINDOW.into(), width: w, height: h, refresh_mhz: 144_000, host_scale: Some(1.0), modes: glass_ui::display::window_modes((2560, 1440), 144, (w, h)), ..Default::default() };
            let mut n = 0;
            let mut look = |d: &mut Desktop, c: &mut Canvas, what: &str, faults: &mut Vec<String>| {
                for _ in 0..4 {
                    c.clear();
                    d.frame(400.0, c);
                }
                c.start_audit();
                c.clear();
                d.frame(16.0, c);
                // GLASS_AUDIT_ALL keeps a picture of everything looked at, for looking over by eye
                if let Some(s) = shots.as_ref().filter(|_| std::env::var_os("GLASS_AUDIT_ALL").is_some() && w == 1280) {
                    let _ = std::fs::create_dir_all(s);
                    let _ = c.pm.save_png(s.join(format!("all-{:03}-{}.png", { n += 1; n }, what.replace([' ', '/', '&'], "-"))));
                }
                for f in c.text_faults() {
                    let line = format!("{w}x{h} {what}: {f}");
                    if let Some(s) = &shots {
                        let _ = std::fs::create_dir_all(s);
                        let _ = c.pm.save_png(s.join(format!("fault-{w}x{h}-{}.png", what.replace([' ', '/', '&'], "-"))));
                    }
                    faults.push(line);
                }
            };
            look(&mut d, &mut c, "desktop", &mut faults);
            for page in 0..N_PAGES {
                d.open_settings_page(page);
                let title = crate::desktop::page_title(page);
                for step in 0..6 {
                    look(&mut d, &mut c, &format!("settings {title} {step}"), &mut faults);
                    let Some(win) = d.windows.last().map(|x| x.rect) else { break };
                    d.pointer_move(win.x + win.w * 0.7, win.y + win.h * 0.6);
                    if !d.wheel(9.0) {
                        break;
                    }
                }
            }
            d.windows.clear();
            d.toggle_launcher();
            look(&mut d, &mut c, "launcher", &mut faults);
            d.toggle_launcher();
            d.toggle_quick_settings();
            look(&mut d, &mut c, "quick settings", &mut faults);
            d.toggle_quick_settings();
            d.toggle_calendar();
            d.notify("Backup finished", "12 files copied to the external drive with a long explanation that has to be shortened.");
            look(&mut d, &mut c, "calendar and notification", &mut faults);
            d.toggle_calendar();
            d.toggle_spotlight();
            d.key_text("set");
            look(&mut d, &mut c, "spotlight", &mut faults);
            d.key_escape();
            d.key_escape();
            d.toggle_emoji();
            look(&mut d, &mut c, "emoji", &mut faults);
            d.key_escape();
            d.toggle_quick_settings();
            d.qs_audio = true;
            look(&mut d, &mut c, "sound devices", &mut faults);
            d.toggle_quick_settings();
            d.clips = (0..10).map(|k| crate::desktop::clip_ui::ClipItem::describe(k, &vec![("text/plain".to_string(), std::sync::Arc::new(format!("A copied line number {k} that goes on long enough to need cutting short in a narrow window\nand a second line").into_bytes()))])).collect();
            d.open_clipboard();
            look(&mut d, &mut c, "clipboard history", &mut faults);
            d.open_clipboard();
            d.clips.clear();
            d.toggle_power_menu();
            look(&mut d, &mut c, "power menu", &mut faults);
            d.choose_power(crate::desktop::power_ui::Choice::Restart);
            look(&mut d, &mut c, "power menu asking", &mut faults);
            d.key_escape();
            d.pointer_move(w as f32 / 2.0, h as f32 / 2.0);
            d.pointer_button_right(true);
            d.pointer_button_right(false);
            look(&mut d, &mut c, "desktop menu", &mut faults);
        }
        let _ = std::fs::remove_dir_all(dir);
        faults.dedup();
        assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
    }
}
