//! Saved computers, the ones in your own SSH configuration, and the command lines made from them. Nothing here ever
//! changes `~/.ssh/config`, and no password or passphrase is kept anywhere: ssh asks for them itself, in the terminal.
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Host {
    pub id: u32,
    pub name: String,
    /// Host name or address.
    pub address: String,
    pub user: String,
    /// 0 = ssh's usual (22, or what your configuration says).
    pub port: u16,
    /// A private key file ("" = ssh's usual choice).
    pub key: String,
    /// Computers to go through first: "user@host[:port]", comma separated.
    pub jump: String,
    /// Port forwards, one per entry: "L 8080:localhost:80", "R 9000:localhost:9000" or "D 1080".
    pub forwards: Vec<String>,
    /// From your SSH configuration (connected to by its alias, not saved here).
    #[serde(skip)]
    pub from_config: bool,
}

/// A host name, address or alias that cannot be mistaken for an option or smuggle in anything else.
pub fn valid_address(s: &str) -> bool {
    !s.is_empty() && s.len() <= 255 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:%[]".contains(c))
}
pub fn valid_user(s: &str) -> bool {
    s.len() <= 64 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || ".-_$\\".contains(c))
}
fn valid_jump(s: &str) -> bool {
    s.split(',').all(|hop| {
        let (user, rest) = hop.split_once('@').map_or(("", hop), |(u, r)| (u, r));
        valid_user(user) && valid_address(rest)
    })
}
/// ("-L", "8080:localhost:80") from "L 8080:localhost:80".
pub fn forward(spec: &str) -> Result<(&'static str, String), String> {
    let bad = || format!("\"{spec}\" is not a forward. Write L 8080:localhost:80, R 9000:localhost:9000 or D 1080.");
    let (kind, rest) = spec.trim().split_once(char::is_whitespace).ok_or_else(bad)?;
    let rest = rest.trim();
    let port = |p: &str| p.parse::<u16>().is_ok_and(|p| p > 0);
    // bind address (optional), port, then host and port; brackets keep an IPv6 address together
    let mut parts = vec![String::new()];
    let mut inside = false;
    for c in rest.chars() {
        match c {
            '[' => inside = true,
            ']' => inside = false,
            ':' if !inside => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        parts.last_mut().expect("one at least").push(c);
    }
    let ok = !rest.starts_with('-') && parts.iter().all(|p| !p.is_empty() && (valid_address(p) || p == "*"));
    let (flag, ok) = match kind.to_ascii_uppercase().as_str() {
        "L" => ("-L", ok && matches!(parts.len(), 3 | 4) && port(&parts[parts.len() - 3]) && port(&parts[parts.len() - 1])),
        "R" => ("-R", ok && matches!(parts.len(), 3 | 4) && port(&parts[parts.len() - 3]) && port(&parts[parts.len() - 1])),
        "D" => ("-D", ok && matches!(parts.len(), 1 | 2) && port(&parts[parts.len() - 1])),
        _ => return Err(bad()),
    };
    if ok { Ok((flag, rest.to_string())) } else { Err(bad()) }
}

/// What to do with a computer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// A shell, with its forwards.
    Shell,
    /// Only the forwards.
    Tunnel,
    /// Files, over sftp.
    Files,
    /// Put your public key there, so that no password is asked again.
    CopyKey,
    /// Try to sign in without asking anything.
    Test,
}

impl Host {
    pub fn check(&self) -> Result<(), String> {
        if !valid_address(&self.address) {
            return Err("Give the computer's name or address (letters, numbers, dots and hyphens).".into());
        }
        if !valid_user(&self.user) {
            return Err("That user name has characters ssh would not take.".into());
        }
        if !self.jump.is_empty() && !valid_jump(&self.jump) {
            return Err("Jump computers are written user@host, with commas between.".into());
        }
        if self.key.starts_with('-') || self.key.chars().any(char::is_control) {
            return Err("That is not a key file.".into());
        }
        for f in &self.forwards {
            forward(f)?;
        }
        Ok(())
    }
    pub fn title(&self) -> &str {
        if self.name.is_empty() { &self.address } else { &self.name }
    }
    /// "user@address:port"
    pub fn target(&self) -> String {
        let user = if self.user.is_empty() { String::new() } else { format!("{}@", self.user) };
        let port = if self.port == 0 || self.port == 22 { String::new() } else { format!(":{}", self.port) };
        format!("{user}{}{port}", self.address)
    }
    fn destination(&self) -> String {
        if self.user.is_empty() { self.address.clone() } else { format!("{}@{}", self.user, self.address) }
    }
    /// The command for an action. `public_key` is the file `CopyKey` installs.
    pub fn command(&self, action: Action, home: &Path, public_key: Option<&Path>) -> Result<Vec<String>, String> {
        self.check()?;
        let mut a: Vec<String> = vec![match action {
            Action::Files => "sftp",
            Action::CopyKey => "ssh-copy-id",
            _ => "ssh",
        }.into()];
        if self.port != 0 {
            a.extend([if action == Action::Files { "-P" } else { "-p" }.to_string(), self.port.to_string()]);
        }
        let key = expand(&self.key, home);
        if action == Action::CopyKey {
            let public = public_key.map(Path::to_path_buf).or_else(|| (!self.key.is_empty()).then(|| PathBuf::from(format!("{}.pub", key.display())))).ok_or("Choose or make a key first (the Keys page).")?;
            a.extend(["-i".into(), public.display().to_string()]);
            if !self.jump.is_empty() {
                a.extend(["-o".into(), format!("ProxyJump={}", self.jump)]);
            }
            a.push(self.destination());
            return Ok(a);
        }
        if !self.key.is_empty() {
            a.extend(["-i".into(), key.display().to_string()]);
        }
        if !self.jump.is_empty() {
            a.extend(["-J".into(), self.jump.clone()]);
        }
        match action {
            Action::Shell | Action::Tunnel => {
                for f in &self.forwards {
                    let (flag, spec) = forward(f)?;
                    a.extend([flag.to_string(), spec]);
                }
                if action == Action::Tunnel {
                    if self.forwards.is_empty() && !self.from_config {
                        return Err("A tunnel needs at least one forward.".into());
                    }
                    a.extend(["-N".into(), "-v".into(), "-o".into(), "ExitOnForwardFailure=yes".into()]);
                }
                a.extend(["-o".into(), "ServerAliveInterval=30".into()]);
            }
            // never asks anything, so an unknown computer's key is not accepted behind your back
            Action::Test => a.extend(["-o".into(), "BatchMode=yes".into(), "-o".into(), "ConnectTimeout=8".into(), "-o".into(), "ClearAllForwardings=yes".into()]),
            _ => {}
        }
        a.push("--".into());
        a.push(self.destination());
        if action == Action::Test {
            a.push("true".into());
        }
        Ok(a)
    }
}

/// What a failed test means, from what ssh said.
pub fn explain(stderr: &str) -> String {
    let s = stderr.to_ascii_lowercase();
    if s.contains("remote host identification has changed") {
        "The computer's identity has changed since last time. If you know why (it was reinstalled), use Forget identity; otherwise do not connect.".into()
    } else if s.contains("host key verification failed") {
        "This computer is new to you. Connect once, check its fingerprint and accept it.".into()
    } else if s.contains("permission denied") {
        "It answers, but does not accept your key without a password. Connect to type the password, or use Copy my key.".into()
    } else if s.contains("could not resolve") {
        "No computer has that name.".into()
    } else if s.contains("connection refused") {
        "The computer is there but no SSH server answers on that port.".into()
    } else if s.contains("timed out") || s.contains("no route to host") || s.contains("unreachable") {
        "No answer: it may be off, on another network, or behind a firewall.".into()
    } else {
        stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("The connection failed.").trim().chars().take(240).collect()
    }
}

/// `~/…` in a path.
pub fn expand(p: &str, home: &Path) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(p),
    }
}

/// The named computers of `~/.ssh/config` and the files it includes (one level). Patterns are left out.
pub fn from_ssh_config(home: &Path) -> Vec<Host> {
    let ssh = home.join(".ssh");
    let mut files = vec![ssh.join("config")];
    let mut out: Vec<Host> = vec![];
    let mut i = 0;
    while i < files.len() && i < 40 {
        let first = i == 0;
        let text = std::fs::read_to_string(&files[i]).unwrap_or_default();
        i += 1;
        let mut open: Vec<usize> = vec![];
        for line in text.lines() {
            let line = line.trim();
            let Some((word, rest)) = line.split_once([' ', '\t', '=']) else { continue };
            let rest = rest.trim_start_matches([' ', '\t', '=']).trim().trim_matches('"');
            match word.to_ascii_lowercase().as_str() {
                "include" if first => {
                    for pattern in rest.split_whitespace() {
                        let path = expand(pattern, home);
                        let path = if path.is_absolute() { path } else { ssh.join(path) };
                        files.extend(matching(&path));
                    }
                }
                "host" => {
                    open.clear();
                    for name in rest.split_whitespace().filter(|n| !n.contains(['*', '?', '!']) && valid_address(n)) {
                        if !out.iter().any(|h| h.address == name) {
                            open.push(out.len());
                            out.push(Host { name: name.into(), address: name.into(), from_config: true, ..Default::default() });
                        }
                    }
                }
                "match" => open.clear(),
                // shown only: ssh reads these itself when connecting by the alias
                "hostname" => open.iter().for_each(|&k| out[k].name = format!("{} ({rest})", out[k].address)),
                "user" => open.iter().filter(|_| valid_user(rest)).for_each(|&k| out[k].user = rest.into()),
                _ => {}
            }
        }
    }
    out.sort_by_key(|h| h.address.to_lowercase());
    out
}
/// The files a path with `*` in its last part names.
fn matching(path: &Path) -> Vec<PathBuf> {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return vec![] };
    let Some((before, after)) = name.split_once('*') else { return vec![path.to_path_buf()] };
    let Some(dir) = path.parent() else { return vec![] };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.len() >= before.len() + after.len() && n.starts_with(before) && n.ends_with(after))).collect();
    v.sort();
    v
}

/// The saved computers (`ssh-hosts.json` in the Nacre configuration folder).
pub struct Book {
    file: PathBuf,
    pub hosts: Vec<Host>,
}
impl Book {
    /// A damaged file is set aside, never overwritten.
    pub fn load(config: &Path) -> (Book, Option<String>) {
        let file = config.join("ssh-hosts.json");
        let (hosts, notice) = match std::fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<Vec<Host>>(&text) {
                Ok(h) => (h, None),
                Err(_) => {
                    let aside = file.with_extension(format!("json.damaged-{}", std::process::id()));
                    let kept = std::fs::rename(&file, &aside).is_ok();
                    (vec![], Some(if kept { format!("The saved computers could not be read. The file was kept as {}", aside.display()) } else { "The saved computers could not be read.".into() }))
                }
            },
            Err(_) => (vec![], None),
        };
        (Book { file, hosts }, notice)
    }
    fn write(&self) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("Not saved: {e}");
        if let Some(d) = self.file.parent() {
            std::fs::create_dir_all(d).map_err(fail)?;
        }
        let part = self.file.with_extension("json.new");
        let text = serde_json::to_string_pretty(&self.hosts).map_err(|e| format!("Not saved: {e}"))?;
        let mut f = std::fs::OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(&part).map_err(fail)?;
        f.write_all(text.as_bytes()).map_err(fail)?;
        std::fs::rename(part, &self.file).map_err(fail)
    }
    /// Add (id 0) or replace; returns its id.
    pub fn save(&mut self, mut host: Host) -> Result<u32, String> {
        host.check()?;
        host.from_config = false;
        if host.id == 0 || !self.hosts.iter().any(|h| h.id == host.id) {
            host.id = self.hosts.iter().map(|h| h.id).max().unwrap_or(0) + 1;
        }
        let id = host.id;
        match self.hosts.iter_mut().find(|h| h.id == id) {
            Some(h) => *h = host,
            None => self.hosts.push(host),
        }
        self.hosts.sort_by_key(|h| h.title().to_lowercase());
        self.write()?;
        Ok(id)
    }
    pub fn delete(&mut self, id: u32) -> Result<(), String> {
        self.hosts.retain(|h| h.id != id);
        self.write()
    }
}

/// A key pair in `~/.ssh`.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyFile {
    pub name: String,
    pub public: PathBuf,
    /// The public key's one line.
    pub line: String,
    /// "ED25519", "RSA"…
    pub kind: String,
    pub has_private: bool,
}
pub fn keys(home: &Path) -> Vec<KeyFile> {
    let mut v: Vec<KeyFile> = std::fs::read_dir(home.join(".ssh")).into_iter().flatten().flatten().filter_map(|e| {
        let public = e.path();
        if public.extension()? != "pub" {
            return None;
        }
        let line = std::fs::read_to_string(&public).ok()?.lines().next()?.trim().to_string();
        let kind = line.split_whitespace().next()?;
        let kind = match kind {
            "ssh-ed25519" => "ED25519",
            "ssh-rsa" => "RSA",
            k if k.starts_with("ecdsa-") => "ECDSA",
            k if k.starts_with("sk-") => "Security key",
            _ => return None,
        };
        let private = public.with_extension("");
        Some(KeyFile { name: private.file_name()?.to_string_lossy().into_owned(), kind: kind.into(), has_private: private.is_file(), public, line })
    }).collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}
/// The command that makes a new key; ssh-keygen asks for the passphrase itself.
pub fn new_key(home: &Path, name: &str, comment: &str) -> Result<Vec<String>, String> {
    if name.is_empty() || name.len() > 60 || name.starts_with(['.', '-']) || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
        return Err("Name the key with letters, numbers, dots, hyphens or underscores.".into());
    }
    if ["config", "known_hosts", "authorized_keys"].contains(&name) || name.ends_with(".pub") {
        return Err("That name is taken by SSH itself.".into());
    }
    let file = home.join(".ssh").join(name);
    if file.symlink_metadata().is_ok() || file.with_file_name(format!("{name}.pub")).symlink_metadata().is_ok() {
        return Err(format!("There is already a key called {name}. It is not replaced."));
    }
    let comment: String = comment.chars().filter(|c| !c.is_control()).take(100).collect();
    Ok(vec!["ssh-keygen".into(), "-t".into(), "ed25519".into(), "-a".into(), "64".into(), "-f".into(), file.display().to_string(), "-C".into(), comment])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_cannot_be_turned_into_options() {
        let h = Host { address: "box.lan".into(), user: "ada".into(), port: 2222, key: "~/.ssh/work".into(), jump: "ada@gate:22".into(), forwards: vec!["L 8080:localhost:80".into(), "D 1080".into()], ..Default::default() };
        let home = Path::new("/home/x");
        let shell = h.command(Action::Shell, home, None).unwrap();
        assert_eq!(shell.join(" "), "ssh -p 2222 -i /home/x/.ssh/work -J ada@gate:22 -L 8080:localhost:80 -D 1080 -o ServerAliveInterval=30 -- ada@box.lan");
        assert_eq!(h.command(Action::Files, home, None).unwrap()[..3], ["sftp", "-P", "2222"]);
        assert_eq!(h.command(Action::CopyKey, home, None).unwrap().join(" "), "ssh-copy-id -p 2222 -i /home/x/.ssh/work.pub -o ProxyJump=ada@gate:22 ada@box.lan");
        let test = h.command(Action::Test, home, None).unwrap();
        assert!(test.contains(&"BatchMode=yes".to_string()) && !test.contains(&"-L".to_string()) && test.ends_with(&["--".into(), "ada@box.lan".into(), "true".into()]));
        for bad in [Host { address: "-oProxyCommand=sh".into(), ..h.clone() }, Host { address: "a b".into(), ..h.clone() }, Host { address: "a;b".into(), ..h.clone() }, Host { user: "-l".into(), ..h.clone() }, Host { user: "a@b".into(), ..h.clone() }, Host { jump: "-oX".into(), ..h.clone() }, Host { jump: "a@$(x)".into(), ..h.clone() }, Host { key: "-x".into(), ..h.clone() }, Host { forwards: vec!["L -oX".into()], ..h.clone() }] {
            assert!(bad.command(Action::Shell, home, None).is_err(), "{bad:?}");
        }
        for good in ["L 127.0.0.1:8080:db:5432", "R 9000:localhost:9000", "d 1080", "L 8080:[::1]:80"] {
            assert!(forward(good).is_ok(), "{good}");
        }
        for bad in ["8080:x:80", "L 8080", "L 0:x:80", "L 8080:x:99999", "X 1", "D 80:x:80", "L 80::80"] {
            assert!(forward(bad).is_err(), "{bad}");
        }
        assert!(Host { address: "fe80::1%eth0".into(), ..Default::default() }.check().is_ok());
        assert!(Host { address: "x".into(), ..Default::default() }.command(Action::Tunnel, home, None).is_err());
    }
}
