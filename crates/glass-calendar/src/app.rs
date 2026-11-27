//! The Calendar application's state: what is shown, the forms, and the background work of signing in and syncing.
use crate::google::{self, Account, Error, Session, Transport};
use crate::model::{self, from_local, Event, Occurrence, Repeat, When, LOCAL};
use crate::store::{new_id, Store};
use crate::sync::{self, Report};
use chrono::{Datelike, Duration, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use glass_app::{Button, Program, Request};
use glass_ui::edit::{self, Editor, Key, Mods, Outcome};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

/// How often a connected calendar is checked.
const SYNC_EVERY: std::time::Duration = std::time::Duration::from_secs(300);
/// How long after a change here it is sent.
const SYNC_AFTER: std::time::Duration = std::time::Duration::from_secs(2);
const SIGN_IN_PATIENCE: std::time::Duration = std::time::Duration::from_secs(300);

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
    /// One occurrence of a Google repeating event.
    pub series: bool,
    pub read_only: bool,
    pub link: Option<String>,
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
    Connect { path: Editor, error: Option<String> },
    Disconnect,
    Notes(Vec<String>),
}

struct SignIn {
    done: Receiver<Result<(), Error>>,
    cancel: Arc<AtomicBool>,
    url: Receiver<String>,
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
    pub account: Account,
    transport: Arc<dyn Transport>,
    pub view: View,
    pub selected: NaiveDate,
    pub today: NaiveDate,
    pub chosen: Option<Chosen>,
    pub dialog: Option<Dialog>,
    syncing: Option<Receiver<(Report, Result<(), Error>)>>,
    signing: Option<SignIn>,
    pub sign_in_url: Option<String>,
    sync_due: Option<Instant>,
    pub sync_error: Option<Error>,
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
    pub(crate) requests: Vec<Request>,
}

impl App {
    pub fn new(store: Store, account: Account, transport: Arc<dyn Transport>, problem: Option<String>) -> App {
        let today = Local::now().date_naive();
        let signed = account.token().is_some();
        App { store: Arc::new(Mutex::new(store)), account, transport, view: View::Month, selected: today, today, chosen: None, dialog: problem.map(|p| Dialog::Notes(vec![p])), syncing: None, signing: None, sign_in_url: None, sync_due: signed.then(Instant::now), sync_error: None, status: None, tokens: Tokens::from_settings(&Settings::default()), h24: false, w: 1100.0, h: 740.0, mx: -1.0, my: -1.0, scroll: 7.0 * crate::view::HOUR, drag: None, hits: vec![], last_click: None, requests: vec![] }
    }
    pub fn lock(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn say(&mut self, s: impl Into<String>) {
        self.status = Some((s.into(), Instant::now()));
    }
    pub fn connected(&self) -> bool {
        self.account.token().is_some()
    }
    pub fn syncing(&self) -> bool {
        self.syncing.is_some()
    }
    pub fn signing_in(&self) -> bool {
        self.signing.is_some()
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
    fn writable_calendars(&self) -> Vec<String> {
        self.lock().data.calendars.iter().filter(|c| c.writable).map(|c| c.id.clone()).collect()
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
            // the primary Google calendar if there is one, as people expect their events there
            s.data.calendars.iter().find(|c| c.primary && c.writable && c.visible).or_else(|| s.data.calendars.iter().find(|c| c.writable && c.visible)).map_or(LOCAL.to_string(), |c| c.id.clone())
        };
        let last = if all_day { (end.date() - Duration::days(1)).max(start.date()) } else { end.date() };
        Form { length: end - start - if all_day { Duration::days(1) } else { Duration::zero() }, original: None, title: field(""), start_date: field(&Self::date_text(start.date())), start_time: field(&self.time_text(start)), end_date: field(&Self::date_text(last)), end_time: field(&self.time_text(end)), location: field(""), notes: field(""), all_day, calendar, repeat: Repeat::Never, series: false, read_only: false, link: None, focus: Field::Title, error: None }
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
        let (event, writable) = {
            let s = self.lock();
            let Some(e) = s.event(&what.calendar, &what.id).cloned() else { return };
            let w = s.calendar(&what.calendar).is_some_and(|c| c.writable);
            (e, w)
        };
        // the occurrence that was clicked, not the first of the series
        let shift = if event.repeat == Repeat::Never { Duration::zero() } else { what.day - event.start.date() };
        let (start, end) = (event.start.local() + shift, event.end.local() + shift);
        let mut f = self.form(start, end, event.all_day());
        f.title = field(&event.title);
        f.location = field(&event.location);
        f.notes = field(&event.notes);
        f.calendar = event.calendar.clone();
        f.repeat = event.repeat;
        f.series = event.series.is_some();
        f.read_only = !writable;
        f.link = event.link.clone();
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
        if self.connected() {
            self.sync_due = Some(Instant::now() + SYNC_AFTER);
        }
    }
    /// Save the open form.
    pub fn save_form(&mut self) {
        let Some(Dialog::Event(f)) = &mut self.dialog else { return };
        if f.read_only {
            self.dialog = None;
            return;
        }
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
        if !s.calendar(&what.calendar).is_some_and(|c| c.writable) {
            drop(s);
            return self.say("That calendar cannot be changed");
        }
        let (repeating, title) = (e.repeat != Repeat::Never || e.series.is_some(), if e.title.is_empty() { "No title".to_string() } else { e.title.clone() });
        drop(s);
        self.dialog = Some(Dialog::Delete { what, repeating, title });
    }
    pub fn delete(&mut self, what: &Chosen, every: bool) {
        {
            let mut s = self.lock();
            let Some(e) = s.event(&what.calendar, &what.id).cloned() else { return };
            match (&e.series, e.repeat) {
                (Some(series), _) if every => s.remove_series(&e.calendar, series),
                (_, r) if r != Repeat::Never && !every => {
                    let mut e = e.clone();
                    e.skipped.push(what.day);
                    s.put(e);
                }
                _ => s.remove(&e.calendar, &e.id),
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

    // ------------------------------------------------------------------ Google
    pub fn open_connect(&mut self) {
        // the console's download is usually still in Downloads
        let guess = std::env::var_os("HOME").map(PathBuf::from).map(|h| h.join("Downloads")).and_then(|d| {
            let mut found: Vec<_> = std::fs::read_dir(d).ok()?.filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().starts_with("client_secret") && e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
            found.sort();
            found.pop().map(|f| f.1)
        });
        let path = guess.map(|p| p.display().to_string()).unwrap_or_default();
        self.dialog = Some(Dialog::Connect { path: field(&path), error: None });
    }
    /// Import the client file (if a path is given) and start signing in.
    pub fn start_sign_in(&mut self) {
        let Some(Dialog::Connect { path, error }) = &mut self.dialog else { return };
        if self.signing.is_some() {
            return;
        }
        let text = path.text().trim().to_string();
        if !text.is_empty() {
            let p = if let Some(rest) = text.strip_prefix("~/") { PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(rest) } else { glass_ui::mime::path_of(&text) };
            if let Err(e) = self.account.import_client(&p) {
                *error = Some(e.to_string());
                return;
            }
        }
        let Some(client) = self.account.client() else {
            *error = Some("Give the path of the client file you downloaded from Google".into());
            return;
        };
        *error = None;
        let (done_tx, done) = std::sync::mpsc::channel();
        let (url_tx, url) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (transport, account, stop) = (self.transport.clone(), self.account.clone(), cancel.clone());
        std::thread::spawn(move || {
            let result = google::sign_in(&client, transport.as_ref(), &mut |u| drop(url_tx.send(u.to_string())), &stop, SIGN_IN_PATIENCE).and_then(|t| if stop.load(Ordering::SeqCst) { Err(Error::Setup("Sign-in cancelled".into())) } else { account.save_token(&t) });
            let _ = done_tx.send(result);
        });
        self.signing = Some(SignIn { done, cancel, url });
    }
    pub fn cancel_sign_in(&mut self) {
        if let Some(s) = self.signing.take() {
            s.cancel.store(true, Ordering::SeqCst);
        }
        self.sign_in_url = None;
    }
    pub fn disconnect(&mut self) {
        if self.syncing.is_some() {
            return self.say("A sync is under way; try again in a moment");
        }
        if let Some(token) = self.account.token() {
            let transport = self.transport.clone();
            std::thread::spawn(move || {
                let _ = google::revoke(transport.as_ref(), &token);
            });
        }
        self.account.forget();
        let kept = {
            let mut s = self.lock();
            let kept = s.forget_google();
            let _ = s.save();
            kept
        };
        self.sync_due = None;
        self.sync_error = None;
        self.dialog = (kept > 0).then(|| Dialog::Notes(vec![format!("{kept} change(s) that had not reached Google are kept on this computer.")]));
        self.say("Disconnected from Google");
    }
    /// Start a sync now (if signed in and none is running).
    pub fn sync_now(&mut self) {
        if self.syncing.is_some() {
            return;
        }
        if !self.connected() {
            return self.say("Connect Google Calendar first");
        }
        self.sync_due = None;
        let (tx, rx) = std::sync::mpsc::channel();
        let (store, account, transport) = (self.store.clone(), self.account.clone(), self.transport.clone());
        std::thread::spawn(move || {
            let result = match Session::open(&account, transport.as_ref()) {
                Ok(mut session) => sync::run(&store, &mut session),
                Err(e) => (Report::default(), Err(e)),
            };
            let _ = tx.send(result);
        });
        self.syncing = Some(rx);
    }
    /// Collect finished background work. Returns true if the screen changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(s) = &self.signing {
            if let Ok(url) = s.url.try_recv() {
                self.sign_in_url = Some(url.clone());
                self.requests.push(Request::Spawn(vec!["xdg-open".into(), url]));
                changed = true;
            }
            match s.done.try_recv() {
                Err(TryRecvError::Empty) => {}
                result => {
                    self.signing = None;
                    self.sign_in_url = None;
                    changed = true;
                    match result {
                        Ok(Ok(())) => {
                            self.dialog = None;
                            self.sync_error = None;
                            self.say("Connected. Fetching your calendars…");
                            self.sync_now();
                        }
                        other => {
                            let e = match other {
                                Ok(Err(e)) => e.to_string(),
                                _ => "Sign-in stopped unexpectedly".into(),
                            };
                            match &mut self.dialog {
                                Some(Dialog::Connect { error, .. }) => *error = Some(e),
                                _ => self.say(e),
                            }
                        }
                    }
                }
            }
        }
        if let Some(rx) = &self.syncing {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.syncing = None;
                    self.sync_error = Some(Error::Setup("The sync stopped unexpectedly".into()));
                    changed = true;
                }
                Ok((report, result)) => {
                    self.syncing = None;
                    changed = true;
                    // after a refused sign-in nothing more is tried until the user connects again
                    self.sync_due = match &result {
                        Err(Error::SignIn(_) | Error::Setup(_)) => None,
                        _ if self.lock().waiting() > 0 && result.is_ok() => Some(Instant::now() + SYNC_AFTER),
                        _ => Some(Instant::now() + SYNC_EVERY),
                    };
                    self.sync_error = result.err();
                    if self.sync_error.is_none() && (report.sent > 0 || report.received > 0) {
                        self.say(format!("Synced: {} sent, {} received", report.sent, report.received));
                    }
                    if !report.notes.is_empty() {
                        match &mut self.dialog {
                            None => self.dialog = Some(Dialog::Notes(report.notes)),
                            _ => self.say(report.notes[0].clone()),
                        }
                    }
                }
            }
        }
        if self.syncing.is_none() && self.sync_due.is_some_and(|d| Instant::now() >= d) {
            if self.connected() {
                self.sync_now();
                changed = true;
            } else {
                self.sync_due = None;
            }
        }
        changed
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
                if f.read_only && !(m.ctrl && matches!(key, Key::Char('c' | 'a'))) {
                    return;
                }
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
        if f.read_only {
            return;
        }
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
            if !f.read_only {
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
        let all = self.writable_calendars();
        if let Some(Dialog::Event(f)) = &mut self.dialog {
            // one occurrence of a series cannot change calendars by itself
            if !f.read_only && !f.series && !all.is_empty() {
                let i = all.iter().position(|c| *c == f.calendar).map_or(0, |i| (i + 1) % all.len());
                f.calendar = all[i].clone();
            }
        }
    }
    pub fn cycle_repeat(&mut self) {
        if let Some(Dialog::Event(f)) = &mut self.dialog {
            // how a series that already exists at Google repeats is changed at Google
            let fixed = f.series || (f.original.is_some() && f.calendar != LOCAL);
            if !f.read_only && !fixed {
                let i = Repeat::ALL.iter().position(|r| *r == f.repeat).unwrap_or(0);
                f.repeat = Repeat::ALL[(i + 1) % Repeat::ALL.len()];
            }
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
            Some(Dialog::Connect { path, .. }) => {
                match key {
                    Key::Escape => {
                        self.cancel_sign_in();
                        self.dialog = None;
                    }
                    Key::Enter => self.start_sign_in(),
                    Key::Up | Key::Down | Key::Tab => {}
                    _ => {
                        if self.signing.is_none() {
                            match edit::apply_key(path, key, m, 1) {
                                Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                                Outcome::Paste => self.requests.push(Request::Paste),
                                _ => {}
                            }
                        }
                    }
                }
                return;
            }
            Some(Dialog::Disconnect) => {
                match key {
                    Key::Escape => self.dialog = None,
                    Key::Enter => self.disconnect(),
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
            Key::Char('r' | 'R') if m.ctrl => self.sync_now(),
            Key::F(5) => self.sync_now(),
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
    fn press(&mut self, button: Button, x: f32, y: f32, _mods: Mods) {
        if button == Button::Left {
            self.pressed(x, y);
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
            Some(Dialog::Event(f)) if !f.read_only => {
                let focus = f.focus;
                f.field(focus).paste(if focus == Field::Notes { &text } else { &first }, false);
            }
            Some(Dialog::Connect { path, .. }) => path.paste(&first, false),
            _ => {}
        }
    }
    fn tick(&mut self) -> (bool, std::time::Duration) {
        let mut changed = self.poll();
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
        let busy = self.syncing.is_some() || self.signing.is_some() || self.sync_due.is_some_and(|d| d.saturating_duration_since(Instant::now()) < std::time::Duration::from_secs(3));
        (changed, std::time::Duration::from_millis(if busy { 120 } else { 1000 }))
    }
    fn focus(&mut self, focused: bool) {
        // coming back to the window is a good moment to look for changes
        if focused && self.connected() && self.sync_error.is_none() && self.lock().data.last_sync.is_none_or(|t| (chrono::Utc::now() - t).num_seconds() > 60) {
            self.sync_due = Some(Instant::now());
        }
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
