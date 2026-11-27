//! Talking to Google: signing in (OAuth 2.0 for desktop apps with PKCE and a loopback redirect) and the Calendar API.
//! Google's documentation: developers.google.com/identity/protocols/oauth2/native-app
use crate::store::{random_bytes, write_private};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
pub const API: &str = "https://www.googleapis.com/calendar/v3";
/// Only what is needed: read the list of calendars, read and change events.
pub const SCOPES: [&str; 2] = ["https://www.googleapis.com/auth/calendar.calendarlist.readonly", "https://www.googleapis.com/auth/calendar.events"];

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// No connection, or Google did not answer: try again later.
    Offline(String),
    /// The sign-in no longer works: connect again.
    SignIn(String),
    /// Google answered with a failure.
    Api(u16, String),
    /// Something on this computer: the client file, the token file.
    Setup(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Offline(e) => write!(f, "Cannot reach Google: {e}"),
            Error::SignIn(e) => write!(f, "Sign in to Google again: {e}"),
            Error::Api(code, e) => write!(f, "Google answered {code}: {e}"),
            Error::Setup(e) => f.write_str(e),
        }
    }
}

pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: Vec<(&'static str, String)>,
    /// (content type, body).
    pub body: Option<(&'static str, Vec<u8>)>,
}
/// How requests are sent (replaced in tests).
pub trait Transport: Send + Sync {
    /// The status and body; an error only when no answer came.
    fn send(&self, request: Request) -> Result<(u16, Vec<u8>), String>;
}

/// The real network, HTTPS only.
pub struct Web(ureq::Agent);
impl Default for Web {
    fn default() -> Self {
        let config = ureq::Agent::config_builder().http_status_as_error(false).https_only(true).timeout_global(Some(Duration::from_secs(40))).user_agent("glass-calendar").build();
        Web(config.into())
    }
}
impl Transport for Web {
    fn send(&self, r: Request) -> Result<(u16, Vec<u8>), String> {
        let mut b = ureq::http::Request::builder().method(r.method).uri(r.url);
        for (k, v) in &r.headers {
            b = b.header(*k, v);
        }
        let response = match r.body {
            Some((kind, body)) => self.0.run(b.header("content-type", kind).body(body).map_err(|e| e.to_string())?),
            None => self.0.run(b.body(()).map_err(|e| e.to_string())?),
        }
        .map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let bytes = response.into_body().into_with_config().limit(32 << 20).read_to_vec().map_err(|e| e.to_string())?;
        Ok((status, bytes))
    }
}

/// Percent-encode everything but unreserved characters.
pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => match std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(v) => {
                    out.push(v);
                    i += 2;
                }
                None => out.push(b'%'),
            },
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn form(pairs: &[(&str, &str)]) -> Vec<u8> {
    pairs.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&").into_bytes()
}
/// Base64 with the URL alphabet and no padding.
pub fn base64url(data: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for k in 0..=chunk.len() {
            out.push(ABC[((n >> (18 - 6 * k)) & 63) as usize] as char);
        }
    }
    out
}
pub fn challenge(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

/// The OAuth client the user created in the Google Cloud console (a "Desktop app").
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Client {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
}
impl Client {
    /// Read the JSON file the console offers for download.
    pub fn parse(json: &[u8]) -> Result<Client, Error> {
        let v: Value = serde_json::from_slice(json).map_err(|_| Error::Setup("That is not a JSON file".into()))?;
        if v.get("web").is_some() {
            return Err(Error::Setup("That file is for a web application. Create an OAuth client of type \"Desktop app\" and download its file".into()));
        }
        if v.get("type").and_then(Value::as_str) == Some("service_account") {
            return Err(Error::Setup("That is a service account key. Create an OAuth client of type \"Desktop app\"".into()));
        }
        let c: Client = v.get("installed").cloned().and_then(|c| serde_json::from_value(c).ok()).ok_or_else(|| Error::Setup("The file has no desktop client in it".into()))?;
        if c.client_id.is_empty() {
            return Err(Error::Setup("The file has no client id".into()));
        }
        Ok(c)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Token {
    pub refresh_token: String,
    pub access_token: String,
    /// Seconds since 1970.
    pub expires_at: i64,
}

/// The two secret files.
#[derive(Clone)]
pub struct Account {
    pub dir: PathBuf,
}
impl Account {
    pub fn client_file(&self) -> PathBuf {
        self.dir.join("google-client.json")
    }
    pub fn token_file(&self) -> PathBuf {
        self.dir.join("google-token.json")
    }
    pub fn client(&self) -> Option<Client> {
        std::fs::read(self.client_file()).ok().and_then(|b| Client::parse(&b).ok())
    }
    /// Copy the downloaded file into place (private), after checking it.
    pub fn import_client(&self, from: &Path) -> Result<Client, Error> {
        let meta = std::fs::metadata(from).map_err(|e| Error::Setup(format!("Cannot open it: {e}")))?;
        if !meta.is_file() || meta.len() > 100_000 {
            return Err(Error::Setup("That is not the client file".into()));
        }
        let bytes = std::fs::read(from).map_err(|e| Error::Setup(format!("Cannot read it: {e}")))?;
        let c = Client::parse(&bytes)?;
        write_private(&self.client_file(), &bytes).map_err(|e| Error::Setup(e.to_string()))?;
        Ok(c)
    }
    pub fn token(&self) -> Option<Token> {
        std::fs::read(self.token_file()).ok().and_then(|b| serde_json::from_slice::<Token>(&b).ok()).filter(|t| !t.refresh_token.is_empty())
    }
    pub fn save_token(&self, t: &Token) -> Result<(), Error> {
        let b = serde_json::to_vec(t).map_err(|e| Error::Setup(e.to_string()))?;
        write_private(&self.token_file(), &b).map_err(|e| Error::Setup(format!("The sign-in could not be saved: {e}")))
    }
    pub fn forget(&self) {
        let _ = std::fs::remove_file(self.token_file());
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn message(body: &[u8]) -> String {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let text = v.pointer("/error/message").or_else(|| v.get("error_description")).or_else(|| v.get("error")).and_then(Value::as_str);
    text.unwrap_or("no explanation").chars().take(300).collect()
}
fn token_request(t: &dyn Transport, url: &str, pairs: &[(&str, &str)]) -> Result<Value, Error> {
    let (status, body) = t.send(Request { method: "POST", url, headers: vec![], body: Some(("application/x-www-form-urlencoded", form(pairs))) }).map_err(Error::Offline)?;
    if status == 200 {
        return serde_json::from_slice(&body).map_err(|e| Error::Api(status, e.to_string()));
    }
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    match v.get("error").and_then(Value::as_str) {
        // revoked, expired (7 days while the project is in "Testing"), or the password changed
        Some("invalid_grant") => Err(Error::SignIn("the permission expired or was withdrawn".into())),
        Some("invalid_client" | "unauthorized_client" | "deleted_client") => Err(Error::SignIn(format!("Google does not accept this client file ({})", message(&body)))),
        _ if status >= 500 || status == 429 => Err(Error::Offline(format!("Google is busy ({status})"))),
        _ => Err(Error::Api(status, message(&body))),
    }
}

/// Sign in: opens the browser at Google's consent page and waits on 127.0.0.1 for the answer.
/// `open` shows a URL to the user; `cancel` stops waiting.
pub fn sign_in(client: &Client, transport: &dyn Transport, open: &mut dyn FnMut(&str), cancel: &AtomicBool, patience: Duration) -> Result<Token, Error> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| Error::Setup(format!("Cannot wait for the browser: {e}")))?;
    let port = listener.local_addr().map_err(|e| Error::Setup(e.to_string()))?.port();
    listener.set_nonblocking(true).map_err(|e| Error::Setup(e.to_string()))?;
    let redirect = format!("http://127.0.0.1:{port}");
    let random = |n| random_bytes(n).map(|b| base64url(&b)).map_err(|e| Error::Setup(e.to_string()));
    let verifier = random(48)?;
    let state = random(24)?;
    let url = format!(
        "{AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={}",
        encode(&client.client_id),
        encode(&redirect),
        encode(&SCOPES.join(" ")),
        challenge(&verifier),
        encode(&state)
    );
    open(&url);
    let started = Instant::now();
    let code = loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Setup("Sign-in cancelled".into()));
        }
        if started.elapsed() > patience {
            return Err(Error::Setup("No answer from the browser; try again".into()));
        }
        let mut stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(60));
                continue;
            }
            Err(e) => return Err(Error::Setup(e.to_string())),
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let mut line = String::new();
        if std::io::Read::take(BufReader::new(&stream), 16_384).read_line(&mut line).is_err() {
            continue;
        }
        let query = line.split_whitespace().nth(1).and_then(|p| p.split_once('?')).map(|(_, q)| q.to_string()).unwrap_or_default();
        let get = |name: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| decode(v));
        let mut reply = |status: &str, text: &str| {
            let body = format!("<!doctype html><meta charset=utf-8><title>Glass Calendar</title><body style=\"font-family:sans-serif;margin:3em\"><h2>{text}</h2>");
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        };
        // only the answer to this sign-in counts: other requests to the port are turned away
        if get("state").as_deref() != Some(state.as_str()) {
            reply("404 Not Found", "Nothing here.");
            continue;
        }
        if let Some(code) = get("code") {
            reply("200 OK", "Glass Calendar has its answer. You can close this tab.");
            break code;
        }
        let why = get("error").unwrap_or_else(|| "no code".into());
        reply("200 OK", "Sign-in did not complete. You can close this tab.");
        return Err(Error::SignIn(if why == "access_denied" { "access was not given".into() } else { why }));
    };
    let v = token_request(transport, TOKEN_URL, &[("client_id", &client.client_id), ("client_secret", &client.client_secret), ("code", &code), ("code_verifier", &verifier), ("grant_type", "authorization_code"), ("redirect_uri", &redirect)])?;
    // the consent page lets each permission be unticked
    if let Some(granted) = v.get("scope").and_then(Value::as_str) {
        if SCOPES.iter().any(|s| !granted.split(' ').any(|g| g == *s)) {
            return Err(Error::SignIn("both permissions are needed: tick the boxes for the calendar list and events".into()));
        }
    }
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let token = Token { refresh_token: text("refresh_token"), access_token: text("access_token"), expires_at: now() + v.get("expires_in").and_then(Value::as_i64).unwrap_or(3000) };
    if token.refresh_token.is_empty() || token.access_token.is_empty() {
        return Err(Error::SignIn("Google did not give a lasting permission".into()));
    }
    Ok(token)
}

/// The Calendar API, signed in. Access tokens are renewed as needed.
pub struct Session<'a> {
    pub account: &'a Account,
    pub transport: &'a dyn Transport,
    client: Client,
    token: Token,
}
impl<'a> Session<'a> {
    pub fn open(account: &'a Account, transport: &'a dyn Transport) -> Result<Session<'a>, Error> {
        let client = account.client().ok_or_else(|| Error::Setup("No Google client file has been imported".into()))?;
        let token = account.token().ok_or_else(|| Error::SignIn("not signed in".into()))?;
        Ok(Session { account, transport, client, token })
    }
    fn renew(&mut self) -> Result<(), Error> {
        let v = token_request(self.transport, TOKEN_URL, &[("client_id", &self.client.client_id), ("client_secret", &self.client.client_secret), ("grant_type", "refresh_token"), ("refresh_token", &self.token.refresh_token)])?;
        self.token.access_token = v.get("access_token").and_then(Value::as_str).ok_or_else(|| Error::Api(200, "no access token".into()))?.to_string();
        self.token.expires_at = now() + v.get("expires_in").and_then(Value::as_i64).unwrap_or(3000);
        if let Some(r) = v.get("refresh_token").and_then(Value::as_str) {
            self.token.refresh_token = r.to_string();
        }
        // signed out while this was on its way: do not bring the sign-in back
        if self.account.token_file().exists() {
            self.account.save_token(&self.token)?;
        }
        Ok(())
    }
    /// Call the API. Returns the status and parsed body; sign-in trouble and server trouble become errors.
    pub fn call(&mut self, method: &str, path: &str, if_match: Option<&str>, body: Option<&Value>) -> Result<(u16, Value), Error> {
        if now() >= self.token.expires_at - 60 {
            self.renew()?;
        }
        let url = format!("{API}{path}");
        for attempt in 0..2 {
            let mut headers = vec![("authorization", format!("Bearer {}", self.token.access_token))];
            if let Some(tag) = if_match {
                headers.push(("if-match", tag.to_string()));
            }
            let body = body.map(|b| ("application/json", b.to_string().into_bytes()));
            let (status, bytes) = self.transport.send(Request { method, url: &url, headers, body }).map_err(Error::Offline)?;
            match status {
                401 if attempt == 0 => self.renew()?,
                401 => return Err(Error::SignIn(message(&bytes))),
                429 | 500..=599 => return Err(Error::Offline(format!("Google is busy ({status})"))),
                403 if message(&bytes).to_lowercase().contains("rate limit") => return Err(Error::Offline("Google asks to slow down; try again later".into())),
                _ => {
                    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
                    return Ok((status, v));
                }
            }
        }
        unreachable!("both attempts return")
    }
}
/// Tell Google to forget the permission (best effort).
pub fn revoke(transport: &dyn Transport, token: &Token) -> Result<(), Error> {
    let (status, body) = transport.send(Request { method: "POST", url: REVOKE_URL, headers: vec![], body: Some(("application/x-www-form-urlencoded", form(&[("token", &token.refresh_token)]))) }).map_err(Error::Offline)?;
    if status == 200 { Ok(()) } else { Err(Error::Api(status, message(&body))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings_and_pkce() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
        // S256 = base64url(SHA-256(verifier)); expected value computed independently with openssl
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1r1_wW1QERlUm4kV9"), "3tMk0xOwxJ7tNKSq3w6FMHeNJAJZJPy2_61QXo5Lu7s");
        assert_eq!(encode("a b@c.com#/="), "a%20b%40c.com%23%2F%3D");
        assert_eq!(decode("4%2F0Ab+c%zz%"), "4/0Ab c%zz%");
    }

    #[test]
    fn only_a_desktop_client_file_is_accepted() {
        assert_eq!(Client::parse(br#"{"installed":{"client_id":"i","client_secret":"s","redirect_uris":["http://localhost"]}}"#).unwrap(), Client { client_id: "i".into(), client_secret: "s".into() });
        for bad in [r#"{"web":{"client_id":"i"}}"#, r#"{"type":"service_account"}"#, r#"{"installed":{}}"#, "{}", "nonsense"] {
            assert!(Client::parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
