//! The power button in the taskbar's status area and its menu: lock, log out, sleep, hibernate, restart, the firmware's
//! settings and shut down. It belongs to the status area, not to the apps on the bar. A child module of `desktop`.
use super::*;
use crate::services::PowerAction;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Lock,
    LogOut,
    Sleep,
    Hibernate,
    Restart,
    Firmware,
    ShutDown,
}
impl Choice {
    pub fn label(self) -> &'static str {
        match self {
            Choice::Lock => "Lock",
            Choice::LogOut => "Log out",
            Choice::Sleep => "Sleep",
            Choice::Hibernate => "Hibernate",
            Choice::Restart => "Restart",
            Choice::Firmware => "Restart to firmware",
            Choice::ShutDown => "Shut down",
        }
    }
    /// Closes programs, so it takes a second press.
    pub fn asks(self) -> bool {
        matches!(self, Choice::LogOut | Choice::Restart | Choice::Firmware | Choice::ShutDown)
    }
    /// Which of the three groups it is listed in.
    fn group(self) -> u8 {
        match self {
            Choice::Lock | Choice::LogOut => 0,
            Choice::Sleep | Choice::Hibernate => 1,
            _ => 2,
        }
    }
}

/// How long a first press waits for the second.
const ASK_MS: f32 = 5000.0;
const ROW: f32 = 40.0;
const SPLIT: f32 = 11.0;
const WIDTH: f32 = 248.0;

#[derive(Default)]
pub struct PowerState {
    /// The row the keyboard is on.
    pub selected: Option<usize>,
    /// A choice pressed once, and when.
    pub armed: Option<(Choice, f32)>,
}

impl Desktop {
    /// What this computer offers, in order.
    pub fn power_choices(&self) -> Vec<Choice> {
        let mut v = vec![Choice::Lock, Choice::LogOut, Choice::Sleep];
        if self.sys.can_hibernate {
            v.push(Choice::Hibernate);
        }
        v.push(Choice::Restart);
        if self.sys.uefi {
            v.push(Choice::Firmware);
        }
        v.push(Choice::ShutDown);
        v
    }
    pub fn toggle_power_menu(&mut self) {
        let open = !self.power_open;
        self.qs_open = false;
        self.calendar_open = false;
        self.launcher_open = false;
        self.power_open = open;
        self.power_button = PowerState::default();
    }
    fn power_height(list: &[Choice]) -> f32 {
        let splits = list.windows(2).filter(|w| w[0].group() != w[1].group()).count() as f32;
        16.0 + list.len() as f32 * ROW + splits * SPLIT
    }
    /// The menu, beside the button on the side facing into the screen.
    pub fn power_menu_rect(&self) -> Rect {
        self.qs_anchor(WIDTH, Self::power_height(&self.power_choices()))
    }
    /// Where each row of the menu is.
    pub fn power_rows(&self) -> Vec<(Choice, Rect)> {
        let list = self.power_choices();
        let r = self.power_menu_rect();
        let mut y = r.y + 8.0;
        let mut out = vec![];
        for (i, &choice) in list.iter().enumerate() {
            if i > 0 && list[i - 1].group() != choice.group() {
                y += SPLIT;
            }
            out.push((choice, Rect::new(r.x + 8.0, y, r.w - 16.0, ROW)));
            y += ROW;
        }
        out
    }
    pub(super) fn power_move(&mut self, by: i32) {
        let n = self.power_choices().len() as i32;
        let next = match self.power_button.selected {
            Some(i) => (i as i32 + by).rem_euclid(n),
            None if by > 0 => 0,
            None => n - 1,
        };
        self.power_button.selected = Some(next as usize);
    }
    pub(super) fn power_enter(&mut self) {
        if let Some(choice) = self.power_button.selected.and_then(|i| self.power_choices().get(i).copied()) {
            self.choose_power(choice);
        }
    }
    /// A press on a row: done at once, or after a second press for what closes programs.
    pub fn choose_power(&mut self, choice: Choice) {
        let confirmed = self.power_button.armed.is_some_and(|(c, at)| c == choice && self.clock_ms - at <= ASK_MS);
        if choice.asks() && !confirmed {
            self.power_button.armed = Some((choice, self.clock_ms));
            return;
        }
        self.power_open = false;
        self.power_button = PowerState::default();
        match choice {
            Choice::Lock => self.lock_now(),
            Choice::LogOut => self.events.push(ShellEvent::Quit),
            Choice::Sleep => self.run_power(PowerAction::Suspend),
            Choice::Hibernate => self.run_power(PowerAction::Hibernate),
            Choice::Restart => self.run_power(PowerAction::Reboot),
            Choice::Firmware => self.run_power(PowerAction::Firmware),
            Choice::ShutDown => self.run_power(PowerAction::PowerOff),
        }
    }
    pub(super) fn draw_power_button(&mut self, c: &mut Canvas, round: f32) {
        if !self.settings.bar_power {
            return;
        }
        let t = self.tokens.clone();
        let r = self.power_rect();
        let hov = r.contains(self.ui.mx, self.ui.my);
        if self.power_open || hov {
            c.fill_rrect(r.inset(3.0), round, t.wash(if self.power_open { 46 } else { 26 }));
        }
        glyph(c, Choice::ShutDown, r.x + r.w / 2.0, r.y + r.h / 2.0, t.text);
    }
    pub(super) fn draw_power_popup(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let r = self.power_menu_rect();
        c.soft_shadow(r, 18.0, 22.0, 0.7);
        c.glass(r, t.rad(18.0), &t);
        if self.power_button.armed.is_some_and(|(_, at)| self.clock_ms - at > ASK_MS) {
            self.power_button.armed = None;
        }
        let mut pressed = None;
        let mut before = None;
        for (i, (choice, row)) in self.power_rows().into_iter().enumerate() {
            if before.is_some_and(|g| g != choice.group()) {
                c.fill_rrect(Rect::new(row.x + 8.0, row.y - SPLIT / 2.0 - 0.5, row.w - 16.0, 1.0), 0.0, t.wash(36));
            }
            before = Some(choice.group());
            let armed = self.power_button.armed.is_some_and(|(a, _)| a == choice);
            let hov = row.contains(self.ui.mx, self.ui.my);
            if armed {
                c.fill_rrect(row, 10.0, t.accent);
            } else if hov || self.power_button.selected == Some(i) {
                c.fill_rrect(row, 10.0, t.wash(30));
            }
            let ink = if armed { t.accent_text } else { t.text };
            glyph(c, choice, row.x + 20.0, row.y + row.h / 2.0, ink);
            let words = if armed { format!("Press again to {}", choice.label().to_lowercase()) } else { choice.label().to_string() };
            let words = c.ellipsize(&words, 14.0, armed, row.w - 52.0);
            c.text(row.x + 42.0, row.y + row.h / 2.0 + 5.0, &words, 14.0, armed, ink);
            if hov && self.ui.clicked {
                pressed = Some(choice);
            }
        }
        if let Some(choice) = pressed {
            self.ui.clicked = false;
            glass_ui::sound::cue(glass_ui::sound::Sfx::Tap);
            self.choose_power(choice);
        }
    }
}

/// A small line picture of each choice, centred on (x, y).
fn glyph(c: &mut Canvas, choice: Choice, x: f32, y: f32, ink: [u8; 4]) {
    const W: f32 = 1.8;
    let arc = |from: f32, to: f32, radius: f32| -> Vec<(f32, f32)> {
        (0..=24).map(|i| {
            let a = (from + (to - from) * i as f32 / 24.0).to_radians();
            (x + radius * a.cos(), y + radius * a.sin())
        }).collect()
    };
    match choice {
        Choice::Lock => {
            c.stroke_rrect(Rect::new(x - 6.0, y - 1.0, 12.0, 8.5), 2.0, W, ink);
            c.polyline(&[(x - 3.5, y - 1.0), (x - 3.5, y - 4.0), (x - 1.8, y - 6.4), (x + 1.8, y - 6.4), (x + 3.5, y - 4.0), (x + 3.5, y - 1.0)], W, ink);
        }
        Choice::LogOut => {
            c.polyline(&[(x + 1.0, y - 7.0), (x - 6.0, y - 7.0), (x - 6.0, y + 7.0), (x + 1.0, y + 7.0)], W, ink);
            c.polyline(&[(x - 2.0, y), (x + 7.0, y)], W, ink);
            c.polyline(&[(x + 3.5, y - 3.5), (x + 7.0, y), (x + 3.5, y + 3.5)], W, ink);
        }
        Choice::Sleep => {
            // a crescent: the long way round the outside, then back along a shallower curve
            let mut moon = arc(20.0, 290.0, 7.0);
            let (from, to) = (moon[moon.len() - 1], moon[0]);
            let pull = (x - 3.0, y + 3.0);
            moon.extend((1..=12).map(|i| {
                let t = i as f32 / 12.0;
                let mix = |a: f32, b: f32, k: f32| a * (1.0 - t) * (1.0 - t) + 2.0 * k * t * (1.0 - t) + b * t * t;
                (mix(from.0, to.0, pull.0), mix(from.1, to.1, pull.1))
            }));
            c.polyline(&moon, W, ink);
        }
        Choice::Hibernate => {
            for k in 0..3 {
                let a = (k as f32 * 60.0 + 90.0).to_radians();
                let (dx, dy) = (7.0 * a.cos(), 7.0 * a.sin());
                c.polyline(&[(x - dx, y - dy), (x + dx, y + dy)], W, ink);
            }
        }
        Choice::Restart => {
            // most of a circle, clockwise, with its arrow head at the top
            c.polyline(&arc(-35.0, 270.0, 6.5), W, ink);
            c.polyline(&[(x - 3.4, y - 9.6), (x, y - 6.5), (x - 3.4, y - 3.4)], W, ink);
        }
        Choice::Firmware => {
            c.stroke_rrect(Rect::new(x - 5.0, y - 5.0, 10.0, 10.0), 2.0, W, ink);
            for d in [-2.2f32, 2.2] {
                for (a, b) in [((x + d, y - 8.0), (x + d, y - 5.0)), ((x + d, y + 5.0), (x + d, y + 8.0)), ((x - 8.0, y + d), (x - 5.0, y + d)), ((x + 5.0, y + d), (x + 8.0, y + d))] {
                    c.polyline(&[a, b], 1.4, ink);
                }
            }
        }
        Choice::ShutDown => {
            c.polyline(&arc(-55.0, 235.0, 7.0), W, ink);
            c.polyline(&[(x, y - 8.5), (x, y - 1.0)], W, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{Cmd, FakeBackend, Services};
    use glass_ui::canvas::Canvas;
    use std::sync::{Arc, Mutex};

    fn run(d: &mut Desktop, c: &mut Canvas) {
        for _ in 0..3 {
            d.frame(40.0, c);
        }
    }
    fn click(d: &mut Desktop, c: &mut Canvas, r: Rect) {
        d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        run(d, c);
        d.pointer_button(true);
        d.frame(16.0, c);
        d.pointer_button(false);
        run(d, c);
    }
    fn row(d: &Desktop, choice: Choice) -> Rect {
        d.power_rows().into_iter().find(|x| x.0 == choice).unwrap().1
    }
    fn apart(a: Rect, b: Rect) -> bool {
        a.x >= b.right() - 0.5 || b.x >= a.right() - 0.5 || a.y >= b.bottom() - 0.5 || b.y >= a.bottom() - 0.5
    }

    #[test]
    fn the_power_button_lives_in_the_status_area_and_asks_before_closing_things() {
        let dir = std::env::temp_dir().join(format!("nacre-power-{}", std::process::id()));
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut fake = FakeBackend::new(log.clone());
        (fake.s.can_hibernate, fake.s.uefi) = (true, true);
        let mut d = Desktop::new(1280, 800, Settings { reduced_motion: true, ..Default::default() });
        d.attach_services(Services::start(Box::new(fake)));
        let mut c = Canvas::new(1280, 800);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !d.sys.uefi && std::time::Instant::now() < end {
            run(&mut d, &mut c);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let asked = || log.lock().unwrap().iter().filter(|c| matches!(c, Cmd::Power(_))).cloned().collect::<Vec<_>>();
        let wait = |n: usize| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while asked().len() < n && std::time::Instant::now() < end {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        // in every place and style of the bar: inside the status area, beside (not over) the clock and the status icons,
        // and not one of the apps on the bar
        for (style, pos) in [(0, 0), (0, 1), (0, 2), (0, 3), (1, 0), (2, 0), (3, 0), (4, 0)] {
            d.settings.apply_bar_style(style);
            d.settings.dock_pos = pos;
            run(&mut d, &mut c);
            let (p, tray, clock, status) = (d.power_rect(), d.tray_rect(), d.clock_rect(), d.qs_button_rect());
            let at = format!("style {style} side {pos}: power {p:?} tray {tray:?} clock {clock:?} status {status:?}");
            assert!(p.w >= 20.0 && p.x >= tray.x - 0.5 && p.right() <= tray.right() + 0.5 && p.y >= tray.y - 0.5 && p.bottom() <= tray.bottom() + 0.5, "{at}");
            assert!(apart(p, clock) && apart(p, status), "{at}");
            assert!((0..d.dock_slots().len()).all(|i| apart(p, d.dock_item(i))), "{at}");
            // a point of Quick Settings the menu does not cover: it must stay as it was
            run(&mut d, &mut c);
            let q = d.qs_rect();
            let beside = ((q.x + 12.0) as usize, (q.y + q.h / 2.0) as usize);
            let pixel = |c: &Canvas| c.pm.data()[(beside.1 * 1280 + beside.0) * 4..][..4].to_vec();
            let before = pixel(&c);
            click(&mut d, &mut c, p);
            assert!(d.power_open && !d.qs_open, "{at}");
            assert!(d.power_menu_rect().contains(beside.0 as f32, beside.1 as f32) || pixel(&c) == before, "only the power menu opens: {at}");
            let m = d.power_menu_rect();
            assert!(m.x >= 0.0 && m.y >= 0.0 && m.right() <= 1280.0 && m.bottom() <= 800.0, "{at} menu {m:?}");
            if let Ok(shots) = std::env::var("GLASS_SHOTS") {
                std::fs::create_dir_all(&shots).unwrap();
                c.save_png(&std::path::Path::new(&shots).join(format!("power-{style}-{pos}.png"))).unwrap();
            }
            click(&mut d, &mut c, p);
            assert!(!d.power_open, "the button closes it again: {at}");
        }
        d.settings.apply_bar_style(0);
        d.settings.dock_pos = 0;
        run(&mut d, &mut c);
        assert_eq!(d.power_choices().iter().map(|c| c.label()).collect::<Vec<_>>(), ["Lock", "Log out", "Sleep", "Hibernate", "Restart", "Restart to firmware", "Shut down"]);
        let button = d.power_rect();
        // restart asks: once does nothing
        click(&mut d, &mut c, button);
        let r = row(&d, Choice::Restart);
        click(&mut d, &mut c, r);
        assert!(d.power_open && asked().is_empty() && d.power_button.armed.is_some_and(|a| a.0 == Choice::Restart));
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            c.save_png(&std::path::Path::new(&shots).join("power-asking.png")).unwrap();
        }
        // another choice does not take over the confirmation
        let off = row(&d, Choice::ShutDown);
        click(&mut d, &mut c, off);
        assert!(asked().is_empty() && d.power_button.armed.is_some_and(|a| a.0 == Choice::ShutDown));
        click(&mut d, &mut c, off);
        wait(1);
        assert!(!d.power_open && asked() == [Cmd::Power(PowerAction::PowerOff)], "{:?}", asked());
        // a first press is forgotten after a while
        d.toggle_power_menu();
        d.choose_power(Choice::Restart);
        d.clock_ms += ASK_MS + 100.0;
        d.choose_power(Choice::Restart);
        assert!(d.power_open && asked().len() == 1);
        // a click elsewhere closes the menu and does nothing else
        run(&mut d, &mut c);
        click(&mut d, &mut c, Rect::new(300.0, 200.0, 10.0, 10.0));
        assert!(!d.power_open && asked().len() == 1);
        // sleep goes at once; keys work: down twice is Log out, which asks
        d.toggle_power_menu();
        let sleep = { run(&mut d, &mut c); row(&d, Choice::Sleep) };
        d.settings.lock_before_suspend = false;
        click(&mut d, &mut c, sleep);
        wait(2);
        assert_eq!(asked()[1], Cmd::Power(PowerAction::Suspend));
        d.toggle_power_menu();
        d.key_down();
        d.key_down();
        d.events.clear();
        d.key_enter();
        assert!(d.power_open && !d.events.iter().any(|e| matches!(e, ShellEvent::Quit)));
        d.key_enter();
        assert!(!d.power_open && d.events.iter().any(|e| matches!(e, ShellEvent::Quit)));
        d.toggle_power_menu();
        d.key_escape();
        assert!(!d.power_open);
        // other pop-ups take its place
        d.toggle_power_menu();
        d.toggle_quick_settings();
        assert!(!d.power_open && d.qs_open);
        d.toggle_power_menu();
        assert!(d.power_open && !d.qs_open);
        d.toggle_launcher();
        assert!(!d.power_open);
        d.toggle_launcher();
        // switched off in Settings, it takes no room
        let with = d.tray_rect().w;
        d.settings.bar_power = false;
        run(&mut d, &mut c);
        assert!(d.power_rect().w == 0.0 && d.tray_rect().w < with);
        let _ = std::fs::remove_dir_all(dir);
    }
}
