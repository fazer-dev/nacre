//! The greetd IPC protocol (https://man.sr.ht/~kennylevinsen/greetd/): a login screen talks to greetd over the unix socket
//! named by $GREETD_SOCK. Messages are JSON, each preceded by its length as a native-endian u32.
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    CreateSession { username: String },
    PostAuthMessageResponse { response: Option<String> },
    StartSession { cmd: Vec<String>, env: Vec<String> },
    CancelSession,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum AuthMessageType {
    Visible,
    Secret,
    Info,
    Error,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorType {
    Error,
    AuthError,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Success,
    Error { error_type: ErrorType, description: String },
    AuthMessage { auth_message_type: AuthMessageType, auth_message: String },
}

pub fn write_msg<W: Write, T: Serialize>(w: &mut W, msg: &T) -> std::io::Result<()> {
    let body = serde_json::to_vec(msg).map_err(std::io::Error::other)?;
    w.write_all(&(body.len() as u32).to_ne_bytes())?;
    w.write_all(&body)?;
    w.flush()
}
pub fn read_msg<R: Read, T: for<'de> Deserialize<'de>>(r: &mut R) -> std::io::Result<T> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_ne_bytes(len) as usize;
    if len > 1 << 20 {
        return Err(std::io::Error::other("greetd message too large"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(std::io::Error::other)
}

/// What the login screen has to show next.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Ask for a secret (password) or visible text; `prompt` is greetd's wording ("Password:").
    Ask { prompt: String, secret: bool },
    /// Information or an error from PAM to display; nothing to answer.
    Notice { text: String, error: bool },
    /// Wrong password / failed: back to the start for another try.
    Failed(String),
    /// Signed in; the session has been started and the greeter should exit.
    Started,
}

/// One login attempt against greetd over any stream. The greeter drives this; tests drive it with a fake server.
pub struct Login<S: Read + Write> {
    s: S,
}
impl<S: Read + Write> Login<S> {
    pub fn new(s: S) -> Login<S> {
        Login { s }
    }
    fn send(&mut self, r: &Request) -> std::io::Result<Response> {
        write_msg(&mut self.s, r)?;
        read_msg(&mut self.s)
    }
    fn map(&mut self, r: Response, cmd: &[String]) -> std::io::Result<Step> {
        Ok(match r {
            Response::Success => {
                // authentication finished: start the chosen session
                match self.send(&Request::StartSession { cmd: cmd.to_vec(), env: vec![] })? {
                    Response::Success => Step::Started,
                    Response::Error { description, .. } => Step::Failed(description),
                    Response::AuthMessage { .. } => Step::Failed("unexpected question while starting the session".into()),
                }
            }
            Response::Error { description, .. } => {
                let _ = self.send(&Request::CancelSession);
                Step::Failed(if description.is_empty() { "Login failed".into() } else { description })
            }
            Response::AuthMessage { auth_message_type, auth_message } => match auth_message_type {
                AuthMessageType::Secret => Step::Ask { prompt: auth_message, secret: true },
                AuthMessageType::Visible => Step::Ask { prompt: auth_message, secret: false },
                AuthMessageType::Info => Step::Notice { text: auth_message, error: false },
                AuthMessageType::Error => Step::Notice { text: auth_message, error: true },
            },
        })
    }
    /// Begin signing in `username`; `cmd` is the session to start on success.
    pub fn begin(&mut self, username: &str, cmd: &[String]) -> std::io::Result<Step> {
        let r = self.send(&Request::CreateSession { username: username.into() })?;
        self.map(r, cmd)
    }
    /// Answer the last question (None acknowledges an info/error notice).
    pub fn answer(&mut self, response: Option<String>, cmd: &[String]) -> std::io::Result<Step> {
        let r = self.send(&Request::PostAuthMessageResponse { response })?;
        self.map(r, cmd)
    }
    pub fn cancel(&mut self) -> std::io::Result<()> {
        let _ = self.send(&Request::CancelSession)?;
        Ok(())
    }
}
impl Login<std::os::unix::net::UnixStream> {
    /// Connect to the greetd that started us.
    pub fn connect() -> std::io::Result<Self> {
        let path = std::env::var("GREETD_SOCK").map_err(|_| std::io::Error::other("GREETD_SOCK is not set: not started by greetd"))?;
        Ok(Login::new(std::os::unix::net::UnixStream::connect(path)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    /// A tiny greetd: accepts the password "correct horse" for user "ada".
    fn fake_greetd(mut s: UnixStream) -> std::thread::JoinHandle<Vec<Request>> {
        std::thread::spawn(move || {
            let mut seen = vec![];
            let mut user = String::new();
            while let Ok(req) = read_msg::<_, Request>(&mut s) {
                seen.push(req.clone());
                let resp = match req {
                    Request::CreateSession { username } => {
                        user = username;
                        Response::AuthMessage { auth_message_type: AuthMessageType::Secret, auth_message: "Password: ".into() }
                    }
                    Request::PostAuthMessageResponse { response } => {
                        if user == "ada" && response.as_deref() == Some("correct horse") {
                            Response::Success
                        } else {
                            Response::Error { error_type: ErrorType::AuthError, description: "Authentication failed".into() }
                        }
                    }
                    Request::StartSession { .. } => Response::Success,
                    Request::CancelSession => Response::Success,
                };
                if write_msg(&mut s, &resp).is_err() {
                    break;
                }
            }
            seen
        })
    }

    #[test]
    fn messages_round_trip_in_greetds_wire_format() {
        let mut buf = vec![];
        write_msg(&mut buf, &Request::CreateSession { username: "ada".into() }).unwrap();
        let len = u32::from_ne_bytes(buf[..4].try_into().unwrap()) as usize;
        assert_eq!(&buf[4..], br#"{"type":"create_session","username":"ada"}"#);
        assert_eq!(len, buf.len() - 4);
        let back: Request = read_msg(&mut &buf[..]).unwrap();
        assert_eq!(back, Request::CreateSession { username: "ada".into() });
        let r: Response = read_msg(&mut &{
            let mut b = vec![];
            write_msg(&mut b, &serde_json::json!({"type":"auth_message","auth_message_type":"secret","auth_message":"Password: "})).unwrap();
            b
        }[..])
        .unwrap();
        assert_eq!(r, Response::AuthMessage { auth_message_type: AuthMessageType::Secret, auth_message: "Password: ".into() });
        assert!(read_msg::<_, Request>(&mut &[255u8, 255, 255, 255][..]).is_err(), "absurd lengths are refused");
    }

    #[test]
    fn a_full_login_with_the_right_password_starts_the_session() {
        let (a, b) = UnixStream::pair().unwrap();
        let server = fake_greetd(b);
        let cmd = vec!["glass-start".to_string()];
        let mut l = Login::new(a);
        assert_eq!(l.begin("ada", &cmd).unwrap(), Step::Ask { prompt: "Password: ".into(), secret: true });
        assert_eq!(l.answer(Some("correct horse".into()), &cmd).unwrap(), Step::Started);
        drop(l);
        let seen = server.join().unwrap();
        assert_eq!(seen.last(), Some(&Request::StartSession { cmd, env: vec![] }));
    }

    #[test]
    fn a_wrong_password_fails_cleanly_and_the_session_is_cancelled_so_one_can_retry() {
        let (a, b) = UnixStream::pair().unwrap();
        let server = fake_greetd(b);
        let cmd = vec!["glass-start".to_string()];
        let mut l = Login::new(a);
        l.begin("ada", &cmd).unwrap();
        assert_eq!(l.answer(Some("wrong".into()), &cmd).unwrap(), Step::Failed("Authentication failed".into()));
        // retry on the same connection
        assert!(matches!(l.begin("ada", &cmd).unwrap(), Step::Ask { .. }));
        assert_eq!(l.answer(Some("correct horse".into()), &cmd).unwrap(), Step::Started);
        drop(l);
        let seen = server.join().unwrap();
        assert!(seen.contains(&Request::CancelSession), "a failed attempt is cancelled before the next one");
    }
}
