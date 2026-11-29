//! This computer as a host: Sunshine's service and its own web interface on this computer (for pairing). The sign-in
//! is given to `curl` on its standard input, never on a command line, and is not stored.
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

pub const FLATPAK: &str = "dev.lizardbyte.app.Sunshine";
/// The names Sunshine's service goes by.
pub const UNITS: [&str; 2] = ["app-dev.lizardbyte.app.Sunshine.service", "sunshine.service"];
pub const WEB: &str = "https://localhost:47990";
/// Where its web interface answers (tests point this at their own).
fn web() -> String {
    std::env::var("GLASS_SUNSHINE_URL").ok().filter(|u| u.starts_with("https://localhost:") || u.starts_with("https://127.0.0.1:")).unwrap_or_else(|| WEB.into())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Login {
    pub user: String,
    pub password: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub uuid: String,
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t"))
}
/// The configuration `curl` reads for one request.
pub fn request(path: &str, login: Option<&Login>, body: Option<&Value>) -> String {
    // Sunshine's certificate is its own; the address is this computer itself
    let mut c = format!("url = {}\ninsecure\nsilent\nnoproxy = \"*\"\nmax-time = 12\nwrite-out = \"\\n%{{http_code}}\"\n", quoted(&format!("{}{path}", web())));
    if let Some(l) = login {
        c.push_str(&format!("user = {}\n", quoted(&format!("{}:{}", l.user, l.password))));
    }
    if let Some(b) = body {
        c.push_str(&format!("header = \"Content-Type: application/json\"\ndata-raw = {}\n", quoted(&b.to_string())));
    }
    c
}
fn call(curl: &str, path: &str, login: Option<&Login>, body: Option<&Value>) -> Result<Value, String> {
    let mut child = Command::new(curl).args(["--disable", "--config", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("curl: {e}"))?;
    child.stdin.take().expect("piped").write_all(request(path, login, body).as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    answer(&String::from_utf8_lossy(&out.stdout))
}
/// What the reply (body, then the status on its own line) means.
pub fn answer(text: &str) -> Result<Value, String> {
    let (body, code) = text.rsplit_once('\n').unwrap_or(("", text));
    match code.trim() {
        "200" => {
            let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            // some answers say no inside a success
            if v["status"] == Value::Bool(false) || v["status"] == "false" {
                return Err(v["error"].as_str().unwrap_or("Sunshine refused. Check the PIN: it only works while the other computer is waiting.").to_string());
            }
            Ok(v)
        }
        "401" => Err("Sunshine did not accept that user name and password.".into()),
        "000" | "" => Err("Sunshine does not answer. Is it running?".into()),
        "400" => Err(serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"].as_str().map(str::to_string)).unwrap_or_else(|| "Sunshine did not take that.".into())),
        code => Err(format!("Sunshine answered with error {code}.")),
    }
}

/// The first sign-in (when Sunshine has none yet).
pub fn set_login(curl: &str, new: &Login) -> Result<(), String> {
    if new.user.trim().is_empty() || new.password.len() < 4 {
        return Err("Choose a user name and a password of at least four characters.".into());
    }
    let body = json!({"currentUsername": "", "currentPassword": "", "newUsername": new.user, "newPassword": new.password, "confirmNewPassword": new.password});
    call(curl, "/api/password", None, Some(&body)).map(drop).map_err(|e| if e.contains("did not accept") { "Sunshine already has a sign-in. Type that one instead.".into() } else { e })
}
pub fn pair(curl: &str, login: &Login, pin: &str, name: &str) -> Result<(), String> {
    if pin.len() != 4 || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err("The PIN is the four digits shown on the other computer.".into());
    }
    let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    let name = if name.trim().is_empty() { "Computer".to_string() } else { name };
    call(curl, "/api/pin", Some(login), Some(&json!({"pin": pin, "name": name}))).map(drop)
}
pub fn devices(curl: &str, login: &Login) -> Result<Vec<Device>, String> {
    let v = call(curl, "/api/clients/list", Some(login), None)?;
    Ok(v["named_certs"].as_array().into_iter().flatten().filter_map(|d| Some(Device { name: d["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Unnamed").chars().filter(|c| !c.is_control()).take(60).collect(), uuid: d["uuid"].as_str()?.to_string() })).collect())
}
pub fn unpair(curl: &str, login: &Login, uuid: &str) -> Result<(), String> {
    call(curl, "/api/clients/unpair", Some(login), Some(&json!({"uuid": uuid}))).map(drop)
}

/// Is "ask the router to open the ports" on in Sunshine's configuration?
pub fn upnp(home: &Path) -> bool {
    let text = std::fs::read_to_string(home.join(".config/sunshine/sunshine.conf")).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once('=')).any(|(k, v)| k.trim() == "upnp" && matches!(v.trim(), "enabled" | "on" | "true" | "1" | "yes"))
}
/// Set it, keeping every other line. The configuration as it was is kept once as `sunshine.conf.before-nacre`.
pub fn set_upnp(home: &Path, on: bool) -> Result<(), String> {
    let file = home.join(".config/sunshine/sunshine.conf");
    let fail = |e: std::io::Error| format!("{}: {e}", file.display());
    let old = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(fail(e)),
    };
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(fail)?;
    }
    let kept = file.with_extension("conf.before-nacre");
    if !old.is_empty() && !kept.exists() {
        std::fs::write(&kept, &old).map_err(fail)?;
    }
    let mut lines: Vec<String> = old.lines().filter(|l| l.split_once('=').is_none_or(|(k, _)| k.trim() != "upnp")).map(str::to_string).collect();
    lines.push(format!("upnp = {}", if on { "enabled" } else { "disabled" }));
    let part = file.with_extension("conf.new");
    std::fs::write(&part, lines.join("\n") + "\n").map_err(fail)?;
    std::fs::rename(part, &file).map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requests_keep_secrets_off_the_command_line_and_answers_are_understood() {
        let login = Login { user: "ada".into(), password: "pa\"ss\\ word".into() };
        let r = request("/api/pin", Some(&login), Some(&json!({"pin": "1234", "name": "a\"b"})));
        assert!(r.contains(r#"user = "ada:pa\"ss\\ word""#) && r.contains(r#"url = "https://localhost:47990/api/pin""#), "{r}");
        assert!(r.lines().all(|l| !l.is_empty()), "one setting a line");
        assert!(answer("{\"status\":true}\n200").is_ok());
        assert!(answer("{\"status\":false}\n200").is_err());
        assert!(answer("\n401").unwrap_err().contains("password"));
        assert!(answer("\n000").unwrap_err().contains("running"));
        assert!(pair("/bin/false", &login, "12a4", "x").is_err());
    }
}
