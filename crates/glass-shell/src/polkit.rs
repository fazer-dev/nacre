//! A polkit authentication agent: when an app asks for administrator rights (pkexec, "Install", mount a disk, change a
//! system setting), polkitd calls this agent, Nacre shows a dialog, and the password is checked by polkit's own helper
//! (`polkit-agent-helper-1`), never by Nacre, which only passes the typed password on. Since polkit 127 the helper is
//! no longer setuid: systemd starts it as root for whoever connects to its socket.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

pub const AGENT_PATH: &str = "/org/glass/PolicyKit1/AuthenticationAgent";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";

/// One request from polkitd.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub cookie: String,
    pub action_id: String,
    pub message: String,
    pub details: Vec<(String, String)>,
    /// Who can authenticate: (uid, user name).
    pub identities: Vec<(u32, String)>,
}

#[derive(Debug)]
pub enum Event {
    Begin(Request),
    Cancel(String),
}

type Waiters = Arc<Mutex<HashMap<String, futures_channel::oneshot::Sender<bool>>>>;

struct Service {
    tx: Sender<Event>,
    waiters: Waiters,
}

fn user_name(uid: u32) -> String {
    std::fs::read_to_string("/etc/passwd").ok().and_then(|t| t.lines().find_map(|l| { let f: Vec<&str> = l.split(':').collect(); (f.len() > 2 && f[2].parse::<u32>().ok() == Some(uid)).then(|| f[0].to_string()) })).unwrap_or_else(|| uid.to_string())
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Service {
    async fn begin_authentication(&self, action_id: String, message: String, _icon_name: String, details: HashMap<String, String>, cookie: String, identities: Vec<(String, HashMap<String, OwnedValue>)>) -> zbus::fdo::Result<()> {
        let ids: Vec<(u32, String)> = identities
            .iter()
            .filter(|(kind, _)| kind == "unix-user")
            .filter_map(|(_, d)| d.get("uid").and_then(|v| u32::try_from(v.clone()).ok()))
            .map(|uid| (uid, user_name(uid)))
            .collect();
        let (otx, orx) = futures_channel::oneshot::channel();
        self.waiters.lock().unwrap().insert(cookie.clone(), otx);
        let mut d: Vec<(String, String)> = details.into_iter().collect();
        d.sort();
        let _ = self.tx.send(Event::Begin(Request { cookie: cookie.clone(), action_id, message, details: d, identities: ids }));
        match orx.await {
            Ok(true) => Ok(()),
            _ => Err(zbus::fdo::Error::Failed("org.freedesktop.PolicyKit1.Error.Cancelled".into())),
        }
    }
    fn cancel_authentication(&self, cookie: String) {
        if let Some(w) = self.waiters.lock().unwrap().remove(&cookie) {
            let _ = w.send(false);
        }
        let _ = self.tx.send(Event::Cancel(cookie));
    }
}

pub struct Agent {
    pub rx: Receiver<Event>,
    waiters: Waiters,
    conn: Connection,
}
impl Agent {
    /// Answer polkitd: `true` once the helper said SUCCESS, `false` if the user cancelled or authentication failed for good.
    pub fn respond(&self, cookie: &str, ok: bool) {
        if let Some(w) = self.waiters.lock().unwrap().remove(cookie) {
            let _ = w.send(ok);
        }
    }
    pub fn unique_name(&self) -> String {
        self.conn.unique_name().map(|n| n.to_string()).unwrap_or_default()
    }
}

/// Become the authentication agent of login session `session_id` on the system bus (or the bus at `address`).
pub fn start(address: Option<&str>, session_id: &str) -> Result<Agent, String> {
    let (tx, rx) = channel();
    let waiters: Waiters = Arc::new(Mutex::new(HashMap::new()));
    let svc = Service { tx, waiters: waiters.clone() };
    let builder = match address {
        Some(a) => zbus::blocking::connection::Builder::address(a),
        None => zbus::blocking::connection::Builder::system(),
    }
    .map_err(|e| format!("bus: {e}"))?;
    let conn = builder.serve_at(AGENT_PATH, svc).map_err(|e| format!("serve: {e}"))?.build().map_err(|e| format!("connect: {e}"))?;
    let mut subject: HashMap<&str, Value> = HashMap::new();
    subject.insert("session-id", Value::from(session_id));
    let locale = std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into());
    conn.call_method(Some(AUTHORITY), AUTHORITY_PATH, Some("org.freedesktop.PolicyKit1.Authority"), "RegisterAuthenticationAgent", &(("unix-session", subject), locale, AGENT_PATH))
        .map_err(|e| format!("could not register with polkit ({e}); another agent may already be running for this session"))?;
    Ok(Agent { rx, waiters, conn })
}

/// The password helper: `polkit-agent-helper-1` (override with GLASS_POLKIT_HELPER for tests).
pub fn helper_path() -> String {
    std::env::var("GLASS_POLKIT_HELPER").unwrap_or_else(|_| "/usr/lib/polkit-1/polkit-agent-helper-1".into())
}

/// Where systemd offers the helper (override with GLASS_POLKIT_SOCKET; not used when a stand-in helper is given).
fn helper_socket() -> Option<PathBuf> {
    std::env::var_os("GLASS_POLKIT_SOCKET").map(PathBuf::from).or_else(|| std::env::var_os("GLASS_POLKIT_HELPER").is_none().then(|| "/run/polkit/agent-helper.socket".into()))
}

/// Authenticate `user` with `password` through the helper. Blocks: run it on a thread.
pub fn authenticate(user: &str, cookie: &str, password: &str) -> Result<bool, String> {
    authenticate_via(helper_socket().as_deref(), &helper_path(), user, cookie, password)
}

/// The socket when there is one; else the setuid helper of older polkit.
fn authenticate_via(socket: Option<&Path>, helper: &str, user: &str, cookie: &str, password: &str) -> Result<bool, String> {
    if let Some(Ok(mut stream)) = socket.map(UnixStream::connect) {
        // over the socket the user's name is a line too, not an argument
        writeln!(stream, "{user}").map_err(|e| e.to_string())?;
        let answers = stream.try_clone().map_err(|e| e.to_string())?;
        return converse(answers, stream, cookie, password);
    }
    let mut child = std::process::Command::new(helper).arg(user).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().map_err(|e| format!("cannot start the polkit helper: {e}"))?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let result = converse(stdout, stdin, cookie, password);
    let _ = child.wait();
    result
}

/// We write the cookie; the helper asks ("PAM_PROMPT_ECHO_OFF <prompt>") and we answer with the password; it ends with
/// SUCCESS or FAILURE. A failure before it asked anything is not a wrong password, and is reported as what it said.
fn converse(from: impl Read, mut to: impl Write, cookie: &str, password: &str) -> Result<bool, String> {
    writeln!(to, "{cookie}").map_err(|e| e.to_string())?;
    let (mut answered, mut said) = (false, String::new());
    for line in BufReader::new(from).lines().map_while(Result::ok) {
        if line.starts_with("PAM_PROMPT_ECHO_OFF") || line.starts_with("PAM_PROMPT_ECHO_ON") {
            if answered {
                break; // asking for more than a password: not supported
            }
            answered = true;
            writeln!(to, "{password}").map_err(|e| e.to_string())?;
        } else if let Some(m) = line.strip_prefix("PAM_ERROR_MSG ").or_else(|| line.strip_prefix("PAM_TEXT_INFO ")) {
            said = m.trim().to_string();
        } else if line.starts_with("SUCCESS") {
            return Ok(true);
        } else if line.starts_with("FAILURE") {
            if answered {
                return Ok(false);
            }
            return Err(if said.is_empty() { "The password could not be checked".into() } else { said });
        }
    }
    Err("the helper ended without an answer".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn the_password_goes_through_the_helpers_socket() {
        let path = std::env::temp_dir().join(format!("nacre-polkit-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let server = UnixListener::bind(&path).unwrap();
        let helper = std::thread::spawn(move || {
            let mut heard = vec![];
            for _ in 0..2 {
                let (mut s, _) = server.accept().unwrap();
                let mut lines = BufReader::new(s.try_clone().unwrap()).lines().map(Result::unwrap);
                let (user, cookie) = (lines.next().unwrap(), lines.next().unwrap());
                writeln!(s, "PAM_PROMPT_ECHO_OFF Password: ").unwrap();
                let password = lines.next().unwrap();
                writeln!(s, "{}", if password == "sesame" { "SUCCESS" } else { "FAILURE" }).unwrap();
                heard.push((user, cookie));
            }
            heard
        });
        // the program must never be started while the socket answers
        assert_eq!(authenticate_via(Some(&path), "/nonexistent", "ada", "c1", "sesame"), Ok(true));
        assert_eq!(authenticate_via(Some(&path), "/nonexistent", "ada", "c2", "wrong"), Ok(false));
        assert_eq!(helper.join().unwrap(), [("ada".to_string(), "c1".to_string()), ("ada".to_string(), "c2".to_string())]);
        let _ = std::fs::remove_file(&path);
        // without a socket the program is used
        assert!(authenticate_via(Some(&path), "/nonexistent", "ada", "c", "x").unwrap_err().contains("cannot start"));
        // a helper that cannot work says why, and that is not "wrong password"
        let broken = b"PAM_ERROR_MSG needs to be setuid root\nFAILURE\n";
        assert_eq!(converse(&broken[..], std::io::sink(), "c", "x"), Err("needs to be setuid root".to_string()));
    }

    /// Run by hand: asks this computer's real helper about a user who does not exist, so no account is tried.
    #[test]
    #[ignore]
    fn the_real_helper_answers_over_its_socket() {
        let path = Path::new("/run/polkit/agent-helper.socket");
        assert_eq!(authenticate_via(Some(path), "/nonexistent", "nacre-no-such-user", "no-such-cookie", "x"), Ok(false));
    }
}
