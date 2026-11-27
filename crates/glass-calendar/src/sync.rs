//! Two-way synchronisation. Changes made here go up first, then everything changed at Google comes down. Nothing
//! typed here is thrown away: when both sides changed an event, Google's version stays and yours is kept as a copy on
//! this computer. The store is only locked while reading or applying, never while waiting for the network.
use crate::google::{encode, Error, Session};
use crate::model::{from_local, Calendar, Event, Pending, Repeat, When, LOCAL};
use crate::store::{new_id, Removed, Store};
use chrono::{DateTime, Duration, NaiveDate, SecondsFormat, Utc};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Mutex;

/// More pages than this for one calendar and the rest waits for another day.
const MAX_PAGES: usize = 40;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Report {
    pub sent: usize,
    pub received: usize,
    /// Things the user should hear about.
    pub notes: Vec<String>,
}

fn lock(s: &Mutex<Store>) -> std::sync::MutexGuard<'_, Store> {
    s.lock().unwrap_or_else(|p| p.into_inner())
}

/// This computer's time zone name ("Europe/London"), for repeating events.
fn zone() -> String {
    std::fs::read_link("/etc/localtime").ok().and_then(|p| p.to_str().and_then(|s| s.split_once("zoneinfo/").map(|x| x.1.to_string()))).unwrap_or_else(|| "UTC".into())
}

/// What Google is sent for an event.
pub fn body(e: &Event) -> Value {
    let repeating = e.repeat != Repeat::Never;
    // the unused form is cleared explicitly, so switching between all-day and timed works with PATCH
    let when = |w: When| match w {
        When::Date(d) => json!({"date": d.format("%Y-%m-%d").to_string(), "dateTime": null, "timeZone": null}),
        When::At(t) => {
            let local = t.with_timezone(&chrono::Local);
            let mut v = json!({"dateTime": local.to_rfc3339_opts(SecondsFormat::Secs, false), "date": null});
            if repeating {
                v["timeZone"] = json!(zone());
            }
            v
        }
    };
    let mut v = json!({"summary": e.title, "location": e.location, "description": e.notes, "start": when(e.start), "end": when(e.end)});
    if let Some(rule) = e.repeat.rule() {
        v["recurrence"] = json!([rule]);
    }
    v
}

fn when(v: &Value) -> Option<When> {
    if let Some(d) = v.get("date").and_then(Value::as_str) {
        return NaiveDate::parse_from_str(d, "%Y-%m-%d").ok().map(When::Date);
    }
    let t = v.get("dateTime").and_then(Value::as_str)?;
    DateTime::parse_from_rfc3339(t).ok().map(|t| When::At(t.with_timezone(&Utc)))
}
/// An event as Google describes it (None: not something that can be shown).
pub fn parse(calendar: &str, v: &Value) -> Option<Event> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let id = v.get("id")?.as_str()?.to_string();
    let start = when(v.get("start")?)?;
    let end = v.get("end").and_then(when).filter(|e| matches!((start, e), (When::Date(_), When::Date(_)) | (When::At(_), When::At(_)))).unwrap_or(match start {
        When::Date(d) => When::Date(d.succ_opt()?),
        When::At(t) => When::At(t + Duration::hours(1)),
    });
    let mut e = Event::new(id, calendar, start, end);
    e.title = text("summary");
    e.location = text("location");
    e.notes = text("description");
    e.series = v.get("recurringEventId").and_then(Value::as_str).map(str::to_string);
    e.etag = v.get("etag").and_then(Value::as_str).map(str::to_string);
    e.link = v.get("htmlLink").and_then(Value::as_str).map(str::to_string);
    Some(e)
}
fn colour(hex: &str) -> [u8; 3] {
    u32::from_str_radix(hex.trim_start_matches('#'), 16).ok().filter(|_| hex.len() == 7).map_or([121, 134, 203], |v| [(v >> 16) as u8, (v >> 8) as u8, v as u8])
}
fn why(v: &Value) -> String {
    v.pointer("/error/message").and_then(Value::as_str).unwrap_or("no explanation").chars().take(200).collect()
}

/// Keep an unsendable change as an event on this computer.
fn keep_copy(store: &mut Store, e: &Event, suffix: &str) {
    let mut copy = e.clone();
    copy.calendar = LOCAL.into();
    copy.id = new_id();
    copy.title = format!("{} ({suffix})", if e.title.is_empty() { "No title" } else { &e.title });
    copy.pending = Pending::No;
    copy.etag = None;
    copy.series = None;
    copy.link = None;
    store.data.events.push(copy);
}

fn calendars(store: &Mutex<Store>, g: &mut Session, report: &mut Report) -> Result<(), Error> {
    let mut found = vec![];
    let mut page = String::new();
    for _ in 0..MAX_PAGES {
        let (status, v) = g.call("GET", &format!("/users/me/calendarList?maxResults=250{page}"), None, None)?;
        if status != 200 {
            return Err(Error::Api(status, why(&v)));
        }
        for c in v.get("items").and_then(Value::as_array).into_iter().flatten() {
            let text = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
            let Some(id) = c.get("id").and_then(Value::as_str).filter(|i| *i != LOCAL) else { continue };
            let role = text("accessRole");
            let name = if text("summaryOverride").is_empty() { text("summary") } else { text("summaryOverride") };
            found.push(Calendar { id: id.into(), name: name.into(), color: colour(text("backgroundColor")), google: true, writable: matches!(role, "owner" | "writer"), visible: c.get("selected").and_then(Value::as_bool).unwrap_or(false) || c.get("primary").and_then(Value::as_bool).unwrap_or(false), primary: c.get("primary").and_then(Value::as_bool).unwrap_or(false) });
        }
        match v.get("nextPageToken").and_then(Value::as_str) {
            Some(t) => page = format!("&pageToken={}", encode(t)),
            None => break,
        }
    }
    found.sort_by_key(|c| (!c.primary, !c.writable, c.name.to_lowercase()));
    let mut s = lock(store);
    // what was shown or hidden here stays that way
    for c in &mut found {
        if let Some(old) = s.calendar(&c.id) {
            c.visible = old.visible;
        }
    }
    let gone: Vec<String> = s.data.calendars.iter().filter(|c| c.google && !found.iter().any(|f| f.id == c.id)).map(|c| c.id.clone()).collect();
    for id in gone {
        let unsent: Vec<Event> = s.data.events.iter().filter(|e| e.calendar == id && e.pending != Pending::No).cloned().collect();
        for e in &unsent {
            keep_copy(&mut s, e, "kept: its calendar was removed");
            report.notes.push("A calendar was removed at Google; unsent changes are kept on this computer".into());
        }
        s.data.events.retain(|e| e.calendar != id);
        s.data.removed.retain(|r| r.calendar != id);
        s.data.sync_tokens.remove(&id);
    }
    s.data.calendars.retain(|c| !c.google);
    s.data.calendars.extend(found);
    Ok(())
}

fn event_path(calendar: &str, id: &str) -> String {
    format!("/calendars/{}/events/{}", encode(calendar), encode(id))
}

fn push_removals(store: &Mutex<Store>, g: &mut Session, report: &mut Report) -> Result<(), Error> {
    let removed: Vec<Removed> = lock(store).data.removed.clone();
    for r in removed {
        let (status, v) = g.call("DELETE", &event_path(&r.calendar, &r.id), None, None)?;
        match status {
            200 | 204 | 404 | 410 => report.sent += 1,
            _ => report.notes.push(format!("Google would not delete an event ({status}: {}); it will come back", why(&v))),
        }
        let mut s = lock(store);
        s.data.removed.retain(|x| *x != r);
        // after a refusal the event has to be fetched again
        if !matches!(status, 200 | 204 | 404 | 410) {
            s.data.sync_tokens.remove(&r.calendar);
        }
    }
    Ok(())
}

fn push_changes(store: &Mutex<Store>, g: &mut Session, report: &mut Report) -> Result<(), Error> {
    let waiting: Vec<Event> = {
        let s = lock(store);
        s.data.events.iter().filter(|e| e.pending != Pending::No && s.calendar(&e.calendar).is_some_and(|c| c.google)).cloned().collect()
    };
    for e in waiting {
        let create = e.pending == Pending::Create;
        let (mut status, mut v) = if create {
            let mut b = body(&e);
            // the cleared fields are only for changes
            for side in ["start", "end"] {
                if let Some(o) = b[side].as_object_mut() {
                    o.retain(|_, v| !v.is_null());
                }
            }
            b["id"] = json!(e.id);
            g.call("POST", &format!("/calendars/{}/events", encode(&e.calendar)), None, Some(&b))?
        } else {
            g.call("PATCH", &event_path(&e.calendar, &e.id), e.etag.as_deref(), Some(&body(&e)))?
        };
        // it arrived the first time but the answer was lost: send it as a change
        if create && status == 409 {
            (status, v) = g.call("PATCH", &event_path(&e.calendar, &e.id), None, Some(&body(&e)))?;
        }
        let theirs = if status == 412 { Some(g.call("GET", &event_path(&e.calendar, &e.id), None, None)?) } else { None };
        let mut s = lock(store);
        let at = s.data.events.iter().position(|x| x.calendar == e.calendar && x.id == e.id);
        match status {
            200 | 201 => {
                report.sent += 1;
                match at {
                    Some(i) if e.repeat != Repeat::Never => {
                        // the occurrences arrive from Google one by one
                        s.data.events.remove(i);
                    }
                    Some(i) => {
                        let x = &mut s.data.events[i];
                        x.etag = v.get("etag").and_then(Value::as_str).map(str::to_string);
                        x.link = v.get("htmlLink").and_then(Value::as_str).map(str::to_string);
                        // edited again while this was on its way: that edit still has to go
                        x.pending = if x.revision == e.revision { Pending::No } else { Pending::Update };
                    }
                    // deleted here while it was on its way
                    None => {
                        let r = Removed { calendar: e.calendar.clone(), id: e.id.clone() };
                        if !s.data.removed.contains(&r) {
                            s.data.removed.push(r);
                        }
                    }
                }
            }
            412 => {
                if let Some(i) = at {
                    let mine = s.data.events.remove(i);
                    keep_copy(&mut s, &mine, "your change");
                    if let Some((200, t)) = &theirs {
                        if let Some(t) = parse(&e.calendar, t) {
                            s.data.events.push(t);
                        }
                    }
                    report.notes.push(format!("\"{}\" was also changed at Google: Google's version is shown and yours is kept on this computer", mine.title));
                }
            }
            _ => {
                if let Some(i) = at {
                    let mine = s.data.events.remove(i);
                    keep_copy(&mut s, &mine, "not sent");
                    let reason = match status {
                        404 | 410 => "it no longer exists at Google".to_string(),
                        _ => format!("{status}: {}", why(&v)),
                    };
                    report.notes.push(format!("\"{}\" could not be sent ({reason}); it is kept on this computer", mine.title));
                    s.data.sync_tokens.remove(&e.calendar);
                }
            }
        }
    }
    Ok(())
}

fn pull(store: &Mutex<Store>, g: &mut Session, calendar: &str, report: &mut Report) -> Result<(), Error> {
    for attempt in 0..2 {
        let token = lock(store).data.sync_tokens.get(calendar).cloned();
        let full = token.is_none();
        let query = match &token {
            Some(t) => format!("singleEvents=true&maxResults=2500&syncToken={}", encode(t)),
            // a full sync starts a year back
            None => format!("singleEvents=true&maxResults=2500&timeMin={}", encode(&from_local((chrono::Local::now() - Duration::days(366)).naive_local()).to_rfc3339_opts(SecondsFormat::Secs, true))),
        };
        let mut items = vec![];
        let mut page = String::new();
        let mut next = None;
        let mut expired = false;
        for k in 0..MAX_PAGES {
            let (status, v) = g.call("GET", &format!("/calendars/{}/events?{query}{page}", encode(calendar)), None, None)?;
            if status == 410 && !full {
                expired = true;
                break;
            }
            if status != 200 {
                report.notes.push(format!("A calendar could not be read ({status}: {})", why(&v)));
                return Ok(());
            }
            items.extend(v.get("items").and_then(Value::as_array).cloned().unwrap_or_default());
            next = v.get("nextSyncToken").and_then(Value::as_str).map(str::to_string);
            match v.get("nextPageToken").and_then(Value::as_str) {
                Some(t) => page = format!("&pageToken={}", encode(t)),
                None => break,
            }
            if k + 1 == MAX_PAGES {
                report.notes.push("A calendar is very large; only part of it was fetched".into());
            }
        }
        let mut s = lock(store);
        if expired {
            // Google forgot the marker: start over
            s.data.sync_tokens.remove(calendar);
            if attempt == 0 {
                continue;
            }
            return Ok(());
        }
        if full {
            let there: HashSet<&str> = items.iter().filter_map(|i| i.get("id").and_then(Value::as_str)).collect();
            s.data.events.retain(|e| e.calendar != calendar || e.pending != Pending::No || there.contains(e.id.as_str()));
        }
        for item in &items {
            let Some(id) = item.get("id").and_then(Value::as_str) else { continue };
            let series = item.get("recurringEventId").and_then(Value::as_str);
            // removed here and not yet sent: stays removed
            if s.data.removed.iter().any(|r| r.calendar == calendar && (r.id == id || Some(r.id.as_str()) == series)) {
                continue;
            }
            let at = s.data.events.iter().position(|e| e.calendar == calendar && e.id == id);
            if item.get("status").and_then(Value::as_str) == Some("cancelled") {
                if let Some(i) = at {
                    let old = s.data.events.remove(i);
                    if old.pending == Pending::Update {
                        keep_copy(&mut s, &old, "your change");
                        report.notes.push(format!("\"{}\" was deleted at Google; your change is kept on this computer", old.title));
                    }
                    report.received += 1;
                }
                continue;
            }
            let Some(new) = parse(calendar, item) else { continue };
            match at {
                Some(i) if s.data.events[i].pending != Pending::No => {}
                Some(i) => {
                    if s.data.events[i].etag != new.etag {
                        report.received += 1;
                    }
                    s.data.events[i] = new;
                }
                None => {
                    report.received += 1;
                    s.data.events.push(new);
                }
            }
        }
        if let Some(t) = next {
            s.data.sync_tokens.insert(calendar.into(), t);
        }
        return Ok(());
    }
    Ok(())
}

/// One round. An error ends it early; whatever was already done is kept.
pub fn run(store: &Mutex<Store>, g: &mut Session) -> (Report, Result<(), Error>) {
    let mut report = Report::default();
    let result = (|| {
        calendars(store, g, &mut report)?;
        push_removals(store, g, &mut report)?;
        push_changes(store, g, &mut report)?;
        let ids: Vec<String> = lock(store).data.calendars.iter().filter(|c| c.google).map(|c| c.id.clone()).collect();
        for id in ids {
            pull(store, g, &id, &mut report)?;
        }
        lock(store).data.last_sync = Some(Utc::now());
        Ok(())
    })();
    let saved = lock(store).save();
    if let Err(e) = saved {
        report.notes.push(e);
    }
    report.notes.dedup();
    (report, result)
}
