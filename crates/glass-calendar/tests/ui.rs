//! The calendar driven like a person would, without a display.
use chrono::{Datelike, Duration, NaiveDate, Timelike};
use glass_app::{Button, Program, Request};
use glass_calendar::model::{from_local, Calendar, Event, Repeat, When, LOCAL};
use glass_calendar::store::{new_id, Store};
use glass_calendar::{App, Dialog, Field, View, HOUR};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Settings};
use std::path::{Path, PathBuf};

const NONE: Mods = Mods { ctrl: false, shift: false, alt: false };
const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };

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
        let mut a = App::new(store, None);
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
    c.a.lock().data.calendars.push(Calendar { id: "work".into(), name: "Work".into(), color: [230, 124, 115], visible: true });
    c.a.lock().data.calendars.push(Calendar { id: "birthdays:x".into(), name: "Birthdays".into(), color: [51, 182, 121], visible: true });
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
    assert!(c.a.control("new").is_some(), "reachable without the side bar");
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

/// A file written by the version that could sync with Google still opens: its extra fields are ignored.
#[test]
fn an_older_calendar_file_opens() {
    let dir = std::env::temp_dir().join(format!("glass-calui-{}-older", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("events.json");
    std::fs::write(&file, r#"{"calendars":[{"id":"local","name":"On this computer","color":[1,2,3],"google":false,"writable":true,"visible":true,"primary":false}],
        "events":[{"id":"abc","calendar":"local","title":"Dentist","start":{"Date":"2026-12-01"},"end":{"Date":"2026-12-02"},"pending":"No","revision":3,"etag":null}],
        "removed":[],"sync_tokens":{},"last_sync":null}"#).unwrap();
    let (store, problem) = Store::open(file);
    assert_eq!(problem, None);
    assert_eq!((store.data.events.len(), store.data.events[0].title.as_str()), (1, "Dentist"));
    let _ = std::fs::remove_dir_all(dir);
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
                let usable: Vec<&String> = names.iter().collect();
                let (x, y) = if !usable.is_empty() && rnd(3) > 0 {
                    let r = c.a.control(usable[rnd(usable.len())]).unwrap();
                    (r.x + rnd(r.w.max(1.0) as usize) as f32, r.y + rnd(r.h.max(1.0) as usize) as f32)
                } else {
                    (rnd(900) as f32, rnd(600) as f32)
                };
                {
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

#[test]
fn a_click_moves_the_cursor_in_the_form() {
    let mut c = Cal::new("cursor", 1100, 740);
    c.a.select(friday());
    c.draw();
    c.ch('n');
    c.typed("abcdef");
    let x_in = |c: &mut Cal, name: &str, before: &str| {
        let r = c.rect(name);
        (r.x + 9.0 + c.c.text_width(before, 13.0, false), r.y + r.h / 2.0)
    };
    let (x, y) = x_in(&mut c, "field:title", "abc");
    c.click_at(x, y);
    c.ch('X');
    let (from, y) = x_in(&mut c, "field:title", "a");
    let (to, _) = x_in(&mut c, "field:title", "abcX");
    c.drag((from, y), (to, y));
    c.ch('-');
    // the second line of the description
    c.set_field("notes", "first line");
    c.key(Key::Enter, NONE);
    c.typed("second line");
    let r = c.rect("field:notes");
    let x = r.x + 9.0 + c.c.text_width("sec", 13.0, false);
    c.click_at(x, r.y + 18.0 + 18.0 - 5.0);
    c.ch('!');
    let Some(Dialog::Event(f)) = &c.a.dialog else { panic!("the form closed") };
    assert_eq!(f.title.text(), "a-def");
    assert_eq!(f.notes.text(), "first line\nsec!ond line");
}
