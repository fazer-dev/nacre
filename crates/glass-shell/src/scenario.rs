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
        Harness { d: Desktop::new(w, h, Settings::load()), c: Canvas::new(w, h), frame_ms: vec![], log: vec![], failures: 0 }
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
    s.shot(shots, "01-desktop.png");

    // --- launcher via dock ---
    let launcher_btn = center(s.d.dock_item(0));
    s.click(launcher_btn.0, launcher_btn.1);
    s.settle();
    s.check("dock launcher button opens launcher", s.d.launcher_open, format!("launcher_open={}", s.d.launcher_open));
    s.shot(shots, "02-launcher.png");
    s.type_str("not");
    let m = s.d.launcher_matches().len();
    s.check("launcher search filters apps", m == 1 && s.d.launcher_matches()[0].kind == AppKind::Notes, format!("query='{}' matches={m}", s.d.query));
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
    let b = center(sidebar_item(content, 1));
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
    let b = center(sidebar_item(content, 2));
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
    let b = center(sidebar_item(content, 3));
    s.click(b.0, b.1);
    s.settle();
    let sl = glass_slider(pc, 0);
    s.drag((sl.x + sl.w * 0.6, sl.y + 13.0), (sl.x + sl.w, sl.y + 13.0));
    s.settle();
    s.check("refraction slider persists", s.d.settings.refraction > 0.95 && (Settings::load().refraction - s.d.settings.refraction).abs() < 0.01, format!("refraction={:.2}", s.d.settings.refraction));
    let sl = glass_slider(pc, 1);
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
    let b = center(sidebar_item(content, 0));
    s.click(b.0, b.1);
    s.settle();
}

#[cfg(test)]
mod tests {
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
