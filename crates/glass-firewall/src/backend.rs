//! Reaching ufw. Changing it takes the administrator: when this program is installed where only the administrator can
//! change it, one helper (this program, started with pkexec) stays for the session and answers checked requests, so the
//! password is asked once. Otherwise each request runs ufw through pkexec by itself.
use crate::ufw::{self, Action, Cmd, Dir, Facts};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const UFW: &str = "/usr/bin/ufw";
const END: char = '\u{4}';

pub trait Backend: Send {
    fn facts(&mut self) -> Facts;
    /// Run a checked request; `Status` returns the listing.
    fn call(&mut self, c: &Cmd) -> Result<String, String>;
}

fn run_ufw(prefix: &[&str], c: &Cmd) -> Result<String, String> {
    let mut cmd = if let [first, rest @ ..] = prefix {
        let mut x = Command::new(first);
        x.args(rest).arg(UFW);
        x
    } else {
        Command::new(UFW)
    };
    let o = cmd.args(c.argv()).env("LANG", "C").env("LC_ALL", "C").stdin(Stdio::null()).output().map_err(|e| format!("ufw: {e}"))?;
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).into_owned());
    }
    Err(match o.status.code() {
        Some(126) => "The administrator password was not given".into(),
        Some(127) if !prefix.is_empty() => "Administrator access was refused".into(),
        _ => String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("ufw failed").to_string(),
    })
}
/// A request carried out by someone who already is the administrator. Deleting checks the rule still reads as shown.
pub fn carry_out(c: &Cmd, ufw: &mut dyn FnMut(&Cmd) -> Result<String, String>) -> Result<String, String> {
    c.validate()?;
    if let Cmd::Delete { number, line } = c {
        let (_, rules) = ufw::parse_status(&ufw(&Cmd::Status)?);
        if !rules.iter().any(|r| r.number == *number && r.line == ufw::tidy(line)) {
            return Err("The rules have changed. Look again, then delete.".into());
        }
    }
    ufw(c)
}
/// The helper's side: one request per line, the answer, then a closing line. Ends when its input does.
pub fn serve(input: impl BufRead, mut output: impl Write, ufw: &mut dyn FnMut(&Cmd) -> Result<String, String>) {
    for line in input.lines() {
        let Ok(line) = line else { break };
        let answer = Cmd::parse(&line).map_err(String::from).and_then(|c| carry_out(&c, ufw));
        let r = match answer {
            Ok(text) => writeln!(output, "{}\n{END}OK", text.replace(END, "")),
            Err(e) => writeln!(output, "{END}ERR {}", e.replace('\n', " ")),
        };
        if r.and_then(|_| output.flush()).is_err() {
            break;
        }
    }
}
pub fn helper_main() {
    let stdin = std::io::stdin();
    serve(stdin.lock(), std::io::stdout(), &mut |c| run_ufw(&[], c));
}

/// May this program be run as the administrator? Only if nobody else can swap it for another.
pub fn trusted(exe: &Path) -> bool {
    let safe = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0);
    exe.is_absolute() && safe(exe) && exe.parent().is_some_and(safe)
}

struct Helper {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Helper {
    fn start(exe: &Path) -> Result<Helper, String> {
        let mut child = Command::new("pkexec").arg(exe).arg("--helper").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("pkexec: {e}"))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else { return Err("no connection to the helper".into()) };
        Ok(Helper { child, input, output: BufReader::new(output) })
    }
    fn call(&mut self, c: &Cmd) -> Option<Result<String, String>> {
        writeln!(self.input, "{}", c.line()).ok()?;
        self.input.flush().ok()?;
        let mut text = String::new();
        loop {
            let mut line = String::new();
            if self.output.read_line(&mut line).ok()? == 0 {
                return None;
            }
            if let Some(end) = line.trim_end().strip_prefix(END) {
                return Some(if end == "OK" { Ok(text) } else { Err(end.trim_start_matches("ERR ").to_string()) });
            }
            text.push_str(&line);
        }
    }
}
impl Drop for Helper {
    fn drop(&mut self) {
        // closing its input ends it
        let _ = self.child.try_wait();
    }
}

pub struct Real {
    exe: Option<PathBuf>,
    helper: Option<Helper>,
}
impl Real {
    pub fn new() -> Real {
        Real { exe: std::env::current_exe().ok().filter(|e| trusted(e)), helper: None }
    }
}
impl Backend for Real {
    fn facts(&mut self) -> Facts {
        let mut f = ufw::facts(Path::new("/"));
        f.installed &= Path::new(UFW).exists();
        f
    }
    fn call(&mut self, c: &Cmd) -> Result<String, String> {
        c.validate()?;
        let Some(exe) = self.exe.clone() else {
            return carry_out(c, &mut |c| run_ufw(&["pkexec"], c));
        };
        if self.helper.is_none() {
            self.helper = Some(Helper::start(&exe)?);
        }
        match self.helper.as_mut().and_then(|h| h.call(c)) {
            Some(r) => r,
            None => {
                self.helper = None;
                Err("The administrator password was not given".into())
            }
        }
    }
}

/// A pretend firewall (tests, and `GLASS_SERVICES=fake`).
pub struct Fake {
    pub facts: Facts,
    pub rules: Vec<String>,
    pub calls: Vec<String>,
    pub refuse: bool,
}
impl Fake {
    pub fn new() -> Fake {
        Fake { facts: Facts { installed: true, enabled: true, incoming: Some(Action::Deny), outgoing: Some(Action::Allow), logging: "low".into() }, rules: vec!["22/tcp                     LIMIT IN    Anywhere".into(), "445/tcp                    ALLOW IN    192.168.1.0/24".into()], calls: vec![], refuse: false }
    }
    fn answer(&mut self, c: &Cmd) -> Result<String, String> {
        match c {
            Cmd::Status => {
                if !self.facts.enabled {
                    return Ok("Status: inactive\n".into());
                }
                return Ok(format!("Status: active\n\n{}", self.rules.iter().enumerate().map(|(i, r)| format!("[{:2}] {r}\n", i + 1)).collect::<String>()));
            }
            Cmd::Enable => self.facts.enabled = true,
            Cmd::Disable => self.facts.enabled = false,
            Cmd::Default(a, Dir::In) => self.facts.incoming = Some(*a),
            Cmd::Default(a, Dir::Out) => self.facts.outgoing = Some(*a),
            Cmd::Add(r) => {
                let mut port = match (r.port.is_empty(), r.proto) {
                    (true, _) => "Anywhere".to_string(),
                    (false, ufw::Proto::Any) => r.port.clone(),
                    (false, p) => format!("{}/{}", r.port, p.word()),
                };
                if !r.on.is_empty() {
                    port = format!("{port} on {}", r.on);
                }
                let from = if r.from == "any" { "Anywhere".to_string() } else { r.from.clone() };
                let line = format!("{port:<27}{:<12}{from}", format!("{} {}", r.action.word().to_uppercase(), r.dir.word().to_uppercase()));
                if r.first {
                    self.rules.insert(0, line);
                } else {
                    self.rules.push(line);
                }
            }
            Cmd::Delete { number, .. } => {
                self.rules.remove(*number as usize - 1);
            }
            Cmd::Logging(l) => self.facts.logging = l.clone(),
        }
        Ok(String::new())
    }
}
impl Backend for Fake {
    fn facts(&mut self) -> Facts {
        self.facts.clone()
    }
    fn call(&mut self, c: &Cmd) -> Result<String, String> {
        self.calls.push(c.line());
        if self.refuse {
            return Err("The administrator password was not given".into());
        }
        let mut me = std::mem::replace(self, Fake { facts: Facts::default(), rules: vec![], calls: vec![], refuse: false });
        let r = carry_out(c, &mut |c| me.answer(c));
        *self = me;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_helper_answers_checked_requests_only() {
        let mut ran = vec![];
        let input = "status\nreset\ndelete 1 22/tcp ALLOW IN Anywhere\ndelete 1 something else\nenable\n";
        let mut out = vec![];
        serve(input.as_bytes(), &mut out, &mut |c| {
            ran.push(c.argv().join(" "));
            Ok(if *c == Cmd::Status { "Status: active\n[ 1] 22/tcp   ALLOW IN    Anywhere\n".into() } else { String::new() })
        });
        let out = String::from_utf8(out).unwrap();
        let ends: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix(END)).collect();
        assert_eq!(ends, ["OK", "ERR not a firewall request", "OK", "ERR The rules have changed. Look again, then delete.", "OK"], "{out}");
        assert_eq!(ran, ["status numbered", "status numbered", "--force delete 1", "status numbered", "--force enable"]);
    }
    #[test]
    fn only_a_program_nobody_else_can_change_runs_as_administrator() {
        assert!(trusted(Path::new("/usr/bin/env")));
        let mine = std::env::temp_dir().join(format!("nacre-helper-{}", std::process::id()));
        std::fs::write(&mine, "").unwrap();
        assert!(!trusted(&mine) && !trusted(Path::new("relative")));
        std::fs::remove_file(mine).unwrap();
    }
}
