//! What can be asked of ufw, checked strictly (the same checks run again in the helper, which runs as the administrator),
//! and what ufw says back.
use std::net::IpAddr;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Allow,
    Deny,
    Reject,
    /// Allow, but slow down repeated attempts.
    Limit,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir {
    In,
    Out,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Proto {
    Any,
    Tcp,
    Udp,
}
impl Action {
    pub const ALL: [Action; 4] = [Action::Allow, Action::Deny, Action::Reject, Action::Limit];
    pub fn word(self) -> &'static str {
        match self {
            Action::Allow => "allow",
            Action::Deny => "deny",
            Action::Reject => "reject",
            Action::Limit => "limit",
        }
    }
    fn from(w: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.word() == w)
    }
}
impl Dir {
    pub fn word(self) -> &'static str {
        match self {
            Dir::In => "in",
            Dir::Out => "out",
        }
    }
}
impl Proto {
    pub fn word(self) -> &'static str {
        match self {
            Proto::Any => "any",
            Proto::Tcp => "tcp",
            Proto::Udp => "udp",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewRule {
    pub action: Action,
    pub dir: Dir,
    /// A port or a range "a:b".
    pub port: String,
    pub proto: Proto,
    /// "any", an address or a network.
    pub from: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// The numbered rules.
    Status,
    Enable,
    Disable,
    Default(Action, Dir),
    Add(NewRule),
    /// Delete rule `number`, only if it still reads like this.
    Delete { number: u32, line: String },
    Logging(String),
}

pub fn valid_port(p: &str) -> Result<(), &'static str> {
    let one = |s: &str| s.len() <= 5 && s.chars().all(|c| c.is_ascii_digit()) && s.parse::<u32>().is_ok_and(|n| (1..=65535).contains(&n));
    match p.split_once(':') {
        Some((a, b)) if one(a) && one(b) && a.parse::<u32>().unwrap_or(0) < b.parse::<u32>().unwrap_or(0) => Ok(()),
        None if one(p) => Ok(()),
        _ => Err("A port is a number from 1 to 65535, or a range such as 6000:6010"),
    }
}
pub fn valid_from(f: &str) -> Result<(), &'static str> {
    if f == "any" {
        return Ok(());
    }
    let (addr, bits) = match f.split_once('/') {
        Some((a, b)) => (a, Some(b)),
        None => (f, None),
    };
    let bad = "\"From\" is an address such as 192.168.1.20 or a network such as 192.168.1.0/24";
    let ip: IpAddr = addr.parse().map_err(|_| bad)?;
    if let Some(b) = bits {
        let max = if ip.is_ipv4() { 32 } else { 128 };
        if b.len() > 3 || !b.chars().all(|c| c.is_ascii_digit()) || !b.parse::<u32>().is_ok_and(|n| n <= max) {
            return Err(bad);
        }
    }
    Ok(())
}
/// A rule line as `status numbered` prints it, with its spacing made even.
pub fn tidy(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Cmd {
    pub fn validate(&self) -> Result<(), &'static str> {
        match self {
            Cmd::Default(a, _) if *a == Action::Limit => Err("That cannot be a default"),
            Cmd::Add(r) => {
                valid_port(&r.port)?;
                valid_from(&r.from)?;
                if r.port.contains(':') && r.proto == Proto::Any {
                    return Err("Choose TCP or UDP for a range of ports");
                }
                Ok(())
            }
            Cmd::Delete { number, line } => {
                if !(1..=999).contains(number) || line.is_empty() || line.len() > 300 || line.chars().any(|c| c.is_control()) {
                    return Err("There is no such rule");
                }
                Ok(())
            }
            Cmd::Logging(l) if !["off", "low", "medium", "high"].contains(&l.as_str()) => Err("Unknown logging level"),
            _ => Ok(()),
        }
    }
    /// One line, for the helper.
    pub fn line(&self) -> String {
        match self {
            Cmd::Status => "status".into(),
            Cmd::Enable => "enable".into(),
            Cmd::Disable => "disable".into(),
            Cmd::Default(a, d) => format!("default {} {}", a.word(), d.word()),
            Cmd::Add(r) => format!("add {} {} {} {} {}", r.action.word(), r.dir.word(), r.port, r.proto.word(), r.from),
            Cmd::Delete { number, line } => format!("delete {number} {}", tidy(line)),
            Cmd::Logging(l) => format!("logging {l}"),
        }
    }
    pub fn parse(line: &str) -> Result<Cmd, &'static str> {
        let w: Vec<&str> = line.split_whitespace().collect();
        let bad = "not a firewall request";
        let dir = |s: &str| match s {
            "in" => Ok(Dir::In),
            "out" => Ok(Dir::Out),
            _ => Err(bad),
        };
        let cmd = match w.as_slice() {
            ["status"] => Cmd::Status,
            ["enable"] => Cmd::Enable,
            ["disable"] => Cmd::Disable,
            ["default", a, d] => Cmd::Default(Action::from(a).ok_or(bad)?, dir(d)?),
            ["add", a, d, port, proto, from] => Cmd::Add(NewRule {
                action: Action::from(a).ok_or(bad)?,
                dir: dir(d)?,
                port: port.to_string(),
                proto: [Proto::Any, Proto::Tcp, Proto::Udp].into_iter().find(|p| p.word() == *proto).ok_or(bad)?,
                from: from.to_string(),
            }),
            ["delete", n, rest @ ..] => Cmd::Delete { number: n.parse().map_err(|_| bad)?, line: rest.join(" ") },
            ["logging", l] => Cmd::Logging(l.to_string()),
            _ => return Err(bad),
        };
        cmd.validate()?;
        Ok(cmd)
    }
    /// The arguments ufw gets. (`Delete` is checked against the current list first, by whoever runs it.)
    pub fn argv(&self) -> Vec<String> {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        match self {
            Cmd::Status => s(&["status", "numbered"]),
            Cmd::Enable => s(&["--force", "enable"]),
            Cmd::Disable => s(&["disable"]),
            Cmd::Default(a, d) => s(&["default", a.word(), if *d == Dir::In { "incoming" } else { "outgoing" }]),
            Cmd::Add(r) => {
                let mut v = s(&[r.action.word(), r.dir.word()]);
                if r.proto != Proto::Any {
                    v.extend(s(&["proto", r.proto.word()]));
                }
                v.extend(s(&["from", &r.from, "to", "any", "port", &r.port]));
                v
            }
            Cmd::Delete { number, .. } => s(&["--force", "delete", &number.to_string()]),
            Cmd::Logging(l) => s(&["logging", l]),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub number: u32,
    pub to: String,
    pub action: String,
    pub from: String,
    /// The line as ufw printed it, spacing made even.
    pub line: String,
}
/// The rules of `ufw status numbered`, and whether it is on.
pub fn parse_status(text: &str) -> (bool, Vec<Rule>) {
    let active = text.lines().any(|l| l.trim() == "Status: active");
    let rules = text
        .lines()
        .filter_map(|l| {
            let rest = l.trim_start().strip_prefix('[')?;
            let (n, rest) = rest.split_once(']')?;
            let number = n.trim().parse().ok()?;
            // columns are separated by two or more spaces
            let cols: Vec<&str> = rest.split("  ").map(str::trim).filter(|c| !c.is_empty()).collect();
            Some(Rule { number, to: cols.first()?.to_string(), action: cols.get(1).unwrap_or(&"").to_string(), from: cols.get(2).unwrap_or(&"").to_string(), line: tidy(rest) })
        })
        .collect();
    (active, rules)
}

/// What anyone may read about the firewall.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub installed: bool,
    pub enabled: bool,
    pub incoming: Option<Action>,
    pub outgoing: Option<Action>,
    pub logging: String,
}
pub fn setting(text: &str, key: &str) -> Option<String> {
    text.lines().filter(|l| !l.trim_start().starts_with('#')).find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('=')).map(|v| v.trim().trim_matches('"').to_string())
}
pub fn facts(root: &Path) -> Facts {
    let conf = std::fs::read_to_string(root.join("etc/ufw/ufw.conf"));
    let defaults = std::fs::read_to_string(root.join("etc/default/ufw")).unwrap_or_default();
    let policy = |k: &str| match setting(&defaults, k)?.as_str() {
        "ACCEPT" => Some(Action::Allow),
        "DROP" => Some(Action::Deny),
        "REJECT" => Some(Action::Reject),
        _ => None,
    };
    let text = conf.as_deref().unwrap_or("");
    Facts { installed: conf.is_ok(), enabled: setting(text, "ENABLED").as_deref() == Some("yes"), incoming: policy("DEFAULT_INPUT_POLICY"), outgoing: policy("DEFAULT_OUTPUT_POLICY"), logging: setting(text, "LOGLEVEL").unwrap_or_else(|| "low".into()) }
}

/// Common services: name, what it is, and the rules that let it in.
pub const PRESETS: [(&str, &[(&str, Proto)]); 6] = [
    ("Remote login (SSH)", &[("22", Proto::Tcp)]),
    ("Web server", &[("80", Proto::Tcp), ("443", Proto::Tcp)]),
    ("Windows file sharing", &[("139", Proto::Tcp), ("445", Proto::Tcp)]),
    ("Syncthing", &[("22000", Proto::Any), ("21027", Proto::Udp)]),
    ("KDE Connect", &[("1714:1764", Proto::Tcp), ("1714:1764", Proto::Udp)]),
    ("Printer sharing", &[("631", Proto::Tcp)]),
];

#[cfg(test)]
mod tests {
    use super::*;
    fn rule(port: &str, proto: Proto, from: &str) -> Cmd {
        Cmd::Add(NewRule { action: Action::Allow, dir: Dir::In, port: port.into(), proto, from: from.into() })
    }
    #[test]
    fn requests_are_checked_and_survive_the_trip_to_the_helper() {
        for c in [Cmd::Status, Cmd::Enable, Cmd::Disable, Cmd::Default(Action::Deny, Dir::In), rule("22", Proto::Tcp, "192.168.1.0/24"), rule("1714:1764", Proto::Udp, "fe80::1"), Cmd::Delete { number: 2, line: "22/tcp ALLOW IN Anywhere".into() }, Cmd::Logging("low".into())] {
            assert_eq!(Cmd::parse(&c.line()), Ok(c.clone()), "{}", c.line());
        }
        assert_eq!(rule("22", Proto::Tcp, "any").argv(), ["allow", "in", "proto", "tcp", "from", "any", "to", "any", "port", "22"]);
        assert_eq!(rule("53", Proto::Any, "10.0.0.1").argv(), ["allow", "in", "from", "10.0.0.1", "to", "any", "port", "53"]);
        // nothing that is not a request gets through, and nothing that could become another argument
        for bad in ["", "reset", "status; rm -rf /", "enable --force", "default limit in", "default allow sideways", "add allow in 0 tcp any", "add allow in 70000 tcp any", "add allow in 22 tcp any extra", "add allow in 22 icmp any", "add allow in 1:5 any any", "add allow in 22 tcp 1.2.3.4/33", "add allow in 22 tcp $(id)", "add allow in --help tcp any", "delete 0 x", "delete 2", "logging full"] {
            assert!(Cmd::parse(bad).is_err(), "{bad:?}");
        }
        for p in ["5:5", "9:1", "-1", "22 ", "1:2:3", "999999"] {
            assert!(valid_port(p).is_err(), "{p:?}");
        }
    }
    #[test]
    fn what_ufw_says_is_read() {
        let (on, rules) = parse_status("Status: active\n\n     To                         Action      From\n     --                         ------      ----\n[ 1] 22/tcp                     ALLOW IN    Anywhere\n[12] Anywhere                   DENY IN     203.0.113.7\n[ 3] 22/tcp (v6)                LIMIT IN    Anywhere (v6)\n");
        assert!(on);
        assert_eq!(rules.len(), 3);
        assert_eq!((rules[1].number, rules[1].action.as_str(), rules[1].from.as_str()), (12, "DENY IN", "203.0.113.7"));
        assert_eq!(rules[0].line, "22/tcp ALLOW IN Anywhere");
        assert_eq!(parse_status("Status: inactive\n"), (false, vec![]));
        let dir = std::env::temp_dir().join(format!("nacre-ufw-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("etc/ufw")).unwrap();
        std::fs::create_dir_all(dir.join("etc/default")).unwrap();
        std::fs::write(dir.join("etc/ufw/ufw.conf"), "# c\nENABLED=yes\nLOGLEVEL=low\n").unwrap();
        std::fs::write(dir.join("etc/default/ufw"), "DEFAULT_INPUT_POLICY=\"DROP\"\nDEFAULT_OUTPUT_POLICY=\"ACCEPT\"\n").unwrap();
        let f = facts(&dir);
        assert!(f.installed && f.enabled && f.incoming == Some(Action::Deny) && f.outgoing == Some(Action::Allow));
        assert!(!facts(&dir.join("nowhere")).installed);
        std::fs::remove_dir_all(dir).unwrap();
        assert!(PRESETS.iter().flat_map(|p| p.1).all(|(port, proto)| rule(port, *proto, "any").validate().is_ok()));
    }
}
