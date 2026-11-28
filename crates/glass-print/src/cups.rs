//! What Glass asks CUPS, the printing service, and the commands that change printers. Everything goes through a
//! [`System`] so tests answer with canned text.
use glass_pkg::{Change, System};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Printer {
    pub name: String,
    /// "idle", "printing" or "paused"
    pub state: String,
    pub device: String,
    pub default: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Service {
    /// CUPS is not on this computer.
    Missing,
    Stopped,
    Running(Vec<Printer>),
}
#[derive(Clone, Debug, PartialEq)]
pub struct QueuedJob {
    pub id: String,
    pub printer: String,
    pub user: String,
    pub size: u64,
}
/// A setting a printer offers, with its choices.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub key: String,
    pub label: String,
    pub choices: Vec<String>,
    pub current: usize,
}

/// A printer (queue) name that is safe to hand to any command.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 127 && !name.starts_with('-') && name.chars().all(|c| c.is_alphanumeric() || "_-.@".contains(c))
}
/// A printer address Glass will add: a known kind, one word, nothing odd in it.
pub fn valid_uri(uri: &str) -> bool {
    const KINDS: [&str; 9] = ["ipp://", "ipps://", "dnssd://", "usb://", "socket://", "lpd://", "http://", "https://", "smb://"];
    uri.len() <= 400 && KINDS.iter().any(|k| uri.starts_with(k) && uri.len() > k.len()) && !uri.chars().any(|c| c.is_whitespace() || c.is_control() || "\"'`$;|<>\\".contains(c))
}

pub fn parse_state(lpstat_p: &str, name: &str) -> String {
    for line in lpstat_p.lines() {
        if let Some(rest) = line.strip_prefix("printer ").and_then(|l| l.strip_prefix(name)).filter(|r| r.starts_with(' ')) {
            return if rest.contains("disabled") { "paused" } else if rest.contains("now printing") { "printing" } else { "idle" }.into();
        }
    }
    "unknown".into()
}

pub fn service(s: &dyn System) -> Service {
    if !s.has("lpstat") {
        return Service::Missing;
    }
    // "scheduler is running" / "scheduler is not running"
    match s.read(&["lpstat", "-r"]) {
        Ok(t) if t.contains("is running") => {}
        _ => return Service::Stopped,
    }
    let names = s.read(&["lpstat", "-e"]).unwrap_or_default();
    let default = s.read(&["lpstat", "-d"]).unwrap_or_default();
    let default = default.rsplit_once(": ").map(|d| d.1.trim().to_string()).unwrap_or_default();
    let states = s.read(&["lpstat", "-p"]).unwrap_or_default();
    let devices = s.read(&["lpstat", "-v"]).unwrap_or_default();
    Service::Running(
        names
            .lines()
            .map(str::trim)
            .filter(|n| valid_name(n))
            .map(|n| Printer {
                name: n.into(),
                state: parse_state(&states, n),
                device: devices.lines().find_map(|l| l.strip_prefix("device for ")?.strip_prefix(n)?.strip_prefix(": ")).unwrap_or("").trim().to_string(),
                default: n == default,
            })
            .collect(),
    )
}

pub fn parse_jobs(text: &str) -> Vec<QueuedJob> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let (id, user, size) = (w.next()?, w.next()?, w.next()?.parse().ok()?);
            let (printer, n) = id.rsplit_once('-')?;
            (valid_name(printer) && n.chars().all(|c| c.is_ascii_digit())).then(|| QueuedJob { id: id.into(), printer: printer.into(), user: user.into(), size })
        })
        .collect()
}
pub fn jobs(s: &dyn System) -> Vec<QueuedJob> {
    parse_jobs(&s.read(&["lpstat", "-o"]).unwrap_or_default())
}

/// Parse `lpoptions -l`: "Key/Label: choice *current choice".
pub fn parse_options(text: &str) -> Vec<Choice> {
    text.lines()
        .filter_map(|l| {
            let (head, rest) = l.split_once(": ")?;
            let (key, label) = head.split_once('/').unwrap_or((head, head));
            let mut current = 0;
            let choices: Vec<String> = rest
                .split_whitespace()
                .filter(|c| !c.starts_with("Custom."))
                .enumerate()
                .map(|(i, c)| match c.strip_prefix('*') {
                    Some(c) => {
                        current = i;
                        c.to_string()
                    }
                    None => c.to_string(),
                })
                .collect();
            let safe = |w: &str| !w.is_empty() && !w.starts_with('-') && w.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c));
            (safe(key) && choices.len() > 1 && choices.iter().all(|c| safe(c) || c.chars().all(|c| c.is_ascii_digit() || c == '-'))).then(|| Choice { key: key.into(), label: label.trim().into(), choices, current })
        })
        .collect()
}
pub fn options(s: &dyn System, printer: &str) -> Vec<Choice> {
    if !valid_name(printer) {
        return vec![];
    }
    parse_options(&s.read(&["lpoptions", "-p", printer, "-l"]).unwrap_or_default())
}

/// Printers that can be added: (address, what to call it).
pub fn parse_found(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for line in text.lines() {
        // lpinfo: "network dnssd://Name%20X._ipp._tcp.local/..."; ippfind: the address alone
        let uri = line.split_whitespace().last().unwrap_or("");
        if !valid_uri(uri) || out.iter().any(|f| f.0 == uri) {
            continue;
        }
        let host = uri.split("://").nth(1).unwrap_or("").split(['/', '?']).next().unwrap_or("");
        let host = host.split("._").next().unwrap_or(host).replace("%20", " ");
        out.push((uri.to_string(), host));
    }
    out
}
pub fn find_printers(s: &dyn System) -> Result<Vec<(String, String)>, String> {
    // lpinfo may need an administrator; ippfind (network printers) does not
    let mut found = s.read(&["lpinfo", "-v"]).map(|t| parse_found(&t)).unwrap_or_default();
    if found.is_empty() && s.has("ippfind") {
        found = parse_found(&s.read(&["ippfind", "-T", "4"]).unwrap_or_default());
    }
    Ok(found)
}
/// A queue name made from what the printer calls itself.
pub fn name_for(label: &str) -> String {
    let mut n: String = label.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    while n.contains("__") {
        n = n.replace("__", "_");
    }
    let n = n.trim_matches('_');
    if n.is_empty() { "Printer".into() } else { n.chars().take(60).collect() }
}

fn change(title: &str, argv: &[&str], terminal: bool) -> Change {
    Change { title: title.into(), argv: argv.iter().map(|s| s.to_string()).collect(), terminal }
}
fn named(name: &str) -> Result<(), String> {
    if valid_name(name) { Ok(()) } else { Err("That is not a printer name (letters, numbers, _ - . only)".into()) }
}
/// Install and start the printing service, in a terminal.
pub fn set_up(installed: bool) -> Change {
    if installed {
        change("Starting the printing service", &["sudo", "systemctl", "enable", "--now", "cups.service"], true)
    } else {
        change("Setting up printing", &["sh", "-c", "sudo pacman -S --needed cups cups-filters avahi && sudo systemctl enable --now cups.service"], true)
    }
}
pub fn set_default(name: &str) -> Result<Change, String> {
    named(name)?;
    Ok(change("Choosing the default printer", &["lpoptions", "-d", name], false))
}
/// Remember a setting for this user's jobs on a printer.
pub fn set_option(name: &str, key: &str, value: &str) -> Result<Change, String> {
    named(name)?;
    named(key)?;
    named(value)?;
    Ok(change("Saving the printer setting", &["lpoptions", "-p", name, "-o", &format!("{key}={value}")], false))
}
pub fn cancel(job: &str) -> Result<Change, String> {
    named(job)?;
    Ok(change("Cancelling the job", &["cancel", job], false))
}
pub fn add(name: &str, uri: &str) -> Result<Change, String> {
    named(name)?;
    if !valid_uri(uri) {
        return Err("That is not a printer address (it looks like ipp://printer.local/ipp/print)".into());
    }
    // "everywhere": driverless printing, which network printers of the last ten years speak
    let model = if uri.starts_with("usb://") || uri.starts_with("socket://") || uri.starts_with("lpd://") || uri.starts_with("smb://") { "drv:///sample.drv/generic.ppd" } else { "everywhere" };
    Ok(change("Adding the printer", &["pkexec", "lpadmin", "-p", name, "-E", "-v", uri, "-m", model], true))
}
pub fn remove(name: &str) -> Result<Change, String> {
    named(name)?;
    Ok(change("Removing the printer", &["pkexec", "lpadmin", "-x", name], true))
}
pub fn pause(name: &str, paused: bool) -> Result<Change, String> {
    named(name)?;
    Ok(change(if paused { "Resuming the printer" } else { "Pausing the printer" }, &["pkexec", if paused { "cupsenable" } else { "cupsdisable" }, name], true))
}
pub const TEST_PAGE: &str = "/usr/share/cups/data/default-testpage.pdf";
pub fn test_page(name: &str) -> Result<Change, String> {
    named(name)?;
    Ok(change("Printing a test page", &["lp", "-d", name, "-t", "Glass test page", "--", TEST_PAGE], false))
}
