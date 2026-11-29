//! What Tailscale says: this computer and the others on the same private network. Only `tailscale status --json` is
//! read here; nothing is changed.
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peer {
    pub name: String,
    /// The name that works from anywhere on the network ("box.tail1234.ts.net").
    pub dns: String,
    /// The IPv4 address on the network.
    pub ip: String,
    pub online: bool,
    pub os: String,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    /// The program is not on this computer.
    #[default]
    Missing,
    /// Its background service is not running.
    NoService,
    SignedOut,
    /// Signed in, switched off.
    Off,
    On,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tailnet {
    pub state: State,
    pub me: Peer,
    pub peers: Vec<Peer>,
}
impl Peer {
    /// What to connect to.
    pub fn address(&self) -> &str {
        if self.dns.is_empty() { &self.ip } else { &self.dns }
    }
}

fn peer(v: &Value) -> Peer {
    let s = |k: &str| v[k].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(120).collect::<String>();
    let ip = v["TailscaleIPs"].as_array().into_iter().flatten().filter_map(Value::as_str).find(|a| a.contains('.')).unwrap_or("").to_string();
    let dns = s("DNSName").trim_end_matches('.').to_string();
    let mut name = s("HostName");
    // phones often call themselves "localhost": the network's name for them says more
    if name.is_empty() || name == "localhost" {
        name = dns.split('.').next().unwrap_or("").to_string();
    }
    Peer { name, dns, ip, online: v["Online"].as_bool().unwrap_or(false), os: s("OS") }
}

pub fn parse(json: &str) -> Option<Tailnet> {
    let v: Value = serde_json::from_str(json).ok()?;
    let state = match v["BackendState"].as_str()? {
        "Running" => State::On,
        "NeedsLogin" | "NoState" | "NeedsMachineAuth" => State::SignedOut,
        _ => State::Off,
    };
    let mut peers: Vec<Peer> = v["Peer"].as_object().into_iter().flatten().map(|(_, p)| peer(p)).filter(|p| !p.address().is_empty()).collect();
    peers.sort_by_key(|p| (!p.online, p.name.to_lowercase()));
    Some(Tailnet { state, me: peer(&v["Self"]), peers: if state == State::On { peers } else { vec![] } })
}

/// Ask the `tailscale` program (`program`: its name or path). Blocking; run it on a thread.
pub fn read(program: &str) -> Tailnet {
    match std::process::Command::new(program).args(["status", "--json"]).stdin(std::process::Stdio::null()).output() {
        Err(_) => Tailnet::default(),
        Ok(o) => parse(&String::from_utf8_lossy(&o.stdout)).unwrap_or(Tailnet { state: State::NoService, ..Default::default() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_is_read_and_phones_get_useful_names() {
        let t = parse(r#"{"BackendState":"Running","Self":{"HostName":"here","DNSName":"here.net.ts.net.","TailscaleIPs":["100.1.1.1","fd7a::1"],"Online":true},
            "Peer":{"a":{"HostName":"zed","DNSName":"zed.net.ts.net.","TailscaleIPs":["100.2.2.2"],"Online":false,"OS":"linux"},"b":{"HostName":"localhost","DNSName":"phone.net.ts.net.","TailscaleIPs":["100.3.3.3"],"Online":true}}}"#).unwrap();
        assert_eq!((t.state, t.me.ip.as_str(), t.me.dns.as_str()), (State::On, "100.1.1.1", "here.net.ts.net"));
        assert_eq!(t.peers.iter().map(|p| (p.name.as_str(), p.online)).collect::<Vec<_>>(), [("phone", true), ("zed", false)]);
        assert_eq!(parse(r#"{"BackendState":"NeedsLogin"}"#).unwrap().state, State::SignedOut);
        assert_eq!(parse(r#"{"BackendState":"Stopped","Peer":{"a":{"HostName":"x","TailscaleIPs":["100.1.1.9"]}}}"#).unwrap().peers, []);
        assert!(parse("not json").is_none());
        assert_eq!(read("/nonexistent/tailscale").state, State::Missing);
    }
}
