//! Calendars, events and repeating events.
use chrono::{DateTime, Datelike, Days, Duration, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

pub const LOCAL: &str = "local";

/// A day (all-day events) or a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum When {
    Date(NaiveDate),
    At(DateTime<Utc>),
}
impl When {
    /// The wall-clock moment here.
    pub fn local(&self) -> NaiveDateTime {
        match self {
            When::Date(d) => d.and_time(NaiveTime::MIN),
            When::At(t) => t.with_timezone(&Local).naive_local(),
        }
    }
    pub fn date(&self) -> NaiveDate {
        self.local().date()
    }
}
/// The moment a wall-clock time here stands for. Times skipped by a clock change move on an hour; repeated ones take
/// the first.
pub fn from_local(t: NaiveDateTime) -> DateTime<Utc> {
    Local
        .from_local_datetime(&t)
        .earliest()
        .or_else(|| Local.from_local_datetime(&(t + Duration::hours(1))).earliest())
        .map_or_else(|| t.and_utc(), |l| l.with_timezone(&Utc))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Never,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}
impl Repeat {
    pub const ALL: [Repeat; 5] = [Repeat::Never, Repeat::Daily, Repeat::Weekly, Repeat::Monthly, Repeat::Yearly];
    pub fn label(self) -> &'static str {
        match self {
            Repeat::Never => "Does not repeat",
            Repeat::Daily => "Every day",
            Repeat::Weekly => "Every week",
            Repeat::Monthly => "Every month",
            Repeat::Yearly => "Every year",
        }
    }
    pub fn rule(self) -> Option<&'static str> {
        match self {
            Repeat::Never => None,
            Repeat::Daily => Some("RRULE:FREQ=DAILY"),
            Repeat::Weekly => Some("RRULE:FREQ=WEEKLY"),
            Repeat::Monthly => Some("RRULE:FREQ=MONTHLY"),
            Repeat::Yearly => Some("RRULE:FREQ=YEARLY"),
        }
    }
}

/// Whether an event still has to reach Google.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pending {
    #[default]
    No,
    Create,
    Update,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub calendar: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub notes: String,
    pub start: When,
    /// Where it ends; for all-day events the day after the last.
    pub end: When,
    /// Repeating events kept on this computer (Google sends each occurrence by itself).
    #[serde(default)]
    pub repeat: Repeat,
    /// Occurrences of a local repeating event that were removed.
    #[serde(default)]
    pub skipped: Vec<NaiveDate>,
    /// The Google repeating event this is one occurrence of.
    #[serde(default)]
    pub series: Option<String>,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub pending: Pending,
    /// Counts local changes, so a sync does not mark newer edits as sent.
    #[serde(default)]
    pub revision: u64,
}

impl Event {
    pub fn new(id: String, calendar: &str, start: When, end: When) -> Event {
        Event { id, calendar: calendar.into(), title: String::new(), location: String::new(), notes: String::new(), start, end, repeat: Repeat::Never, skipped: vec![], series: None, etag: None, link: None, pending: Pending::No, revision: 0 }
    }
    pub fn all_day(&self) -> bool {
        matches!(self.start, When::Date(_))
    }
    /// First and last day covered.
    pub fn days(&self) -> (NaiveDate, NaiveDate) {
        let first = self.start.date();
        let last = match self.end {
            When::Date(d) => d.pred_opt().unwrap_or(d),
            // ending exactly at midnight does not touch the next day
            When::At(_) => (self.end.local() - Duration::seconds(1)).date(),
        };
        (first, last.max(first))
    }
}

/// One showing of an event.
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    /// Index into the events given.
    pub event: usize,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub all_day: bool,
}
impl Occurrence {
    pub fn days(&self) -> (NaiveDate, NaiveDate) {
        let first = self.start.date();
        let last = if self.end > self.start { (self.end - Duration::seconds(1)).date() } else { first };
        (first, last.max(first))
    }
}

/// The k-th repetition of a day, if there is one (no 31st of April).
fn step(first: NaiveDate, repeat: Repeat, k: u32) -> Option<NaiveDate> {
    match repeat {
        Repeat::Never => (k == 0).then_some(first),
        Repeat::Daily => first.checked_add_days(Days::new(k as u64)),
        Repeat::Weekly => first.checked_add_days(Days::new(7 * k as u64)),
        Repeat::Monthly | Repeat::Yearly => {
            let months = if repeat == Repeat::Yearly { 12 * k } else { k };
            first.checked_add_months(Months::new(months)).filter(|d| d.day() == first.day())
        }
    }
}

/// Everything showing between two days (inclusive), earliest first, all-day first within a day.
pub fn occurrences(events: &[Event], from: NaiveDate, to: NaiveDate, shown: impl Fn(&Event) -> bool) -> Vec<Occurrence> {
    let mut out = vec![];
    for (i, e) in events.iter().enumerate() {
        if !shown(e) {
            continue;
        }
        let (start, end) = (e.start.local(), e.end.local());
        let length = (end - start).max(Duration::zero());
        let span_days = length.num_days() + 1;
        let first = start.date();
        // begin near the range rather than counting every repetition since the start
        let per = match e.repeat {
            Repeat::Never => 0,
            Repeat::Daily => 1,
            Repeat::Weekly => 7,
            Repeat::Monthly => 31,
            Repeat::Yearly => 366,
        };
        let mut k = if per == 0 { 0 } else { (((from - first).num_days() - span_days).max(0) / per) as u32 };
        let mut tried = 0;
        loop {
            tried += 1;
            let day = step(first, e.repeat, k);
            if let Some(day) = day {
                if day > to {
                    break;
                }
                let s = day.and_time(start.time());
                let o = Occurrence { event: i, start: s, end: s + length, all_day: e.all_day() };
                if o.days().1 >= from && !e.skipped.contains(&day) {
                    out.push(o);
                }
            }
            k += 1;
            // months without the day are passed over, but never for ever
            if e.repeat == Repeat::Never || tried > 5000 {
                break;
            }
        }
    }
    out.sort_by(|a, b| a.days().0.cmp(&b.days().0).then(b.all_day.cmp(&a.all_day)).then(a.start.cmp(&b.start)).then(a.end.cmp(&b.end)).then(a.event.cmp(&b.event)));
    out
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Calendar {
    pub id: String,
    pub name: String,
    pub color: [u8; 3],
    #[serde(default)]
    pub google: bool,
    #[serde(default = "yes")]
    pub writable: bool,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub primary: bool,
}
fn yes() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }
    fn all_day(first: NaiveDate, days: u64, repeat: Repeat) -> Event {
        let mut e = Event::new("e".into(), LOCAL, When::Date(first), When::Date(first + Days::new(days)));
        e.repeat = repeat;
        e
    }
    fn starts(e: Event, from: NaiveDate, to: NaiveDate) -> Vec<NaiveDate> {
        occurrences(&[e], from, to, |_| true).iter().map(|o| o.start.date()).collect()
    }

    #[test]
    fn repetition_rules() {
        let jan31 = day(2026, 1, 31);
        assert_eq!(starts(all_day(jan31, 1, Repeat::Monthly), day(2026, 1, 1), day(2026, 6, 30)), [jan31, day(2026, 3, 31), day(2026, 5, 31)], "months without a 31st are skipped");
        let leap = day(2024, 2, 29);
        assert_eq!(starts(all_day(leap, 1, Repeat::Yearly), day(2025, 1, 1), day(2032, 12, 31)), [day(2028, 2, 29), day(2032, 2, 29)]);
        let weekly = starts(all_day(day(2000, 1, 3), 1, Repeat::Weekly), day(2026, 11, 1), day(2026, 11, 30));
        assert_eq!(weekly, [day(2026, 11, 2), day(2026, 11, 9), day(2026, 11, 16), day(2026, 11, 23), day(2026, 11, 30)]);
        assert!(starts(all_day(day(2027, 1, 1), 1, Repeat::Daily), day(2026, 1, 1), day(2026, 12, 31)).is_empty(), "nothing before the first");
        // a long event that began before the range still shows
        assert_eq!(starts(all_day(day(2026, 10, 28), 10, Repeat::Never), day(2026, 11, 1), day(2026, 11, 30)).len(), 1);
        assert_eq!(starts(all_day(day(2026, 10, 28), 10, Repeat::Monthly), day(2026, 12, 1), day(2026, 12, 6)), [day(2026, 11, 28)]);
        let mut e = all_day(day(2026, 11, 1), 1, Repeat::Daily);
        e.skipped.push(day(2026, 11, 2));
        assert_eq!(starts(e, day(2026, 11, 1), day(2026, 11, 3)), [day(2026, 11, 1), day(2026, 11, 3)]);
    }

    #[test]
    fn timed_events_and_midnight() {
        let at = |d: NaiveDate, h, m| When::At(from_local(d.and_hms_opt(h, m, 0).unwrap()));
        let d = day(2026, 11, 27);
        let e = Event::new("a".into(), LOCAL, at(d, 23, 0), at(d + Days::new(1), 0, 0));
        assert_eq!(e.days(), (d, d), "ending at midnight stays on its day");
        let e = Event::new("a".into(), LOCAL, at(d, 23, 0), at(d + Days::new(1), 0, 30));
        assert_eq!(e.days(), (d, d + Days::new(1)));
        let o = occurrences(&[e], d, d, |_| true);
        assert_eq!(o[0].start, d.and_hms_opt(23, 0, 0).unwrap());
        // a wall-clock time that a clock change skips still gets a moment
        let _ = from_local(day(2026, 3, 8).and_hms_opt(2, 30, 0).unwrap());
    }
}
