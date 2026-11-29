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
    /// A port or a range "a:b"; empty: every port (only for one address or network).
    pub port: String,
    pub proto: Proto,
    /// "any", an address or a network.
    pub from: String,
    /// Only on this network interface ("" = any), such as "tailscale0".
    pub on: String,
    /// Put it before the other rules (so that a block wins over an earlier allow).
    pub first: bool,
}
impl NewRule {
    pub fn allow(port: &str, proto: Proto, from: &str, on: &str) -> NewRule {
        NewRule { action: Action::Allow, dir: Dir::In, port: port.into(), proto, from: from.into(), on: on.into(), first: false }
    }
}
pub fn valid_interface(i: &str) -> bool {
    !i.is_empty() && i.len() <= 15 && !i.starts_with('-') && i.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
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
                if r.port.is_empty() {
                    if r.from == "any" || r.proto != Proto::Any {
                        return Err("Enter a port, or the address the rule is about");
                    }
                } else {
                    valid_port(&r.port)?;
                }
                valid_from(&r.from)?;
                if !r.on.is_empty() && !valid_interface(&r.on) {
                    return Err("That is not a network interface");
                }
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
            Cmd::Add(r) => {
                let or = |s: &str| if s.is_empty() { "-".to_string() } else { s.to_string() };
                format!("add {} {} {} {} {} {} {}", r.action.word(), r.dir.word(), or(&r.port), r.proto.word(), r.from, or(&r.on), if r.first { "first" } else { "-" })
            }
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
            ["add", a, d, port, proto, from, on, first] => {
                let or = |s: &str| if s == "-" { String::new() } else { s.to_string() };
                Cmd::Add(NewRule {
                    action: Action::from(a).ok_or(bad)?,
                    dir: dir(d)?,
                    port: or(port),
                    proto: [Proto::Any, Proto::Tcp, Proto::Udp].into_iter().find(|p| p.word() == *proto).ok_or(bad)?,
                    from: from.to_string(),
                    on: or(on),
                    first: match *first {
                        "first" => true,
                        "-" => false,
                        _ => return Err(bad),
                    },
                })
            }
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
                let mut v = if r.first { s(&["prepend"]) } else { vec![] };
                v.extend(s(&[r.action.word(), r.dir.word()]));
                if !r.on.is_empty() {
                    v.extend(s(&["on", &r.on]));
                }
                if r.proto != Proto::Any {
                    v.extend(s(&["proto", r.proto.word()]));
                }
                v.extend(s(&["from", &r.from, "to", "any"]));
                if !r.port.is_empty() {
                    v.extend(s(&["port", &r.port]));
                }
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

/// Common services: the word `--allow` takes, the name shown, and the ports that let it in.
pub const PRESETS: [(&str, &str, &[(&str, Proto)]); 9] = [
    ("ssh", "Remote login (SSH)", &[("22", Proto::Tcp)]),
    ("remote-desktop", "Remote Desktop", &[("47984", Proto::Tcp), ("47989", Proto::Tcp), ("48010", Proto::Tcp), ("47998:48000", Proto::Udp), ("48002", Proto::Udp), ("48010", Proto::Udp)]),
    ("web", "Web server", &[("80", Proto::Tcp), ("443", Proto::Tcp)]),
    ("smb", "Windows file sharing", &[("139", Proto::Tcp), ("445", Proto::Tcp)]),
    ("syncthing", "Syncthing", &[("22000", Proto::Any), ("21027", Proto::Udp)]),
    ("kdeconnect", "KDE Connect", &[("1714:1764", Proto::Tcp), ("1714:1764", Proto::Udp)]),
    ("printer", "Printer sharing", &[("631", Proto::Tcp)]),
    ("discovery", "Network discovery", &[("5353", Proto::Udp)]),
    ("minecraft", "Minecraft server", &[("25565", Proto::Tcp)]),
];

/// Who a service is opened to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scope {
    /// The networks this computer is on now.
    Local,
    Tailscale,
    Anywhere,
}
/// The rules that open `ports` to a scope. `nets` are the local networks ("192.168.1.0/24").
pub fn open_rules(ports: &[(&str, Proto)], scope: Scope, nets: &[String]) -> Result<Vec<NewRule>, String> {
    Ok(match scope {
        Scope::Anywhere => ports.iter().map(|(p, t)| NewRule::allow(p, *t, "any", "")).collect(),
        Scope::Tailscale => ports.iter().map(|(p, t)| NewRule::allow(p, *t, "any", "tailscale0")).collect(),
        Scope::Local => {
            if nets.is_empty() {
                return Err("No local network was found. Connect to one, or choose another option.".into());
            }
            nets.iter().flat_map(|n| ports.iter().map(move |(p, t)| NewRule::allow(p, *t, n, ""))).collect()
        }
    })
}
/// The private IPv4 networks in `ip -brief -4 address` (not loopback, containers or the VPN).
pub fn local_networks(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let Some(name) = words.next() else { continue };
        if ["lo", "docker", "veth", "br-", "virbr", "tailscale", "wg", "tun"].iter().any(|s| name.starts_with(s)) || words.next() == Some("DOWN") {
            continue;
        }
        for a in words {
            let Some((ip, bits)) = a.split_once('/') else { continue };
            let (Ok(ip), Ok(bits)) = (ip.parse::<std::net::Ipv4Addr>(), bits.parse::<u32>()) else { continue };
            if !(ip.is_private() || ip.is_link_local()) || !(8..=32).contains(&bits) {
                continue;
            }
            let net = std::net::Ipv4Addr::from(u32::from(ip) & (u32::MAX << (32 - bits)));
            let net = format!("{net}/{bits}");
            if !out.contains(&net) {
                out.push(net);
            }
        }
    }
    out
}

/// A program waiting for connections (from `ss`).
#[derive(Clone, Debug, PartialEq)]
pub struct Listener {
    pub proto: Proto,
    pub port: u16,
    /// Only programs on this computer can reach it.
    pub own_only: bool,
    /// The program's name, when it may be seen.
    pub program: String,
}
/// The lines of `ss -H -tulnp`, one entry per port and protocol, those open to the network first.
pub fn parse_listeners(text: &str) -> Vec<Listener> {
    let mut out: Vec<Listener> = vec![];
    for line in text.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.len() < 5 {
            continue;
        }
        let proto = match w[0] {
            "tcp" => Proto::Tcp,
            "udp" => Proto::Udp,
            _ => continue,
        };
        let Some((address, port)) = w[4].rsplit_once(':') else { continue };
        let Ok(port) = port.parse::<u16>() else { continue };
        let address = address.trim_matches(['[', ']']);
        let address = address.split('%').next().unwrap_or(address);
        let own_only = address.starts_with("127.") || address == "::1" || address.starts_with("::ffff:127.");
        let program: String = w.get(6).and_then(|p| p.split('"').nth(1)).unwrap_or("").chars().filter(|c| !c.is_control()).take(40).collect();
        match out.iter_mut().find(|l| l.proto == proto && l.port == port) {
            Some(l) => {
                l.own_only &= own_only;
                if l.program.is_empty() {
                    l.program = program;
                }
            }
            None => out.push(Listener { proto, port, own_only, program }),
        }
    }
    out.sort_by_key(|l| (l.own_only, l.port, l.proto == Proto::Udp));
    out
}

/// Connections the firewall turned away, gathered by who knocked and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Blocked {
    pub from: String,
    pub port: u16,
    pub proto: String,
    pub times: u32,
    /// When last, as the log wrote it.
    pub last: String,
}
/// The kernel log's "[UFW BLOCK]" lines (`journalctl -o short-iso`), newest first.
pub fn parse_blocked(text: &str) -> Vec<Blocked> {
    let mut out: Vec<Blocked> = vec![];
    for line in text.lines().filter(|l| l.contains("[UFW BLOCK]")) {
        let field = |k: &str| line.split_whitespace().find_map(|w| w.strip_prefix(k));
        let (Some(from), Some(proto)) = (field("SRC="), field("PROTO=")) else { continue };
        if from.parse::<IpAddr>().is_err() {
            continue;
        }
        let port = field("DPT=").and_then(|p| p.parse().ok()).unwrap_or(0);
        let proto: String = proto.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
        let last: String = line.split_whitespace().next().unwrap_or("").chars().take(19).collect::<String>().replace('T', " ");
        match out.iter().position(|b| b.from == from && b.port == port && b.proto == proto) {
            Some(i) => {
                let mut b = out.remove(i);
                (b.times, b.last) = (b.times + 1, last);
                out.insert(0, b);
            }
            None => out.insert(0, Blocked { from: from.to_string(), port, proto, times: 1, last }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rule(port: &str, proto: Proto, from: &str) -> Cmd {
        Cmd::Add(NewRule::allow(port, proto, from, ""))
    }
    #[test]
    fn requests_are_checked_and_survive_the_trip_to_the_helper() {
        for c in [Cmd::Status, Cmd::Enable, Cmd::Disable, Cmd::Default(Action::Deny, Dir::In), rule("22", Proto::Tcp, "192.168.1.0/24"), rule("1714:1764", Proto::Udp, "fe80::1"), Cmd::Delete { number: 2, line: "22/tcp ALLOW IN Anywhere".into() }, Cmd::Logging("low".into())] {
            assert_eq!(Cmd::parse(&c.line()), Ok(c.clone()), "{}", c.line());
        }
        assert_eq!(rule("22", Proto::Tcp, "any").argv(), ["allow", "in", "proto", "tcp", "from", "any", "to", "any", "port", "22"]);
        assert_eq!(rule("53", Proto::Any, "10.0.0.1").argv(), ["allow", "in", "from", "10.0.0.1", "to", "any", "port", "53"]);
        // nothing that is not a request gets through, and nothing that could become another argument
        for bad in ["", "reset", "status; rm -rf /", "enable --force", "default limit in", "default allow sideways", "add allow in 0 tcp any - -", "add allow in 70000 tcp any - -", "add allow in 22 tcp any - - extra", "add allow in 22 tcp any", "add allow in 22 icmp any - -", "add allow in 1:5 any any - -", "add allow in 22 tcp 1.2.3.4/33 - -", "add allow in 22 tcp $(id) - -", "add allow in --help tcp any - -", "add allow in 22 tcp any --force -", "add allow in 22 tcp any x;y -", "add allow in 22 tcp any - last", "add deny in - any any - -", "add deny in - tcp 1.2.3.4 - -", "delete 0 x", "delete 2", "logging full"] {
            assert!(Cmd::parse(bad).is_err(), "{bad:?}");
        }
        for p in ["5:5", "9:1", "-1", "22 ", "1:2:3", "999999"] {
            assert!(valid_port(p).is_err(), "{p:?}");
        }
    }
    #[test]
    fn services_open_to_a_scope_and_an_address_can_be_blocked_first() {
        let nets = local_networks("lo UNKNOWN 127.0.0.1/8\nwlan0 UP 192.168.1.20/24 \ntailscale0 UNKNOWN 100.9.9.9/32\ndocker0 DOWN 172.17.0.1/16\neth0 UP 8.8.8.8/24\neth1 UP 10.1.2.3/16\n");
        assert_eq!(nets, ["192.168.1.0/24", "10.1.0.0/16"]);
        let ssh = PRESETS[0].2;
        assert_eq!(open_rules(ssh, Scope::Local, &nets).unwrap().len(), 2);
        assert!(open_rules(ssh, Scope::Local, &[]).is_err());
        let tail = Cmd::Add(open_rules(ssh, Scope::Tailscale, &nets).unwrap().remove(0));
        assert_eq!(tail.argv().join(" "), "allow in on tailscale0 proto tcp from any to any port 22");
        let block = Cmd::Add(NewRule { action: Action::Deny, dir: Dir::In, port: String::new(), proto: Proto::Any, from: "203.0.113.7".into(), on: String::new(), first: true });
        assert_eq!(block.argv().join(" "), "prepend deny in from 203.0.113.7 to any");
        for c in [tail, block] {
            assert_eq!(Cmd::parse(&c.line()), Ok(c.clone()), "{}", c.line());
        }
    }
    #[test]
    fn listening_programs_and_turned_away_connections_are_read() {
        let l = parse_listeners("udp UNCONN 0 0 127.0.0.53%lo:53 0.0.0.0:*\ntcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:((\"sshd\",pid=1,fd=3))\ntcp LISTEN 0 128 [::]:22 [::]:*\ntcp LISTEN 0 5 [::1]:631 [::]:*\ntcp LISTEN 0 5 *:8080 *:*\njunk\n");
        assert_eq!(l.iter().map(|x| (x.port, x.own_only, x.program.as_str())).collect::<Vec<_>>(), [(22, false, "sshd"), (8080, false, ""), (53, true, ""), (631, true, "")]);
        let line = |t: &str, src: &str, port: u16| format!("{t}+0000 box kernel: [UFW BLOCK] IN=eth0 OUT= SRC={src} DST=192.168.1.2 PROTO=TCP SPT=5 DPT={port}\n");
        let b = parse_blocked(&(line("2026-11-29T10:00:00", "203.0.113.7", 23) + &line("2026-11-29T10:01:00", "198.51.100.2", 3389) + &line("2026-11-29T10:02:00", "203.0.113.7", 23) + "noise [UFW BLOCK] SRC=$(x) PROTO=TCP\n"));
        assert_eq!((b.len(), b[0].from.as_str(), b[0].times, b[0].last.as_str(), b[1].port), (2, "203.0.113.7", 2, "2026-11-29 10:02:00", 3389));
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
        assert!(PRESETS.iter().flat_map(|p| p.2).all(|(port, proto)| rule(port, *proto, "any").validate().is_ok()));
    }
}
