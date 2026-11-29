//! The Calendar application's state: what is shown and the forms.
use crate::model::{self, from_local, Event, Occurrence, Repeat, When, LOCAL};
use crate::store::{new_id, Store};
use chrono::{Datelike, Duration, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use glass_app::{Button, Program, Request};
use glass_ui::caret::Line;
use glass_ui::edit::{self, Editor, Key, Mods, Outcome};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Month,
    Week,
    Day,
}

/// Which occurrence is meant.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    pub calendar: String,
    pub id: String,
    pub day: NaiveDate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Title,
    StartDate,
    StartTime,
    EndDate,
    EndTime,
    Location,
    Notes,
}

pub struct Form {
    /// The event being changed (none: a new one).
    pub original: Option<Chosen>,
    pub title: Editor,
    pub start_date: Editor,
    pub start_time: Editor,
    pub end_date: Editor,
    pub end_time: Editor,
    pub location: Editor,
    pub notes: Editor,
    pub all_day: bool,
    pub calendar: String,
    pub repeat: Repeat,
    pub focus: Field,
    pub error: Option<String>,
    /// How long the event is, kept while the start is being retyped.
    length: Duration,
}
impl Form {
    pub fn field(&mut self, f: Field) -> &mut Editor {
        match f {
            Field::Title => &mut self.title,
            Field::StartDate => &mut self.start_date,
            Field::StartTime => &mut self.start_time,
            Field::EndDate => &mut self.end_date,
            Field::EndTime => &mut self.end_time,
            Field::Location => &mut self.location,
            Field::Notes => &mut self.notes,
        }
    }
    fn order(&self) -> Vec<Field> {
        use Field::*;
        if self.all_day { vec![Title, StartDate, EndDate, Location, Notes] } else { vec![Title, StartDate, StartTime, EndDate, EndTime, Location, Notes] }
    }
    /// The start and end typed, or what is wrong.
    pub fn times(&self) -> Result<(When, When), String> {
        let first = parse_date(self.start_date.text()).ok_or("The start date should look like 2026-11-27")?;
        let last = parse_date(self.end_date.text()).ok_or("The end date should look like 2026-11-27")?;
        if self.all_day {
            if last < first {
                return Err("It ends before it starts".into());
            }
            return Ok((When::Date(first), When::Date(last.succ_opt().ok_or("That date is too far off")?)));
        }
        let a = parse_time(self.start_time.text()).ok_or("The start time should look like 14:30 or 2:30pm")?;
        let b = parse_time(self.end_time.text()).ok_or("The end time should look like 15:00 or 3pm")?;
        let (a, b) = (first.and_time(a), last.and_time(b));
        if b < a {
            return Err("It ends before it starts".into());
        }
        Ok((When::At(from_local(a)), When::At(from_local(b))))
    }
}

pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    let mut parts = s.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 {
        return None;
    }
    NaiveDate::from_ymd_opt(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
}
pub fn parse_time(s: &str) -> Option<NaiveTime> {
    let s: String = s.trim().to_ascii_lowercase().chars().filter(|c| !c.is_whitespace() && *c != '.').collect();
    let (s, half) = match (s.strip_suffix("am"), s.strip_suffix("pm")) {
        (Some(r), _) => (r.to_string(), Some(false)),
        (_, Some(r)) => (r.to_string(), Some(true)),
        _ => (s, None),
    };
    let (h, m) = match s.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        Some(_) => return None,
        None => match s.len() {
            1 | 2 => (s.parse().ok()?, 0),
            // 930 and 1430
            3 | 4 if s.bytes().all(|b| b.is_ascii_digit()) => (s[..s.len() - 2].parse().ok()?, s[s.len() - 2..].parse().ok()?),
            _ => return None,
        },
    };
    let h = match half {
        Some(pm) if (1..=12).contains(&h) => h % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None => h,
    };
    NaiveTime::from_hms_opt(h, m, 0)
}

/// One line of a box as it was drawn: where it starts in the words, its baseline, and its letters.
#[derive(Clone)]
pub(crate) struct Row {
    pub start: usize,
    pub base: f32,
    pub line: Line,
}

pub fn field(text: &str) -> Editor {
    let mut e = Editor::new(text);
    e.auto_pairs = false;
    let n = e.text().len();
    e.select(n, n);
    e
}

pub enum Dialog {
    Event(Box<Form>),
    /// Delete one occurrence or all of them.
    Delete { what: Chosen, repeating: bool, title: String },
    Notes(Vec<String>),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Drag {
    /// Sweeping out a new event: the day and where the sweep began (minutes).
    New { day: NaiveDate, from: u32, to: u32 },
    /// Moving an event; `grab` is where within it the pointer holds (minutes).
    Move { event: usize, grab: i64, day: NaiveDate, start: i64, moved: bool, at: (f32, f32) },
    Resize { event: usize, day: NaiveDate, end: i64 },
}

pub struct App {
    pub store: Arc<Mutex<Store>>,
    pub view: View,
    pub selected: NaiveDate,
    pub today: NaiveDate,
    pub chosen: Option<Chosen>,
    pub dialog: Option<Dialog>,
    pub status: Option<(String, Instant)>,
    pub(crate) tokens: Tokens,
    pub h24: bool,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) mx: f32,
    pub(crate) my: f32,
    /// Scroll of the hours in week and day views.
    pub scroll: f32,
    pub(crate) drag: Option<Drag>,
    pub(crate) hits: Vec<(String, Rect)>,
    last_click: Option<(Instant, String)>,
    /// The event form's boxes as last drawn, a row for each visible line, so that a click lands where it was aimed.
    pub(crate) boxes: HashMap<&'static str, Vec<Row>>,
    /// A box being selected in with the pointer held down.
    pub(crate) in_box: Option<&'static str>,
    pressed_box: Option<(Instant, &'static str, usize)>,
    pub(crate) requests: Vec<Request>,
}

impl App {
    /// Put the cursor of a box of the event form where the pointer is.
    pub(crate) fn point_box(&mut self, name: &'static str, x: f32, y: f32, extend: bool) {
        let Some(rows) = self.boxes.get(name) else { return };
        let Some(row) = rows.iter().min_by(|a, b| (a.base - 5.0 - y).abs().total_cmp(&(b.base - 5.0 - y).abs())) else { return };
        let Some(Dialog::Event(f)) = &mut self.dialog else { return };
        let e = f.field(box_field(name));
        let end = e.text()[row.start.min(e.text().len())..].find('\n').map_or(e.text().len(), |i| row.start + i);
        let Some(words) = e.text().get(row.start..end) else { return };
        let at = row.start + row.line.at(words, x);
        let anchor = if extend { e.primary().anchor } else { at };
        e.select(anchor, at);
    }
    /// A press in a box: the cursor there, or the word when pressed twice.
    pub(crate) fn press_box(&mut self, name: &'static str, x: f32, y: f32, extend: bool) {
        let Some(Dialog::Event(f)) = &mut self.dialog else { return };
        f.focus = box_field(name);
        self.point_box(name, x, y, extend);
        let Some(Dialog::Event(f)) = &mut self.dialog else { return };
        let e = f.field(box_field(name));
        let at = e.primary().head;
        if !extend && self.pressed_box.is_some_and(|(t, n, p)| n == name && p == at && t.elapsed().as_millis() < 450) {
            e.select_word(at);
            self.pressed_box = None;
        } else {
            self.pressed_box = Some((Instant::now(), name, at));
            self.in_box = Some(name);
        }
    }
}
fn box_field(name: &str) -> Field {
    match name {
        "title" => Field::Title,
        "startdate" => Field::StartDate,
        "starttime" => Field::StartTime,
        "enddate" => Field::EndDate,
        "endtime" => Field::EndTime,
        "location" => Field::Location,
        _ => Field::Notes,
    }
}

impl App {
    pub fn new(store: Store, problem: Option<String>) -> App {
        let today = Local::now().date_naive();
        App { store: Arc::new(Mutex::new(store)), view: View::Month, selected: today, today, chosen: None, dialog: problem.map(|p| Dialog::Notes(vec![p])), status: None, tokens: Tokens::from_settings(&Settings::default()), h24: false, w: 1100.0, h: 740.0, mx: -1.0, my: -1.0, scroll: 7.0 * crate::view::HOUR, drag: None, hits: vec![], last_click: None, boxes: HashMap::new(), in_box: None, pressed_box: None, requests: vec![] }
    }
    pub fn lock(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn say(&mut self, s: impl Into<String>) {
        self.status = Some((s.into(), Instant::now()));
    }
    // ------------------------------------------------------------------ moving about
    /// The days the view shows.
    pub fn range(&self) -> (NaiveDate, NaiveDate) {
        let back = |d: NaiveDate| d - Duration::days(d.weekday().num_days_from_sunday().into());
        match self.view {
            View::Day => (self.selected, self.selected),
            View::Week => (back(self.selected), back(self.selected) + Duration::days(6)),
            View::Month => {
                let first = self.selected.with_day(1).unwrap_or(self.selected);
                let last = first.checked_add_months(Months::new(1)).and_then(|d| d.pred_opt()).unwrap_or(first);
                (back(first), back(last) + Duration::days(6))
            }
        }
    }
    pub fn select(&mut self, d: NaiveDate) {
        if (1900..=2200).contains(&d.year()) {
            self.selected = d;
            self.chosen = None;
        }
    }
    /// Forwards or back by one screenful.
    pub fn step(&mut self, by: i32) {
        let d = match self.view {
            View::Day => self.selected.checked_add_signed(Duration::days(by.into())),
            View::Week => self.selected.checked_add_signed(Duration::days(7 * i64::from(by))),
            View::Month => {
                if by >= 0 { self.selected.checked_add_months(Months::new(by as u32)) } else { self.selected.checked_sub_months(Months::new(-by as u32)) }
            }
        };
        if let Some(d) = d {
            self.select(d);
        }
    }
    /// What shows between two days, with calendar colours applied by the view.
    pub fn showing(&self, from: NaiveDate, to: NaiveDate) -> (Vec<Event>, Vec<Occurrence>) {
        let s = self.lock();
        let visible: std::collections::HashSet<&str> = s.data.calendars.iter().filter(|c| c.visible).map(|c| c.id.as_str()).collect();
        // only what could be shown is copied out
        let events: Vec<Event> = s.data.events.iter().filter(|e| visible.contains(e.calendar.as_str()) && (e.repeat != Repeat::Never || (e.days().1 >= from && e.days().0 <= to))).cloned().collect();
        let o = model::occurrences(&events, from, to, |_| true);
        (events, o)
    }

    // ------------------------------------------------------------------ the event form
    fn calendar_ids(&self) -> Vec<String> {
        self.lock().data.calendars.iter().map(|c| c.id.clone()).collect()
    }
    fn date_text(d: NaiveDate) -> String {
        d.format("%Y-%m-%d").to_string()
    }
    pub fn time_text(&self, t: NaiveDateTime) -> String {
        if self.h24 {
            t.format("%H:%M").to_string()
        } else {
            let (pm, h) = t.hour12();
            let half = if pm { "pm" } else { "am" };
            if t.minute() == 0 { format!("{h}{half}") } else { format!("{h}:{:02}{half}", t.minute()) }
        }
    }
    fn form(&self, start: NaiveDateTime, end: NaiveDateTime, all_day: bool) -> Form {
        let calendar = {
            let s = self.lock();
            s.data.calendars.iter().find(|c| c.visible).map_or(LOCAL.to_string(), |c| c.id.clone())
        };
        let last = if all_day { (end.date() - Duration::days(1)).max(start.date()) } else { end.date() };
        Form { length: end - start - if all_day { Duration::days(1) } else { Duration::zero() }, original: None, title: field(""), start_date: field(&Self::date_text(start.date())), start_time: field(&self.time_text(start)), end_date: field(&Self::date_text(last)), end_time: field(&self.time_text(end)), location: field(""), notes: field(""), all_day, calendar, repeat: Repeat::Never, focus: Field::Title, error: None }
    }
    /// A form for a new event from `start` to `end` (all-day: `end` is the day after the last).
    pub fn new_event(&mut self, start: NaiveDateTime, end: NaiveDateTime, all_day: bool) {
        self.dialog = Some(Dialog::Event(Box::new(self.form(start, end, all_day))));
    }
    /// The usual new event on the selected day: the next whole hour today, 9 o'clock on other days.
    pub fn new_on_selected(&mut self) {
        let now = Local::now().naive_local();
        let hour = if self.selected == self.today { (now.hour() + 1).min(23) } else { 9 };
        let start = self.selected.and_hms_opt(hour, 0, 0).expect("a whole hour");
        self.new_event(start, start + Duration::hours(1), false);
    }
    pub fn open_event(&mut self, what: Chosen) {
        let Some(event) = self.lock().event(&what.calendar, &what.id).cloned() else { return };
        // the occurrence that was clicked, not the first of the series
        let shift = if event.repeat == Repeat::Never { Duration::zero() } else { what.day - event.start.date() };
        let (start, end) = (event.start.local() + shift, event.end.local() + shift);
        let mut f = self.form(start, end, event.all_day());
        f.title = field(&event.title);
        f.location = field(&event.location);
        f.notes = field(&event.notes);
        f.calendar = event.calendar.clone();
        f.repeat = event.repeat;
        f.length = end - start - if event.all_day() { Duration::days(1) } else { Duration::zero() };
        f.original = Some(what.clone());
        self.chosen = Some(what);
        self.dialog = Some(Dialog::Event(Box::new(f)));
    }
    fn changed(&mut self) {
        let saved = self.lock().save();
        if let Err(e) = saved {
            self.say(e);
        }
    }
    /// Save the open form.
    pub fn save_form(&mut self) {
        let Some(Dialog::Event(f)) = &mut self.dialog else { return };
        let (mut start, mut end) = match f.times() {
            Ok(t) => t,
            Err(e) => {
                f.error = Some(e);
                return;
            }
        };
        let (title, location, notes, calendar, repeat, original) = (f.title.text().trim().to_string(), f.location.text().to_string(), f.notes.text().to_string(), f.calendar.clone(), f.repeat, f.original.clone());
        {
            let mut s = self.lock();
            let old = original.as_ref().and_then(|o| s.event(&o.calendar, &o.id).cloned());
            // changing a repeating event kept here moves the whole series by as much as this occurrence moved
            if let (Some(o), Some(old)) = (&original, &old) {
                if old.repeat != Repeat::Never && repeat != Repeat::Never {
                    let back = o.day - old.start.date();
                    let shift = |w: When| match w {
                        When::Date(d) => When::Date(d - back),
                        When::At(_) => When::At(from_local(w.local() - back)),
                    };
                    (start, end) = (shift(start), shift(end));
                }
            }
            let mut e = old.clone().unwrap_or_else(|| Event::new(new_id(), &calendar, start, end));
            (e.title, e.location, e.notes, e.start, e.end, e.repeat) = (title, location, notes, start, end, repeat);
            if old.as_ref().is_some_and(|o| o.start != start) {
                e.skipped.clear();
            }
            match &old {
                Some(old) if old.calendar != calendar => {
                    e.calendar = calendar;
                    s.move_to(&old.calendar, &old.id, e);
                }
                _ => s.put(e),
            }
        }
        self.selected = start.date();
        self.dialog = None;
        self.chosen = None;
        self.changed();
    }
    /// Ask before deleting.
    pub fn ask_delete(&mut self, what: Chosen) {
        let s = self.lock();
        let Some(e) = s.event(&what.calendar, &what.id) else { return };
        let (repeating, title) = (e.repeat != Repeat::Never, if e.title.is_empty() { "No title".to_string() } else { e.title.clone() });
        drop(s);
        self.dialog = Some(Dialog::Delete { what, repeating, title });
    }
    pub fn delete(&mut self, what: &Chosen, every: bool) {
        {
            let mut s = self.lock();
            let Some(e) = s.event(&what.calendar, &what.id).cloned() else { return };
            if e.repeat != Repeat::Never && !every {
                let mut e = e.clone();
                e.skipped.push(what.day);
                s.put(e);
            } else {
                s.remove(&e.calendar, &e.id);
            }
        }
        self.dialog = None;
        self.chosen = None;
        self.changed();
    }
    /// Save and schedule sending after a change made outside the form (dragging).
    pub(crate) fn after_change(&mut self) {
        self.changed();
    }
    pub fn toggle_calendar(&mut self, id: &str) {
        if let Some(c) = self.lock().data.calendars.iter_mut().find(|c| c.id == id) {
            c.visible = !c.visible;
        }
        let saved = self.lock().save();
        if let Err(e) = saved {
            self.say(e);
        }
    }

    // ------------------------------------------------------------------ keys
    fn form_key(&mut self, key: Key, m: Mods) {
        let Some(Dialog::Event(f)) = &mut self.dialog else { return };
        match key {
            Key::Escape => self.dialog = None,
            Key::Enter if m.ctrl || f.focus != Field::Notes => self.save_form(),
            Key::Tab => {
                let order = f.order();
                let i = order.iter().position(|&x| x == f.focus).unwrap_or(0);
                f.focus = order[(i + if m.shift { order.len() - 1 } else { 1 }) % order.len()];
                let focus = f.focus;
                if focus != Field::Notes {
                    f.field(focus).select_all();
                }
            }
            // Up and Down step dates and times
            Key::Up | Key::Down if matches!(f.focus, Field::StartDate | Field::EndDate | Field::StartTime | Field::EndTime) => {
                let which = f.focus;
                self.nudge(which, if key == Key::Up { 1 } else { -1 });
            }
            _ => {
                let focus = f.focus;
                let multi = focus == Field::Notes;
                if !multi && matches!(key, Key::Up | Key::Down | Key::Enter | Key::PageUp | Key::PageDown) {
                    return;
                }
                match edit::apply_key(f.field(focus), key, m, 4) {
                    Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                    Outcome::Paste => self.requests.push(Request::Paste),
                    _ => {}
                }
                self.keep_length(focus);
            }
        }
    }
    /// A date or time changed: a new start takes the end with it; a new end sets how long it is.
    fn keep_length(&mut self, changed: Field) {
        let Some(Dialog::Event(f)) = &self.dialog else { return };
        let all_day = f.all_day;
        let read = |date: &Editor, time: &Editor| {
            let day = parse_date(date.text())?;
            let time = if all_day { NaiveTime::MIN } else { parse_time(time.text())? };
            Some(day.and_time(time))
        };
        let (start, end) = (read(&f.start_date, &f.start_time), read(&f.end_date, &f.end_time));
        match changed {
            Field::EndDate | Field::EndTime => {
                if let (Some(a), Some(b)) = (start, end) {
                    if b >= a {
                        if let Some(Dialog::Event(f)) = &mut self.dialog {
                            f.length = b - a;
                        }
                    }
                }
            }
            Field::StartDate | Field::StartTime => {
                let Some(new_end) = start.and_then(|a| a.checked_add_signed(f.length)) else { return };
                let end_time = self.time_text(new_end);
                let Some(Dialog::Event(f)) = &mut self.dialog else { return };
                f.end_date = field(&Self::date_text(new_end.date()));
                if !all_day {
                    f.end_time = field(&end_time);
                }
            }
            _ => {}
        }
    }
    /// Move a date by a day or a time by a quarter of an hour.
    pub fn nudge(&mut self, which: Field, by: i64) {
        let Some(Dialog::Event(f)) = &mut self.dialog else { return };
        match which {
            Field::StartDate | Field::EndDate => {
                if let Some(d) = parse_date(f.field(which).text()).and_then(|d| d.checked_add_signed(Duration::days(by))) {
                    *f.field(which) = field(&Self::date_text(d));
                }
            }
            Field::StartTime | Field::EndTime => {
                let Some(t) = parse_time(f.field(which).text()) else { return };
                let minutes = (t.hour() * 60 + t.minute()) as i64;
                // to the next quarter hour in that direction
                let next = if by > 0 { (minutes / 15 + 1) * 15 } else { (minutes + 14) / 15 * 15 - 15 }.rem_euclid(24 * 60);
                let text = self.time_text(self.today.and_hms_opt(next as u32 / 60, next as u32 % 60, 0).expect("in the day"));
                if let Some(Dialog::Event(f)) = &mut self.dialog {
                    *f.field(which) = field(&text);
                }
            }
            _ => {}
        }
        self.keep_length(which);
    }
    pub fn set_all_day(&mut self, on: bool) {
        if let Some(Dialog::Event(f)) = &mut self.dialog {
            {
                f.all_day = on;
                // whole days, or an hour again
                f.length = match parse_date(f.start_date.text()).zip(parse_date(f.end_date.text())) {
                    Some((a, b)) if on && b >= a => b - a,
                    _ if on => Duration::zero(),
                    _ => Duration::hours(1),
                };
                if !f.order().contains(&f.focus) {
                    f.focus = Field::Title;
                }
            }
        }
    }
    /// The next calendar the event could go in.
    pub fn cycle_calendar(&mut self) {
        let all = self.calendar_ids();
        if let Some(Dialog::Event(f)) = &mut self.dialog {
            if !all.is_empty() {
                let i = all.iter().position(|c| *c == f.calendar).map_or(0, |i| (i + 1) % all.len());
                f.calendar = all[i].clone();
            }
        }
    }
    pub fn cycle_repeat(&mut self) {
        if let Some(Dialog::Event(f)) = &mut self.dialog {
            let i = Repeat::ALL.iter().position(|r| *r == f.repeat).unwrap_or(0);
            f.repeat = Repeat::ALL[(i + 1) % Repeat::ALL.len()];
        }
    }
    pub fn handle_key(&mut self, key: Key, m: Mods) {
        match &mut self.dialog {
            Some(Dialog::Event(_)) => return self.form_key(key, m),
            Some(Dialog::Delete { what, repeating, .. }) => {
                let (what, repeating) = (what.clone(), *repeating);
                match key {
                    Key::Escape => self.dialog = None,
                    Key::Enter => self.delete(&what, false),
                    Key::Char('a' | 'A') if repeating => self.delete(&what, true),
                    _ => {}
                }
                return;
            }
            Some(Dialog::Notes(_)) => {
                if matches!(key, Key::Escape | Key::Enter) {
                    self.dialog = None;
                }
                return;
            }
            None => {}
        }
        match key {
            Key::Char('n' | 'N') if !m.alt => self.new_on_selected(),
            Key::Char('w' | 'q') if m.ctrl => self.requests.push(Request::Quit),
            _ if m.ctrl || m.alt => {}
            Key::Char('t' | 'T') => self.select(self.today),
            Key::Char('m' | 'M') => self.view = View::Month,
            Key::Char('w' | 'W') => self.view = View::Week,
            Key::Char('d' | 'D') => self.view = View::Day,
            Key::Left => {
                if let Some(d) = self.selected.pred_opt() {
                    self.select(d);
                }
            }
            Key::Right => {
                if let Some(d) = self.selected.succ_opt() {
                    self.select(d);
                }
            }
            Key::Up | Key::Down if self.view == View::Month => self.select(self.selected + Duration::days(if key == Key::Up { -7 } else { 7 })),
            Key::Up | Key::Down => self.scroll += if key == Key::Up { -crate::view::HOUR } else { crate::view::HOUR },
            Key::PageUp => self.step(-1),
            Key::PageDown => self.step(1),
            Key::Home => self.select(self.today),
            Key::Enter => match self.chosen.clone() {
                Some(c) => self.open_event(c),
                None => self.new_on_selected(),
            },
            Key::Tab => {
                // walk through the selected day's events
                let (events, list) = self.showing(self.selected, self.selected);
                if !list.is_empty() {
                    let at = self.chosen.as_ref().and_then(|c| list.iter().position(|o| events[o.event].id == c.id));
                    let i = at.map_or(0, |i| (i + if m.shift { list.len() - 1 } else { 1 }) % list.len());
                    let e = &events[list[i].event];
                    self.chosen = Some(Chosen { calendar: e.calendar.clone(), id: e.id.clone(), day: list[i].start.date() });
                }
            }
            Key::Delete | Key::Backspace => {
                if let Some(c) = self.chosen.clone() {
                    self.ask_delete(c);
                }
            }
            Key::Escape => self.chosen = None,
            _ => {}
        }
    }
    pub(crate) fn double_click(&mut self, name: &str) -> bool {
        let double = self.last_click.as_ref().is_some_and(|(t, n)| n == name && t.elapsed().as_millis() < 450);
        self.last_click = (!double).then(|| (Instant::now(), name.to_string()));
        double
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-calendar"
    }
    fn title(&self) -> String {
        "Calendar".into()
    }
    fn initial_size(&self) -> (f32, f32) {
        (1100.0, 740.0)
    }
    fn theme(&mut self, s: &Settings) {
        self.tokens = Tokens::from_settings(s);
        self.h24 = s.clock_24h;
    }
    fn render(&mut self, c: &mut Canvas) {
        self.draw(c);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.moved(x, y);
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        if button == Button::Left {
            self.pressed(x, y, mods.shift);
        } else if button == Button::Back {
            self.step(-1);
        } else if button == Button::Forward {
            self.step(1);
        }
    }
    fn release(&mut self, button: Button, _x: f32, _y: f32) {
        if button == Button::Left {
            self.released();
        }
    }
    fn wheel(&mut self, lines: f32, _sideways: f32, _mods: Mods) {
        if self.dialog.is_some() {
            return;
        }
        match self.view {
            View::Month => self.step(lines.signum() as i32),
            _ => self.scroll += lines * 44.0,
        }
    }
    fn key(&mut self, key: Key, mods: Mods) {
        self.handle_key(key, mods);
    }
    fn paste(&mut self, text: Option<String>) {
        let Some(text) = text else { return };
        let first = text.lines().next().unwrap_or("").to_string();
        match &mut self.dialog {
            Some(Dialog::Event(f)) => {
                let focus = f.focus;
                f.field(focus).paste(if focus == Field::Notes { &text } else { &first }, false);
            }
            _ => {}
        }
    }
    fn tick(&mut self) -> (bool, std::time::Duration) {
        let mut changed = false;
        let today = Local::now().date_naive();
        if today != self.today {
            if self.selected == self.today {
                self.selected = today;
            }
            self.today = today;
            changed = true;
        }
        if self.status.as_ref().is_some_and(|s| s.1.elapsed().as_secs() >= 5) {
            self.status = None;
            changed = true;
        }
        (changed, std::time::Duration::from_millis(1000))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
