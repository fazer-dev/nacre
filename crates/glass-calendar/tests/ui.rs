//! The calendar driven like a person would: no display and no network.
use chrono::{Datelike, Duration, NaiveDate, Timelike};
use glass_app::{Button, Program, Request};
use glass_calendar::google::{Account, Request as Http, Token, Transport};
use glass_calendar::model::{from_local, Calendar, Event, Repeat, When, LOCAL};
use glass_calendar::store::{new_id, Store};
use glass_calendar::{App, Dialog, Field, View, HOUR};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Settings};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const NONE: Mods = Mods { ctrl: false, shift: false, alt: false };
const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };

struct NoNetwork;
impl Transport for NoNetwork {
    fn send(&self, _: Http) -> Result<(u16, Vec<u8>), String> {
        Err("no network in this test".into())
    }
}
struct Cal {
    a: App,
    c: Canvas,
    dir: PathBuf,
}
impl Cal {
    fn new(tag: &str, w: u32, h: u32) -> Cal {
        let dir = std::env::temp_dir().join(format!("glass-calui-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (store, _) = Store::open(dir.join("events.json"));
        let mut a = App::new(store, Account { dir: dir.clone() }, Arc::new(NoNetwork), None);
        let mut s = Settings::default();
        s.theme = 1;
        s.opaque = true;
        s.clock_24h = false;
        a.theme(&s);
        let mut c = Cal { a, c: Canvas::new(w, h), dir };
        c.draw();
        c
    }
    fn draw(&mut self) {
        self.a.render(&mut self.c);
    }
    fn key(&mut self, k: Key, m: Mods) {
        self.a.key(k, m);
        self.draw();
    }
    fn ch(&mut self, c: char) {
        self.key(Key::Char(c), NONE);
    }
    fn typed(&mut self, s: &str) {
        for c in s.chars() {
            self.ch(c);
        }
    }
    fn rect(&self, name: &str) -> glass_ui::Rect {
        self.a.control(name).unwrap_or_else(|| panic!("no control {name}; have {:?}", self.a.controls("")))
    }
    fn click_at(&mut self, x: f32, y: f32) {
        self.a.pointer_move(x, y);
        self.draw();
        self.a.press(Button::Left, x, y, NONE);
        self.draw();
        self.a.release(Button::Left, x, y);
        self.draw();
    }
    fn click(&mut self, name: &str) {
        let r = self.rect(name);
        self.click_at(r.x + r.w / 2.0, r.y + r.h / 2.0);
    }
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.a.pointer_move(from.0, from.1);
        self.draw();
        self.a.press(Button::Left, from.0, from.1, NONE);
        self.draw();
        for i in 1..=5 {
            let t = i as f32 / 5.0;
            self.a.pointer_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.draw();
        }
        self.a.release(Button::Left, to.0, to.1);
        self.draw();
    }
    fn events(&self) -> Vec<Event> {
        let mut v = self.a.lock().data.events.clone();
        v.sort_by_key(|e| (e.start.local(), e.title.clone()));
        v
    }
    fn event(&self, title: &str) -> Event {
        self.events().into_iter().find(|e| e.title == title).unwrap_or_else(|| panic!("no event {title}"))
    }
    fn add(&mut self, cal: &str, title: &str, day: NaiveDate, h: u32, m: u32, minutes: i64) {
        let s = day.and_hms_opt(h, m, 0).unwrap();
        let mut e = Event::new(new_id(), cal, When::At(from_local(s)), When::At(from_local(s + Duration::minutes(minutes))));
        e.title = title.into();
        self.a.lock().put(e);
        self.draw();
    }
    fn chip(&self, title: &str) -> String {
        let e = self.event(title);
        self.a.controls("event:").into_iter().find(|n| n.ends_with(&e.id)).unwrap_or_else(|| panic!("{title} is not on screen"))
    }
    fn form_error(&self) -> Option<String> {
        match &self.a.dialog {
            Some(Dialog::Event(f)) => f.error.clone(),
            _ => None,
        }
    }
    fn set_field(&mut self, which: &str, text: &str) {
        self.click(&format!("field:{which}"));
        self.key(Key::Char('a'), CTRL);
        self.typed(text);
    }
    fn shot(&self, name: &str) {
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            self.c.save_png(&Path::new(&dir).join(name)).unwrap();
        }
    }
}
/// A Friday in the middle of a month, so the scenes look the same whatever today is.
fn friday() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 13).unwrap()
}

#[test]
fn making_editing_and_deleting_events() {
    let mut c = Cal::new("forms", 1100, 740);
    c.a.select(friday());
    c.draw();
    c.ch('n');
    assert!(matches!(c.a.dialog, Some(Dialog::Event(_))));
    c.typed("Dentist");
    c.set_field("starttime", "14:30");
    c.set_field("location", "High Street");
    c.shot("110-calendar-new-event.png");
    c.key(Key::Enter, NONE);
    assert!(c.a.dialog.is_none());
    let e = c.event("Dentist");
    assert_eq!((e.start.date(), e.start.local().hour(), e.start.local().minute()), (friday(), 14, 30));
    assert_eq!((e.end.local() - e.start.local()).num_minutes(), 60, "the end moved with the start");
    assert_eq!((e.location.as_str(), e.calendar.as_str()), ("High Street", LOCAL));
    // it is on disk
    assert!(std::fs::read_to_string(c.dir.join("events.json")).unwrap().contains("Dentist"));
    // open it from the month, change it, wrong input is explained
    let chip = c.chip("Dentist");
    c.click(&chip);
    c.set_field("endtime", "9am");
    c.key(Key::Enter, NONE);
    assert_eq!(c.form_error().as_deref(), Some("It ends before it starts"));
    c.set_field("startdate", "next week");
    c.click("save");
    assert!(c.form_error().unwrap().contains("start date"));
    c.set_field("startdate", "2026-11-16");
    c.set_field("starttime", "8");
    c.set_field("endtime", "9:15am");
    c.click("save");
    let e = c.event("Dentist");
    assert_eq!((e.start.date().day(), (e.end.local() - e.start.local()).num_minutes()), (16, 75));
    assert_eq!(c.events().len(), 1, "changed, not copied");
    // steppers and all-day
    c.ch('n');
    c.typed("Trip");
    c.click("allday");
    c.click("end:next");
    c.click("end:next");
    c.click("save");
    let e = c.event("Trip");
    assert!(e.all_day());
    assert_eq!((e.days().1 - e.days().0).num_days(), 2);
    // repeating: change, delete one, delete all
    c.a.select(friday());
    c.draw();
    c.ch('n');
    c.typed("Yoga");
    c.click("repeat");
    c.click("repeat");
    c.click("save");
    assert_eq!(c.event("Yoga").repeat, Repeat::Weekly);
    let all = c.a.controls("event:").into_iter().filter(|n| n.ends_with(&c.event("Yoga").id)).count();
    assert_eq!(all, 4, "13th, 20th, 27th and 4th of next month");
    let second = format!("event:2026-11-20:local:{}", c.event("Yoga").id);
    c.click(&second);
    c.set_field("title", "Yoga class");
    c.click("save");
    assert_eq!(c.event("Yoga class").start.date(), friday(), "the series still starts where it did");
    let second = format!("event:2026-11-20:local:{}", c.event("Yoga class").id);
    c.click(&second);
    c.click("delete");
    c.shot("111-calendar-delete-repeating.png");
    c.click("delete:one");
    assert_eq!(c.event("Yoga class").skipped, [friday() + Duration::days(7)]);
    assert!(!c.a.controls("event:").contains(&second));
    let first = format!("event:2026-11-13:local:{}", c.event("Yoga class").id);
    c.click(&first);
    c.click("delete");
    c.click("delete:every");
    assert!(!c.events().iter().any(|e| e.title.starts_with("Yoga")));
    // keyboard: pick the day's event and delete it
    c.a.select(NaiveDate::from_ymd_opt(2026, 11, 16).unwrap());
    c.draw();
    // all-day events come first (the trip), then the dentist
    c.key(Key::Tab, NONE);
    c.key(Key::Tab, NONE);
    c.key(Key::Delete, NONE);
    c.key(Key::Enter, NONE);
    assert!(!c.events().iter().any(|e| e.title == "Dentist"));
    // Escape leaves without saving
    c.ch('n');
    c.typed("never");
    c.key(Key::Escape, NONE);
    assert_eq!(c.events().len(), 1);
    // copy and paste in a field
    c.ch('n');
    c.a.paste(Some("Pasted title\nsecond line".into()));
    c.key(Key::Char('a'), CTRL);
    c.key(Key::Char('c'), CTRL);
    assert_eq!(c.a.requests(), [Request::Copy("Pasted title".into())]);
}

#[test]
fn views_dragging_and_screens() {
    let mut c = Cal::new("views", 1100, 740);
    c.a.lock().data.calendars.push(Calendar { id: "work".into(), name: "Work".into(), color: [230, 124, 115], google: false, writable: true, visible: true, primary: false });
    c.a.lock().data.calendars.push(Calendar { id: "birthdays:x".into(), name: "Birthdays".into(), color: [51, 182, 121], google: false, writable: true, visible: true, primary: false });
    c.a.select(friday());
    let d = friday();
    for (cal, title, day, h, m, len) in [
        (LOCAL, "Gym", d - Duration::days(9), 7, 0, 60),
        ("work", "Planning", d - Duration::days(4), 9, 0, 90),
        ("work", "Standup", d, 9, 30, 30),
        ("work", "Design review", d, 10, 0, 90),
        (LOCAL, "Lunch with Sam", d, 12, 30, 60),
        (LOCAL, "Call the bank", d, 10, 30, 45),
        ("work", "Release", d + Duration::days(5), 16, 0, 120),
        (LOCAL, "Film", d, 19, 30, 135),
        (LOCAL, "Packing", d + Duration::days(1), 11, 0, 60),
        ("work", "Retro", d + Duration::days(11), 15, 0, 60),
    ] {
        c.add(cal, title, day, h, m, len);
    }
    for (cal, title, from, days) in [("birthdays:x", "Mum's birthday", d + Duration::days(3), 1), (LOCAL, "Conference", d - Duration::days(1), 3), ("work", "Offsite", d + Duration::days(6), 4)] {
        let mut e = Event::new(new_id(), cal, When::Date(from), When::Date(from + Duration::days(days)));
        e.title = title.into();
        c.a.lock().put(e);
    }
    c.draw();
    c.shot("112-calendar-month.png");
    // a crowded day says how many are hidden, and opens the day
    assert!(c.a.controls("number:2026-11-13").len() >= 1);
    // calendars can be hidden
    let before = c.a.controls("event:").len();
    c.click("cal:work");
    assert!(c.a.controls("event:").len() < before);
    c.click("cal:work");
    // calendar ids with colons work
    let b = c.chip("Mum's birthday");
    c.click(&b);
    assert!(matches!(&c.a.dialog, Some(Dialog::Event(f)) if f.calendar == "birthdays:x"));
    c.key(Key::Escape, NONE);
    // navigation
    c.click("next");
    assert_eq!(c.a.selected.month(), 12);
    c.click("today");
    assert_eq!(c.a.selected, c.a.today);
    c.a.select(friday());
    c.ch('w');
    assert_eq!(c.a.view, View::Week);
    assert_eq!(c.a.range().0.weekday(), chrono::Weekday::Sun);
    c.shot("113-calendar-week.png");
    // drag out a new event on Thursday from 13:00 to 14:30
    let day = friday() - Duration::days(1);
    let slot = c.rect(&format!("slot:{day}"));
    let y = |h: f32, scroll: f32| slot.y + 5.0 + h * HOUR - scroll;
    let s = c.a.scroll;
    c.drag((slot.x + slot.w / 2.0, y(13.0, s) + 2.0), (slot.x + slot.w / 2.0, y(14.5, s)));
    c.typed("Workshop");
    c.key(Key::Enter, NONE);
    let e = c.event("Workshop");
    assert_eq!((e.start.local(), e.end.local()), (day.and_hms_opt(13, 0, 0).unwrap(), day.and_hms_opt(14, 30, 0).unwrap()));
    // move it to Wednesday, two hours later
    let r = c.rect(&c.chip("Workshop"));
    let target = c.rect(&format!("slot:{}", day - Duration::days(1)));
    let grab = (r.x + r.w / 2.0, r.y + 10.0);
    c.drag(grab, (target.x + target.w / 2.0, grab.1 + 2.0 * HOUR));
    let e = c.event("Workshop");
    assert_eq!((e.start.local(), (e.end.local() - e.start.local()).num_minutes()), ((day - Duration::days(1)).and_hms_opt(15, 0, 0).unwrap(), 90));
    // resize from the bottom edge
    let r = c.rect(&c.chip("Workshop"));
    c.drag((r.x + r.w / 2.0, r.bottom() - 3.0), (r.x + r.w / 2.0, r.bottom() + HOUR));
    let e = c.event("Workshop");
    assert_eq!((e.end.local() - e.start.local()).num_minutes(), 150, "{:?}", e.end.local());
    // a click without moving opens it
    let name = c.chip("Workshop");
    c.click(&name);
    assert!(matches!(c.a.dialog, Some(Dialog::Event(_))));
    c.shot("114-calendar-edit-event.png");
    c.key(Key::Escape, NONE);
    c.ch('d');
    c.a.select(friday());
    c.a.scroll = 8.0 * HOUR;
    c.draw();
    c.shot("115-calendar-day.png");
    // light and narrow
    let mut s = Settings::default();
    s.theme = 0;
    s.opaque = true;
    c.a.theme(&s);
    c.ch('m');
    c.shot("116-calendar-month-light.png");
    c.c = Canvas::new(520, 640);
    c.draw();
    assert!(c.a.control("new").is_some() && c.a.control("connect").is_some(), "reachable without the side bar");
    c.shot("117-calendar-narrow.png");
    for (w, h) in [(1, 1), (120, 90), (330, 260)] {
        c.c = Canvas::new(w, h);
        for view in ['m', 'w', 'd', 'n'] {
            c.ch(view);
            c.draw();
        }
        c.key(Key::Escape, NONE);
    }
}

#[test]
fn connecting_google_and_offline() {
    let mut c = Cal::new("google", 1100, 740);
    c.click("connect");
    assert!(matches!(c.a.dialog, Some(Dialog::Connect { .. })));
    let field = |c: &mut Cal, text: &str| {
        c.key(Key::Char('a'), CTRL);
        c.typed(text);
    };
    // helpful errors for the wrong files
    field(&mut c, "/nonexistent/file.json");
    c.key(Key::Enter, NONE);
    let error = |c: &Cal| match &c.a.dialog {
        Some(Dialog::Connect { error, .. }) => error.clone(),
        _ => None,
    };
    assert!(error(&c).unwrap().contains("Cannot open"));
    let web = c.dir.join("web.json");
    std::fs::write(&web, r#"{"web":{"client_id":"x"}}"#).unwrap();
    field(&mut c, &web.display().to_string());
    c.click("signin");
    assert!(error(&c).unwrap().contains("Desktop app"));
    c.shot("118-calendar-connect-wrong-file.png");
    // the right file: the browser is opened at Google's page; cancelling stops waiting
    let good = c.dir.join("client_secret_x.json");
    std::fs::write(&good, r#"{"installed":{"client_id":"abc.apps.googleusercontent.com","client_secret":"zzz"}}"#).unwrap();
    field(&mut c, &good.display().to_string());
    c.click("signin");
    assert!(c.a.signing_in());
    let mut opened = None;
    for _ in 0..100 {
        c.a.tick();
        if let Some(Request::Spawn(argv)) = c.a.requests().into_iter().next() {
            opened = Some(argv);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let argv = opened.expect("the browser is asked to open");
    assert!(argv[0] == "xdg-open" && argv[1].starts_with("https://accounts.google.com/o/oauth2/v2/auth?client_id=abc") && !argv[1].contains("zzz"), "{argv:?}");
    c.draw();
    c.shot("119-calendar-waiting-for-browser.png");
    c.click("copy-url");
    assert!(matches!(c.a.requests().as_slice(), [Request::Copy(u)] if u.starts_with("https://")));
    c.click("cancel");
    assert!(!c.a.signing_in() && c.a.dialog.is_none() && !c.a.connected());
    // signed in but offline: it says so, keeps changes, and does not hammer the network
    c.a.account.save_token(&Token { refresh_token: "r".into(), access_token: "a".into(), expires_at: 0 }).unwrap();
    c.a.lock().data.calendars.push(Calendar { id: "me@example.com".into(), name: "me@example.com".into(), color: [159, 225, 231], google: true, writable: true, visible: true, primary: true });
    c.draw();
    c.ch('n');
    c.typed("Offline meeting");
    c.key(Key::Enter, NONE);
    assert_eq!(c.event("Offline meeting").calendar, "me@example.com", "new events go to the main calendar");
    c.a.sync_now();
    for _ in 0..200 {
        c.a.tick();
        if !c.a.syncing() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(matches!(c.a.sync_error, Some(glass_calendar::google::Error::Offline(_))), "{:?}", c.a.sync_error);
    for _ in 0..20 {
        c.a.tick();
    }
    assert!(!c.a.syncing(), "the next try waits");
    c.draw();
    assert_eq!(c.a.lock().waiting(), 1);
    c.shot("120-calendar-offline.png");
    c.click("disconnect");
    c.click("disconnect:yes");
    assert!(!c.a.connected());
    assert_eq!(c.event("Offline meeting").calendar, LOCAL, "unsent work is kept");
}

#[test]
fn random_input_does_not_break_anything() {
    let mut seed = 0x1234_5678_9abc_def1u64;
    let mut rnd = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut c = Cal::new("random", 900, 600);
    let keys = [Key::Up, Key::Down, Key::Left, Key::Right, Key::Home, Key::End, Key::PageUp, Key::PageDown, Key::Enter, Key::Backspace, Key::Delete, Key::Escape, Key::Tab];
    let chars: Vec<char> = "ntmwd0123456789:- apm é漢".chars().collect();
    let _ = Field::Title;
    for step in 0..6000 {
        match rnd(10) {
            0..=2 => c.a.key(keys[rnd(keys.len())], Mods { shift: rnd(5) == 0, ctrl: rnd(8) == 0, alt: false }),
            3 | 4 => c.a.key(Key::Char(chars[rnd(chars.len())]), NONE),
            5..=8 => {
                c.draw();
                // mostly on controls, so dialogs and events get exercised
                let names = c.a.controls("");
                // connecting would start a real browser wait: leave it alone
                let usable: Vec<&String> = names.iter().filter(|n| !["connect", "signin", "console", "disconnect:yes", "sync"].contains(&n.as_str())).collect();
                let (x, y) = if !usable.is_empty() && rnd(3) > 0 {
                    let r = c.a.control(usable[rnd(usable.len())]).unwrap();
                    (r.x + rnd(r.w.max(1.0) as usize) as f32, r.y + rnd(r.h.max(1.0) as usize) as f32)
                } else {
                    (rnd(900) as f32, rnd(600) as f32)
                };
                let hit_forbidden = ["connect", "signin", "console", "disconnect:yes", "sync"].iter().any(|n| c.a.control(n).is_some_and(|r| r.contains(x, y)));
                if !hit_forbidden {
                    c.a.pointer_move(x, y);
                    c.a.press(Button::Left, x, y, NONE);
                    if rnd(3) == 0 {
                        c.draw();
                        c.a.pointer_move(rnd(1000) as f32 - 50.0, rnd(700) as f32 - 50.0);
                    }
                    c.a.release(Button::Left, x, y);
                }
            }
            _ => c.a.wheel(rnd(7) as f32 - 3.0, 0.0, NONE),
        }
        c.a.requests();
        if step % 3 == 0 {
            c.draw();
        }
        for e in &c.a.lock().data.events {
            assert!(e.end.local() >= e.start.local() || e.all_day(), "{e:?}");
        }
    }
}
