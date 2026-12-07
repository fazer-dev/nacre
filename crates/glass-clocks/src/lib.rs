//! Clocks: the time in other places, a stopwatch and a timer.
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// (name, zone) of the places that can be added.
pub const PLACES: &[(&str, &str)] = &[
    ("UTC", "UTC"), ("London", "Europe/London"), ("Lisbon", "Europe/Lisbon"), ("Paris", "Europe/Paris"), ("Berlin", "Europe/Berlin"),
    ("Madrid", "Europe/Madrid"), ("Rome", "Europe/Rome"), ("Athens", "Europe/Athens"), ("Kyiv", "Europe/Kyiv"), ("Istanbul", "Europe/Istanbul"),
    ("Moscow", "Europe/Moscow"), ("Cairo", "Africa/Cairo"), ("Lagos", "Africa/Lagos"), ("Johannesburg", "Africa/Johannesburg"),
    ("Tel Aviv", "Asia/Jerusalem"), ("Tehran", "Asia/Tehran"), ("Dubai", "Asia/Dubai"), ("Karachi", "Asia/Karachi"), ("Delhi", "Asia/Kolkata"),
    ("Dhaka", "Asia/Dhaka"), ("Bangkok", "Asia/Bangkok"), ("Jakarta", "Asia/Jakarta"), ("Singapore", "Asia/Singapore"), ("Manila", "Asia/Manila"),
    ("Hong Kong", "Asia/Hong_Kong"), ("Shanghai", "Asia/Shanghai"), ("Seoul", "Asia/Seoul"), ("Tokyo", "Asia/Tokyo"), ("Sydney", "Australia/Sydney"),
    ("Auckland", "Pacific/Auckland"), ("Honolulu", "Pacific/Honolulu"), ("Anchorage", "America/Anchorage"), ("Los Angeles", "America/Los_Angeles"),
    ("Vancouver", "America/Vancouver"), ("Denver", "America/Denver"), ("Chicago", "America/Chicago"), ("Mexico City", "America/Mexico_City"),
    ("New York", "America/New_York"), ("Toronto", "America/Toronto"), ("São Paulo", "America/Sao_Paulo"), ("Buenos Aires", "America/Argentina/Buenos_Aires"),
];
const PRESETS: [(u64, &str); 5] = [(60, "1 min"), (300, "5 min"), (600, "10 min"), (900, "15 min"), (1800, "30 min")];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    World,
    Stopwatch,
    Timer,
}

/// "21:05 Sun" for a zone, from the system's own time zone data.
pub fn time_in(zone: &str) -> String {
    std::process::Command::new("date").env("TZ", zone).arg("+%H:%M %a").output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_else(|| "?".into())
}

/// "01:02.03" or "1:02:03.04".
pub fn stopwatch_text(d: Duration) -> String {
    let cs = d.as_millis() / 10;
    let (h, m, s, c) = (cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100);
    if h > 0 { format!("{h}:{m:02}:{s:02}.{c:02}") } else { format!("{m:02}:{s:02}.{c:02}") }
}
/// "04:59" for the seconds left (rounded up, as a timer shows them).
pub fn timer_text(left: Duration) -> String {
    let s = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

fn saved_path() -> PathBuf {
    glass_ui::settings::config_dir().join("clocks.json")
}

pub struct App {
    pub tab: Tab,
    /// Zones shown on the World tab.
    pub zones: Vec<String>,
    pub times: HashMap<String, String>,
    adding: bool,
    // stopwatch
    pub sw_elapsed: Duration,
    sw_since: Option<Instant>,
    pub laps: Vec<Duration>,
    // timer
    pub timer_total: Duration,
    pub timer_left: Duration,
    timer_since: Option<(Instant, Duration)>,
    pub rang: bool,
    fetch: Option<Receiver<HashMap<String, String>>>,
    last_fetch: Instant,
    /// How a zone's time is found (the system's own, unless a test says otherwise).
    clock: fn(&str) -> String,
    hits: Vec<(String, Rect)>,
    mouse: (f32, f32),
    tokens: Tokens,
    requests: Vec<Request>,
}

impl Default for App {
    fn default() -> App {
        App::new()
    }
}

impl App {
    pub fn new() -> App {
        let zones: Vec<String> = std::fs::read(saved_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| vec!["UTC".into(), "Europe/London".into(), "Asia/Tokyo".into(), "America/New_York".into()]);
        App {
            tab: Tab::World,
            zones,
            times: HashMap::new(),
            adding: false,
            sw_elapsed: Duration::ZERO,
            sw_since: None,
            laps: vec![],
            timer_total: Duration::from_secs(300),
            timer_left: Duration::from_secs(300),
            timer_since: None,
            rang: false,
            fetch: None,
            last_fetch: Instant::now() - Duration::from_secs(60),
            clock: time_in,
            hits: vec![],
            mouse: (-1.0, -1.0),
            tokens: Tokens::from_settings(&Settings::default()),
            requests: vec![],
        }
    }
    pub fn with_clock(mut self, clock: fn(&str) -> String) -> App {
        self.clock = clock;
        self
    }
    fn save(&self) {
        let _ = std::fs::create_dir_all(saved_path().parent().unwrap_or(&PathBuf::from(".")));
        let _ = std::fs::write(saved_path(), serde_json::to_vec(&self.zones).unwrap_or_default());
    }
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| h.1)
    }
    fn running_sw(&self) -> Duration {
        self.sw_elapsed + self.sw_since.map_or(Duration::ZERO, |s| s.elapsed())
    }
    pub fn stopwatch(&self) -> Duration {
        self.running_sw()
    }
    pub fn press_on(&mut self, hit: &str) {
        let (kind, rest) = hit.split_once(':').unwrap_or((hit, ""));
        match kind {
            "tab" => (self.tab, self.adding) = (match rest { "world" => Tab::World, "stopwatch" => Tab::Stopwatch, _ => Tab::Timer }, false),
            "add" => self.adding = !self.adding,
            "place" => {
                if let Some(z) = rest.parse::<usize>().ok().and_then(|i| PLACES.get(i)) {
                    if !self.zones.iter().any(|x| x == z.1) {
                        self.zones.push(z.1.to_string());
                        self.save();
                        self.last_fetch = Instant::now() - Duration::from_secs(60);
                    }
                }
                self.adding = false;
            }
            "remove" => {
                if let Some(i) = rest.parse::<usize>().ok().filter(|i| *i < self.zones.len()) {
                    self.zones.remove(i);
                    self.save();
                }
            }
            "sw-go" => match self.sw_since.take() {
                Some(s) => self.sw_elapsed += s.elapsed(),
                None => self.sw_since = Some(Instant::now()),
            },
            "sw-lap" => {
                if self.sw_since.is_some() {
                    self.laps.push(self.running_sw());
                }
            }
            "sw-reset" => (self.sw_elapsed, self.sw_since, self.laps) = (Duration::ZERO, None, vec![]),
            "preset" => {
                if let Some((s, _)) = rest.parse::<usize>().ok().and_then(|i| PRESETS.get(i)) {
                    (self.timer_total, self.timer_left, self.timer_since, self.rang) = (Duration::from_secs(*s), Duration::from_secs(*s), None, false);
                }
            }
            "plus" => {
                self.timer_total += Duration::from_secs(60);
                self.timer_left += Duration::from_secs(60);
                self.rang = false;
                if let Some((_, from)) = self.timer_since.as_mut() {
                    *from += Duration::from_secs(60);
                }
            }
            "timer-go" => match self.timer_since.take() {
                Some((since, from)) => self.timer_left = from.saturating_sub(since.elapsed()),
                None => {
                    if self.timer_left.is_zero() {
                        self.timer_left = self.timer_total;
                    }
                    self.rang = false;
                    self.timer_since = Some((Instant::now(), self.timer_left));
                }
            },
            "timer-reset" => (self.timer_left, self.timer_since, self.rang) = (self.timer_total, None, false),
            _ => {}
        }
    }
    /// The seconds still on the timer, and a ring when it reaches zero.
    pub fn timer_now(&mut self) -> Duration {
        if let Some((since, from)) = self.timer_since {
            let left = from.saturating_sub(since.elapsed());
            if left.is_zero() {
                (self.timer_left, self.timer_since) = (Duration::ZERO, None);
                self.rang = true;
                self.requests.push(Request::Spawn(vec!["notify-send".into(), "-a".into(), "Clocks".into(), "Timer".into(), format!("{} is up", timer_text(self.timer_total))]));
                glass_ui::sound::cue(glass_ui::sound::Sfx::Notify);
            }
            return left;
        }
        self.timer_left
    }
    fn button(&mut self, c: &mut Canvas, hit: &str, r: Rect, label: &str, primary: bool) {
        let t = self.tokens.clone();
        c.cursor_area(r, "pointer");
        c.fill_rrect(r, 12.0, if primary { t.accent } else if r.contains(self.mouse.0, self.mouse.1) { t.control_hover } else { t.control_fill });
        let label = c.ellipsize(label, 14.0, true, r.w - 12.0);
        let w = c.text_width(&label, 14.0, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 5.0, &label, 14.0, true, if primary { t.accent_text } else { t.text });
        self.hits.push((hit.into(), r));
    }
    fn draw(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let (w, h) = c.logical_size();
        self.hits.clear();
        let x = 24.0;
        for (i, (tab, name)) in [(Tab::World, "World"), (Tab::Stopwatch, "Stopwatch"), (Tab::Timer, "Timer")].into_iter().enumerate() {
            let r = Rect::new(x + i as f32 * 118.0, 20.0, 110.0, 34.0);
            self.button(c, &format!("tab:{}", name.to_lowercase()), r, name, self.tab == tab);
        }
        let body = Rect::new(x, 72.0, w - 2.0 * x, h - 72.0 - 20.0);
        match self.tab {
            Tab::World => {
                let add = Rect::new(w - x - 120.0, 20.0, 120.0, 34.0);
                self.button(c, "add", add, if self.adding { "Close" } else { "Add a place" }, false);
                if self.adding {
                    let cols = 2;
                    let (cw, ch) = ((body.w - 8.0) / cols as f32, 34.0);
                    for (i, (name, zone)) in PLACES.iter().enumerate() {
                        let r = Rect::new(body.x + (i % cols) as f32 * (cw + 8.0), body.y + (i / cols) as f32 * (ch + 6.0), cw, ch);
                        if r.bottom() > body.bottom() {
                            break;
                        }
                        let have = self.zones.iter().any(|z| z == zone);
                        c.fill_rrect(r, 10.0, t.wash(if have { 10 } else if r.contains(self.mouse.0, self.mouse.1) { 30 } else { 18 }));
                        c.cursor_area(r, "pointer");
                        let label = format!("{name}{}", if have { "  ✓" } else { "" });
                        c.text(r.x + 14.0, r.y + 22.0, &label, 14.0, false, if have { t.text_dim } else { t.text });
                        self.hits.push((format!("place:{i}"), r));
                    }
                } else {
                    for (i, zone) in self.zones.clone().iter().enumerate() {
                        let r = Rect::new(body.x, body.y + i as f32 * 64.0, body.w, 56.0);
                        if r.bottom() > body.bottom() {
                            break;
                        }
                        c.fill_rrect(r, 14.0, t.wash(16));
                        let name = PLACES.iter().find(|p| p.1 == zone).map_or(zone.as_str(), |p| p.0);
                        c.text(r.x + 18.0, r.y + 25.0, name, 16.0, true, t.text);
                        c.text(r.x + 18.0, r.y + 44.0, zone, 11.5, false, t.text_dim);
                        let time = self.times.get(zone).cloned().unwrap_or_else(|| "…".into());
                        let tw = c.text_width(&time, 24.0, false);
                        c.text(r.right() - 60.0 - tw, r.y + 36.0, &time, 24.0, false, t.text);
                        let rm = Rect::new(r.right() - 44.0, r.y + 14.0, 30.0, 28.0);
                        self.button(c, &format!("remove:{i}"), rm, "✕", false);
                    }
                    if self.zones.is_empty() {
                        c.text(body.x + 4.0, body.y + 30.0, "Add a place to see its time.", 14.0, false, t.text_dim);
                    }
                }
            }
            Tab::Stopwatch => {
                let text = stopwatch_text(self.running_sw());
                let tw = c.text_width(&text, 56.0, false);
                c.text(body.x + (body.w - tw) / 2.0, body.y + 90.0, &text, 56.0, false, t.text);
                let running = self.sw_since.is_some();
                let y = body.y + 130.0;
                let bw = (body.w - 16.0) / 3.0;
                self.button(c, "sw-reset", Rect::new(body.x, y, bw, 44.0), "Reset", false);
                self.button(c, "sw-lap", Rect::new(body.x + bw + 8.0, y, bw, 44.0), "Lap", false);
                self.button(c, "sw-go", Rect::new(body.x + 2.0 * (bw + 8.0), y, bw, 44.0), if running { "Stop" } else { "Start" }, true);
                for (i, lap) in self.laps.iter().enumerate().rev().take(8).enumerate().map(|(n, (i, l))| (n, (i, *l))) {
                    let (idx, d) = lap;
                    let prev = if idx == 0 { Duration::ZERO } else { self.laps[idx - 1] };
                    let ly = y + 70.0 + i as f32 * 30.0;
                    c.text(body.x + 8.0, ly, &format!("Lap {}", idx + 1), 14.0, false, t.text_dim);
                    let split = stopwatch_text(d - prev);
                    let sw = c.text_width(&split, 14.0, false);
                    c.text(body.right() - 8.0 - sw, ly, &split, 14.0, false, t.text);
                }
            }
            Tab::Timer => {
                let left = self.timer_now();
                let text = timer_text(left);
                let tw = c.text_width(&text, 64.0, false);
                c.text(body.x + (body.w - tw) / 2.0, body.y + 100.0, &text, 64.0, false, if self.rang { t.danger } else { t.text });
                if self.rang {
                    let m = "Time is up";
                    let mw = c.text_width(m, 16.0, true);
                    c.text(body.x + (body.w - mw) / 2.0, body.y + 132.0, m, 16.0, true, t.danger);
                }
                let bw = (body.w - 4.0 * 8.0) / 5.0;
                for (i, (_, label)) in PRESETS.iter().enumerate() {
                    self.button(c, &format!("preset:{i}"), Rect::new(body.x + i as f32 * (bw + 8.0), body.y + 160.0, bw, 36.0), label, false);
                }
                let y = body.y + 216.0;
                let bw = (body.w - 16.0) / 3.0;
                self.button(c, "timer-reset", Rect::new(body.x, y, bw, 44.0), "Reset", false);
                self.button(c, "plus", Rect::new(body.x + bw + 8.0, y, bw, 44.0), "+ 1 min", false);
                self.button(c, "timer-go", Rect::new(body.x + 2.0 * (bw + 8.0), y, bw, 44.0), if self.timer_since.is_some() { "Pause" } else { "Start" }, true);
            }
        }
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-clocks"
    }
    fn title(&self) -> String {
        "Clocks".into()
    }
    fn initial_size(&self) -> (f32, f32) {
        (520.0, 520.0)
    }
    fn theme(&mut self, settings: &Settings) {
        self.tokens = Tokens::from_settings(settings);
    }
    fn render(&mut self, c: &mut Canvas) {
        c.clear();
        self.draw(c);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
    }
    fn press(&mut self, button: Button, x: f32, y: f32, _mods: Mods) {
        if button != Button::Left {
            return;
        }
        if let Some(h) = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone()) {
            self.press_on(&h);
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {}
    fn wheel(&mut self, _lines: f32, _sideways: f32, _mods: Mods) {}
    fn key(&mut self, key: Key, _mods: Mods) {
        match (self.tab, key) {
            (Tab::Stopwatch, Key::Char(' ') | Key::Enter) => self.press_on("sw-go"),
            (Tab::Stopwatch, Key::Char('l')) => self.press_on("sw-lap"),
            (Tab::Timer, Key::Char(' ') | Key::Enter) => self.press_on("timer-go"),
            (_, Key::Char('1')) => self.press_on("tab:world"),
            (_, Key::Char('2')) => self.press_on("tab:stopwatch"),
            (_, Key::Char('3')) => self.press_on("tab:timer"),
            _ => {}
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let mut changed = false;
        if let Some(rx) = &self.fetch {
            if let Ok(times) = rx.try_recv() {
                self.times = times;
                self.fetch = None;
                changed = true;
            }
        }
        if self.tab == Tab::World && self.fetch.is_none() && self.last_fetch.elapsed() > Duration::from_secs(20) {
            self.last_fetch = Instant::now();
            let (zones, clock) = (self.zones.clone(), self.clock);
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(zones.iter().map(|z| (z.clone(), clock(z))).collect());
            });
            self.fetch = Some(rx);
        }
        let ticking = (self.tab == Tab::Stopwatch && self.sw_since.is_some()) || (self.tab == Tab::Timer && self.timer_since.is_some());
        if self.timer_since.is_some() && self.tab != Tab::Timer {
            self.timer_now();
        }
        (changed || ticking, Duration::from_millis(if ticking { 33 } else if self.fetch.is_some() { 60 } else { 500 }))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fake(zone: &str) -> String {
        format!("00:00 {zone}")
    }
    #[test]
    fn the_stopwatch_and_timer_count_and_the_world_shows_places() {
        let d = std::env::temp_dir().join(format!("nacre-clocks-{}", std::process::id()));
        // SAFETY: the one test of this program
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &d) };
        let mut a = App::new().with_clock(fake);
        let mut c = Canvas::new(520, 520);
        a.render(&mut c);
        let end = Instant::now() + Duration::from_secs(5);
        while a.times.is_empty() {
            a.tick();
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(a.times["Asia/Tokyo"], "00:00 Asia/Tokyo");
        a.press_on("add");
        a.render(&mut c);
        a.press_on("place:3");
        assert_eq!(a.zones.last().map(String::as_str), Some("Europe/Paris"));
        a.press_on("remove:0");
        assert!(!a.zones.iter().any(|z| z == "UTC"), "removed");
        // the zones are kept
        assert!(App::new().zones.contains(&"Europe/Paris".to_string()));
        // stopwatch
        a.press_on("tab:stopwatch");
        a.press_on("sw-go");
        std::thread::sleep(Duration::from_millis(60));
        a.press_on("sw-lap");
        a.press_on("sw-go");
        let stopped = a.stopwatch();
        assert!(stopped >= Duration::from_millis(60) && a.laps.len() == 1);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(a.stopwatch(), stopped, "stopped means stopped");
        a.press_on("sw-reset");
        assert!(a.stopwatch().is_zero() && a.laps.is_empty());
        assert_eq!(stopwatch_text(Duration::from_millis(61_230)), "01:01.23");
        assert_eq!(stopwatch_text(Duration::from_millis(3_661_000)), "1:01:01.00");
        // timer
        a.press_on("tab:timer");
        a.press_on("preset:0");
        assert_eq!(timer_text(a.timer_left), "01:00");
        assert_eq!(timer_text(Duration::from_millis(59_100)), "01:00", "rounded up");
        a.timer_total = Duration::from_millis(50);
        a.timer_left = Duration::from_millis(50);
        a.press_on("timer-go");
        std::thread::sleep(Duration::from_millis(80));
        a.timer_now();
        assert!(a.rang && a.timer_left.is_zero());
        assert!(a.requests().iter().any(|r| matches!(r, Request::Spawn(v) if v[0] == "notify-send")), "it says so");
        a.render(&mut c);
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            a.press_on("tab:world");
            a.render(&mut c);
            c.pm.save_png(std::path::Path::new(&dir).join("clocks.png")).ok();
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
