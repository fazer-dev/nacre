//! The sync engine against a stand-in for Google that behaves as the API documents: paging, sync tokens that expire,
//! etags, ids chosen by the client, and the sign-in endpoints. No network is used.
use glass_calendar::google::{self, Account, Client, Error, Request, Session, Transport};
use glass_calendar::model::{from_local, Event, Pending, Repeat, When, LOCAL};
use glass_calendar::store::{new_id, Store};
use glass_calendar::sync;
use chrono::{Duration, Local};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

#[derive(Default)]
struct World {
    /// (calendar, id) -> (event, change number)
    events: BTreeMap<(String, String), (Value, u64)>,
    change: u64,
    /// Sync tokens older than this are refused.
    forgotten: u64,
    page_size: usize,
    calls: Vec<String>,
    offline: bool,
    revoked: bool,
    /// Fail the answer (but do the work) for the next insert.
    lose_next_answer: bool,
    expect_challenge: Option<String>,
    issued: u32,
}
struct Fake(Mutex<World>);

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}
fn params(q: &str) -> BTreeMap<String, String> {
    q.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), decode(v))).collect()
}

impl World {
    fn put(&mut self, cal: &str, id: &str, mut e: Value) {
        self.change += 1;
        e["id"] = json!(id);
        e["etag"] = json!(format!("\"{}\"", self.change));
        self.events.insert((cal.into(), id.into()), (e, self.change));
    }
    fn cancel(&mut self, cal: &str, id: &str) {
        self.put(cal, id, json!({"status": "cancelled"}));
    }
    fn live(&self, cal: &str) -> Vec<&Value> {
        self.events.iter().filter(|((c, _), (e, _))| c == cal && e["status"] != "cancelled").map(|(_, (e, _))| e).collect()
    }
}
impl Transport for Fake {
    fn send(&self, r: Request) -> Result<(u16, Vec<u8>), String> {
        let mut w = self.0.lock().unwrap();
        if w.offline {
            return Err("network unreachable".into());
        }
        let url = r.url.to_string();
        w.calls.push(format!("{} {url}", r.method));
        let out = |status: u16, v: Value| Ok((status, if v.is_null() { vec![] } else { v.to_string().into_bytes() }));
        if url == google::TOKEN_URL {
            let (kind, body) = r.body.unwrap();
            assert_eq!(kind, "application/x-www-form-urlencoded");
            let f = params(std::str::from_utf8(&body).unwrap());
            assert_eq!((f["client_id"].as_str(), f["client_secret"].as_str()), ("id.apps", "sh&h"));
            if w.revoked {
                return out(400, json!({"error": "invalid_grant", "error_description": "Token has been expired or revoked."}));
            }
            w.issued += 1;
            let mut v = json!({"access_token": format!("access-{}", w.issued), "expires_in": 3600});
            if f["grant_type"] == "authorization_code" {
                assert_eq!(f["code"], "the/code");
                assert!(f["redirect_uri"].starts_with("http://127.0.0.1:"));
                assert_eq!(Some(google::challenge(&f["code_verifier"])), w.expect_challenge, "PKCE: the verifier matches");
                v["refresh_token"] = json!("refresh-1");
                v["scope"] = json!(google::SCOPES.join(" "));
            } else {
                assert_eq!(f["refresh_token"], "refresh-1");
            }
            return out(200, v);
        }
        let auth = r.headers.iter().find(|h| h.0 == "authorization").map(|h| h.1.clone()).unwrap_or_default();
        if auth != format!("Bearer access-{}", w.issued) {
            return out(401, json!({"error": {"message": "bad token"}}));
        }
        let rest = url.strip_prefix(google::API).expect("only the Calendar API");
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let q = params(query);
        let parts: Vec<String> = path.trim_start_matches('/').split('/').map(decode).collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        let body: Value = r.body.as_ref().map(|b| serde_json::from_slice(&b.1).unwrap()).unwrap_or(Value::Null);
        match (r.method, parts.as_slice()) {
            ("GET", ["users", "me", "calendarList"]) => out(200, json!({"items": [
                {"id": "me@example.com", "summary": "Me", "primary": true, "accessRole": "owner", "backgroundColor": "#9fe1e7", "selected": true},
                {"id": "holidays#x@group.v", "summary": "Holidays", "accessRole": "reader", "backgroundColor": "#16a765", "selected": true}
            ]})),
            ("GET", ["calendars", cal, "events"]) => {
                assert_eq!(q["singleEvents"], "true");
                let since = match q.get("syncToken") {
                    Some(t) => {
                        assert!(!q.contains_key("timeMin"), "Google refuses timeMin with a sync token");
                        let n: u64 = t.strip_prefix("t:").unwrap().parse().unwrap();
                        if n < w.forgotten {
                            return out(410, json!({"error": {"message": "Sync token is no longer valid"}}));
                        }
                        Some(n)
                    }
                    None => {
                        assert!(q.contains_key("timeMin"));
                        None
                    }
                };
                let all: Vec<Value> = w.events.iter().filter(|((c, _), (e, n))| c == cal && since.map_or(e["status"] != "cancelled", |s| *n > s)).map(|(_, (e, _))| e.clone()).collect();
                let from: usize = q.get("pageToken").map_or(0, |p| p.parse().unwrap());
                let size = if w.page_size == 0 { 2500 } else { w.page_size };
                let mut v = json!({"items": all.iter().skip(from).take(size).collect::<Vec<_>>()});
                if from + size < all.len() {
                    v["nextPageToken"] = json!((from + size).to_string());
                } else {
                    v["nextSyncToken"] = json!(format!("t:{}", w.change));
                }
                out(200, v)
            }
            ("POST", ["calendars", cal, "events"]) => {
                if cal.starts_with("holidays") {
                    return out(403, json!({"error": {"message": "Forbidden"}}));
                }
                let id = body["id"].as_str().unwrap().to_string();
                assert!(id.len() >= 5 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'v').contains(&b)), "id alphabet: {id}");
                assert!(!body["start"].as_object().unwrap().values().any(Value::is_null));
                if w.events.contains_key(&(cal.to_string(), id.clone())) {
                    return out(409, json!({"error": {"message": "The requested identifier already exists."}}));
                }
                w.put(cal, &id, body);
                if std::mem::take(&mut w.lose_next_answer) {
                    return Err("connection reset".into());
                }
                out(200, w.events[&(cal.to_string(), id)].0.clone())
            }
            (method, ["calendars", cal, "events", id]) => {
                let key = (cal.to_string(), id.to_string());
                let Some((old, _)) = w.events.get(&key).cloned() else { return out(404, json!({"error": {"message": "Not Found"}})) };
                match method {
                    "GET" => out(200, old),
                    "DELETE" => {
                        if old["status"] == "cancelled" {
                            return out(410, json!({"error": {"message": "Resource has been deleted"}}));
                        }
                        let instances: Vec<String> = w.events.iter().filter(|(_, (e, _))| e["recurringEventId"] == *id).map(|(k, _)| k.1.clone()).collect();
                        for i in instances {
                            w.cancel(cal, &i);
                        }
                        w.cancel(cal, id);
                        out(204, Value::Null)
                    }
                    "PATCH" => {
                        if old["status"] == "cancelled" {
                            return out(410, json!({"error": {"message": "Resource has been deleted"}}));
                        }
                        if r.headers.iter().any(|h| h.0 == "if-match" && h.1 != old["etag"].as_str().unwrap()) {
                            return out(412, json!({"error": {"message": "Precondition Failed"}}));
                        }
                        let mut new = old.clone();
                        for (k, v) in body.as_object().unwrap() {
                            new[k] = v.clone();
                        }
                        // nulls clear fields
                        for side in ["start", "end"] {
                            new[side].as_object_mut().unwrap().retain(|_, v| !v.is_null());
                        }
                        w.put(cal, id, new);
                        out(200, w.events[&key].0.clone())
                    }
                    other => panic!("{other}"),
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

const ME: &str = "me@example.com";
fn account(tag: &str) -> Account {
    let dir = std::env::temp_dir().join(format!("glass-cal-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let download = dir.join("client_secret_download.json");
    std::fs::write(&download, r#"{"installed":{"client_id":"id.apps","client_secret":"sh&h"}}"#).unwrap();
    let a = Account { dir: dir.join("private") };
    a.import_client(&download).unwrap();
    a
}
fn signed_in(tag: &str) -> Account {
    let a = account(tag);
    a.save_token(&google::Token { refresh_token: "refresh-1".into(), access_token: "stale".into(), expires_at: 0 }).unwrap();
    a
}
fn timed(title: &str, hours_from_now: i64) -> Value {
    let s = (Local::now() + Duration::hours(hours_from_now)).to_rfc3339();
    let e = (Local::now() + Duration::hours(hours_from_now + 1)).to_rfc3339();
    json!({"summary": title, "start": {"dateTime": s}, "end": {"dateTime": e}})
}
fn round(store: &Mutex<Store>, a: &Account, g: &Fake) -> (sync::Report, Result<(), Error>) {
    match Session::open(a, g) {
        Ok(mut s) => sync::run(store, &mut s),
        Err(e) => (Default::default(), Err(e)),
    }
}
fn titles(s: &Mutex<Store>, cal: &str) -> Vec<String> {
    let mut v: Vec<String> = s.lock().unwrap().data.events.iter().filter(|e| e.calendar == cal).map(|e| e.title.clone()).collect();
    v.sort();
    v
}
fn find(s: &Mutex<Store>, cal: &str, title: &str) -> Event {
    s.lock().unwrap().data.events.iter().find(|e| e.calendar == cal && e.title == title).unwrap_or_else(|| panic!("no {title}")).clone()
}
fn make(title: &str, cal: &str) -> Event {
    let t = from_local((Local::now() + Duration::days(1)).naive_local());
    let mut e = Event::new(new_id(), cal, When::At(t), When::At(t + Duration::hours(1)));
    e.title = title.into();
    e
}

#[test]
fn signing_in_through_the_browser() {
    let a = account("signin");
    let g = Fake(Mutex::new(World::default()));
    let mut seen = String::new();
    let mut browser = |url: &str| {
        seen = url.to_string();
        let (base, query) = url.split_once('?').unwrap();
        assert_eq!(base, google::AUTH_URL);
        let q = params(query);
        assert_eq!((q["response_type"].as_str(), q["code_challenge_method"].as_str(), q["client_id"].as_str()), ("code", "S256", "id.apps"));
        assert_eq!(q["scope"], google::SCOPES.join(" "));
        g.0.lock().unwrap().expect_challenge = Some(q["code_challenge"].clone());
        let (redirect, state) = (q["redirect_uri"].clone(), q["state"].clone());
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let host = redirect.strip_prefix("http://").unwrap().to_string();
            let ask = |target: String| {
                let mut s = std::net::TcpStream::connect(&host).unwrap();
                write!(s, "GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut out = String::new();
                let _ = s.read_to_string(&mut out);
                out
            };
            // strays and forgeries are turned away; the real answer is accepted
            assert!(ask("/favicon.ico".into()).starts_with("HTTP/1.1 404"));
            assert!(ask("/?code=forged&state=wrong".into()).starts_with("HTTP/1.1 404"));
            assert!(ask(format!("/?state={state}&code=the%2Fcode")).starts_with("HTTP/1.1 200"));
        });
    };
    let token = google::sign_in(&a.client().unwrap(), &g, &mut browser, &AtomicBool::new(false), std::time::Duration::from_secs(10)).expect("signed in");
    assert_eq!(token.refresh_token, "refresh-1");
    assert!(!seen.contains("sh&h") && !seen.contains("sh%26h"), "the secret never goes to the browser");
    a.save_token(&token).unwrap();
    use std::os::unix::fs::PermissionsExt;
    for f in [a.token_file(), a.client_file()] {
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o077, 0, "{f:?} is private");
    }
    // refusing access, cancelling and silence all end cleanly
    let mut refuse = |url: &str| {
        let q = params(url.split_once('?').unwrap().1);
        let (redirect, state) = (q["redirect_uri"].clone(), q["state"].clone());
        std::thread::spawn(move || {
            use std::io::Write;
            let mut s = std::net::TcpStream::connect(redirect.strip_prefix("http://").unwrap()).unwrap();
            write!(s, "GET /?error=access_denied&state={state} HTTP/1.1\r\n\r\n").unwrap();
        });
    };
    let c = Client { client_id: "id.apps".into(), client_secret: "sh&h".into() };
    assert_eq!(google::sign_in(&c, &g, &mut refuse, &AtomicBool::new(false), std::time::Duration::from_secs(10)), Err(Error::SignIn("access was not given".into())));
    assert!(google::sign_in(&c, &g, &mut |_| {}, &AtomicBool::new(true), std::time::Duration::from_secs(10)).is_err());
    assert!(google::sign_in(&c, &g, &mut |_| {}, &AtomicBool::new(false), std::time::Duration::from_millis(100)).is_err());
}

#[test]
fn two_way_sync() {
    let a = signed_in("twoway");
    let g = Fake(Mutex::new(World { page_size: 2, ..Default::default() }));
    {
        let mut w = g.0.lock().unwrap();
        for (i, t) in ["standup", "lunch", "review"].iter().enumerate() {
            w.put(ME, &format!("event{i}"), timed(t, i as i64 * 24));
        }
        w.put("holidays#x@group.v", "xmas0", json!({"summary": "Holiday", "start": {"date": "2026-12-25"}, "end": {"date": "2026-12-26"}}));
    }
    let store = Mutex::new(Store::memory());
    let (r, ok) = round(&store, &a, &g);
    ok.unwrap();
    assert_eq!(r.received, 4);
    assert_eq!(titles(&store, ME), ["lunch", "review", "standup"], "all pages");
    assert!(find(&store, "holidays#x@group.v", "Holiday").all_day());
    {
        let s = store.lock().unwrap();
        assert_eq!(s.data.calendars.iter().map(|c| (c.name.as_str(), c.google, c.writable)).collect::<Vec<_>>(), [("On this computer", false, true), ("Me", true, true), ("Holidays", true, false)]);
    }
    // nothing new: an incremental round fetches nothing
    assert_eq!(round(&store, &a, &g).0.received, 0);
    assert!(g.0.lock().unwrap().calls.iter().any(|c| c.contains("syncToken=")));
    // changes at Google arrive: edit and delete
    {
        let mut w = g.0.lock().unwrap();
        w.put(ME, "event0", timed("standup moved", 5));
        w.cancel(ME, "event1");
    }
    assert_eq!(round(&store, &a, &g).0.received, 2);
    assert_eq!(titles(&store, ME), ["review", "standup moved"]);
    // changes made here go up: create, edit, delete
    {
        let mut s = store.lock().unwrap();
        s.put(make("dentist", ME));
        let mut e = s.data.events.iter().find(|e| e.title == "review").unwrap().clone();
        e.title = "review (room 2)".into();
        s.put(e);
        let id = s.data.events.iter().find(|e| e.title == "standup moved").unwrap().id.clone();
        s.remove(ME, &id);
        assert_eq!(s.waiting(), 3);
    }
    let (r, ok) = round(&store, &a, &g);
    ok.unwrap();
    assert_eq!((r.sent, r.notes.len()), (3, 0), "{r:?}");
    assert_eq!(titles(&store, ME), ["dentist", "review (room 2)"]);
    assert_eq!(store.lock().unwrap().waiting(), 0);
    let mut up: Vec<String> = g.0.lock().unwrap().live(ME).iter().map(|e| e["summary"].as_str().unwrap().to_string()).collect();
    up.sort();
    assert_eq!(up, ["dentist", "review (room 2)"]);
    // an event can switch between timed and all-day
    let mut e = find(&store, ME, "dentist");
    let day = e.start.date();
    (e.start, e.end) = (When::Date(day), When::Date(day.succ_opt().unwrap()));
    store.lock().unwrap().put(e);
    round(&store, &a, &g).1.unwrap();
    assert!(find(&store, ME, "dentist").all_day());
}

#[test]
fn conflicts_never_lose_what_was_typed() {
    let a = signed_in("conflict");
    let g = Fake(Mutex::new(World::default()));
    g.0.lock().unwrap().put(ME, "shared0", timed("plan", 3));
    g.0.lock().unwrap().put(ME, "doomed0", timed("old", 4));
    let store = Mutex::new(Store::memory());
    round(&store, &a, &g).1.unwrap();
    // both sides edit the same event; one is deleted there and edited here
    for (id, title) in [("shared0", "my plan"), ("doomed0", "old, with notes")] {
        let mut s = store.lock().unwrap();
        let mut e = s.event(ME, id).unwrap().clone();
        e.title = title.into();
        s.put(e);
    }
    g.0.lock().unwrap().put(ME, "shared0", timed("their plan", 3));
    g.0.lock().unwrap().cancel(ME, "doomed0");
    let (r, ok) = round(&store, &a, &g);
    ok.unwrap();
    assert_eq!(titles(&store, ME), ["their plan"]);
    assert_eq!(titles(&store, LOCAL), ["my plan (your change)", "old, with notes (not sent)"]);
    assert_eq!(r.notes.len(), 2, "{r:?}");
    assert_eq!(store.lock().unwrap().waiting(), 0, "nothing is retried for ever");
    // a read-only calendar refuses: the event is kept here and said so
    store.lock().unwrap().put(make("on holidays", "holidays#x@group.v"));
    let (r, ok) = round(&store, &a, &g);
    ok.unwrap();
    assert!(r.notes.iter().any(|n| n.contains("on holidays")) && titles(&store, LOCAL).iter().any(|t| t.starts_with("on holidays")));
}

#[test]
fn bad_networks_expired_markers_and_withdrawn_permission() {
    let a = signed_in("network");
    let g = Fake(Mutex::new(World::default()));
    g.0.lock().unwrap().put(ME, "keep0", timed("keep", 1));
    g.0.lock().unwrap().put(ME, "gone0", timed("gone", 2));
    let store = Mutex::new(Store::memory());
    round(&store, &a, &g).1.unwrap();
    // offline: changes wait, nothing is lost
    g.0.lock().unwrap().offline = true;
    store.lock().unwrap().put(make("written offline", ME));
    assert!(matches!(round(&store, &a, &g).1, Err(Error::Offline(_))));
    assert_eq!(store.lock().unwrap().waiting(), 1);
    g.0.lock().unwrap().offline = false;
    // the answer to a creation is lost: sending again must not make a second event
    g.0.lock().unwrap().lose_next_answer = true;
    assert!(round(&store, &a, &g).1.is_err());
    assert_eq!(find(&store, ME, "written offline").pending, Pending::Create);
    round(&store, &a, &g).1.unwrap();
    assert_eq!(g.0.lock().unwrap().live(ME).iter().filter(|e| e["summary"] == "written offline").count(), 1);
    assert_eq!(titles(&store, ME), ["gone", "keep", "written offline"]);
    // Google forgets the sync marker: everything is fetched again and what vanished goes
    {
        let mut w = g.0.lock().unwrap();
        w.events.remove(&(ME.to_string(), "gone0".to_string()));
        w.change += 10;
        w.forgotten = w.change;
    }
    store.lock().unwrap().put(make("unsent through a resync", ME));
    round(&store, &a, &g).1.unwrap();
    assert_eq!(titles(&store, ME), ["keep", "unsent through a resync", "written offline"]);
    // an event removed before it was ever sent leaves no trace
    let e = make("changed my mind", ME);
    let id = e.id.clone();
    store.lock().unwrap().put(e);
    store.lock().unwrap().remove(ME, &id);
    assert_eq!(store.lock().unwrap().waiting(), 0);
    // permission withdrawn: a clear "sign in again", and changes still wait
    g.0.lock().unwrap().revoked = true;
    a.save_token(&google::Token { refresh_token: "refresh-1".into(), access_token: "stale".into(), expires_at: 0 }).unwrap();
    store.lock().unwrap().put(make("after revoke", ME));
    assert!(matches!(round(&store, &a, &g).1, Err(Error::SignIn(_))));
    assert_eq!(store.lock().unwrap().waiting(), 1);
    // disconnecting keeps unsent work as events on this computer
    let kept = store.lock().unwrap().forget_google();
    assert_eq!((kept, titles(&store, LOCAL)), (1, vec!["after revoke".to_string()]));
    assert!(store.lock().unwrap().data.calendars.len() == 1);
}

#[test]
fn repeating_events_and_the_file() {
    let a = signed_in("repeat");
    let g = Fake(Mutex::new(World::default()));
    {
        let mut w = g.0.lock().unwrap();
        for i in 0..3 {
            let mut e = timed("weekly", 24 * 7 * i);
            e["recurringEventId"] = json!("master0");
            w.put(ME, &format!("master0_{i}"), e);
        }
        w.put(ME, "master0", json!({"status": "cancelled"}));
        w.events.get_mut(&(ME.into(), "master0".into())).unwrap().0["status"] = json!("confirmed");
        w.events.get_mut(&(ME.into(), "master0".into())).unwrap().0["start"] = json!({"date": "2026-01-01"});
    }
    let dir = a.dir.parent().unwrap().to_path_buf();
    let (s, problem) = Store::open(dir.join("events.json"));
    assert!(problem.is_none());
    let store = Mutex::new(s);
    round(&store, &a, &g).1.unwrap();
    // delete the whole series
    store.lock().unwrap().remove_series(ME, "master0");
    round(&store, &a, &g).1.unwrap();
    assert!(titles(&store, ME).iter().all(|t| t != "weekly"), "{:?}", titles(&store, ME));
    // a new repeating event goes up with its rule and time zone
    let mut e = make("yoga", ME);
    e.repeat = Repeat::Weekly;
    let body = sync::body(&e);
    assert_eq!(body["recurrence"], json!(["RRULE:FREQ=WEEKLY"]));
    assert!(body["start"]["timeZone"].is_string());
    store.lock().unwrap().put(e);
    store.lock().unwrap().save().unwrap();
    // the file holds it all, privately; a damaged one is set aside
    let (again, problem) = Store::open(dir.join("events.json"));
    assert!(problem.is_none() && again.waiting() == 1);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(dir.join("events.json")).unwrap().permissions().mode() & 0o077, 0);
    std::fs::write(dir.join("events.json"), "{broken").unwrap();
    let (fresh, problem) = Store::open(dir.join("events.json"));
    assert!(problem.unwrap().contains("broken-") && fresh.data.events.is_empty());
    assert!(std::fs::read_dir(&dir).unwrap().any(|f| std::fs::read_to_string(f.unwrap().path()).is_ok_and(|t| t == "{broken")));
}

/// The real network code against Google, with no credentials and no data: proves that TLS works and that refusals
/// are understood. Run by hand: `cargo test -p glass-calendar -- --ignored live`.
#[test]
#[ignore = "contacts Google"]
fn live_google_refuses_an_unsigned_request() {
    let web = google::Web::default();
    let url = format!("{}/users/me/calendarList", google::API);
    let (status, body) = web.send(Request { method: "GET", url: &url, headers: vec![], body: None }).expect("an answer");
    assert!(status == 401 || status == 403, "{status} {}", String::from_utf8_lossy(&body));
    // plain HTTP is never used
    assert!(web.send(Request { method: "GET", url: "http://www.googleapis.com/", headers: vec![], body: None }).is_err());
    // a made-up client is reported as a sign-in problem
    let made_up = google::Token { refresh_token: "not-a-token".into(), access_token: "x".into(), expires_at: 0 };
    let a = account("live");
    a.save_token(&made_up).unwrap();
    let mut s = Session::open(&a, &web).unwrap();
    let r = s.call("GET", "/users/me/calendarList", None, None);
    assert!(matches!(r, Err(Error::SignIn(_))), "{r:?}");
}
