//! Packages on an Arch Linux computer: what is installed, searching the repositories, the AUR and Flatpak, what can
//! be updated, and the commands that install and remove.
//!
//! Everything is asked through a [`System`], so tests answer with canned text and never touch the machine. Nothing here
//! changes anything by itself: changes are [`Change`] values naming the exact command, which the caller shows and runs.
pub mod flathub;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// The computer, as far as packages go.
pub trait System: Send + Sync {
    /// Run a program that only reads, returning its output. A failing program returns what it said.
    fn read(&self, argv: &[&str]) -> Result<String, String>;
    /// Is the program installed?
    fn has(&self, program: &str) -> bool;
    /// Where the Flatpak catalogues are: (remote, folder).
    fn catalogues(&self) -> Vec<(String, std::path::PathBuf)> {
        vec![]
    }
    /// Download a picture from an https address into a file.
    fn fetch(&self, _url: &str, _to: &std::path::Path) -> Result<(), String> {
        Err("Nothing can be downloaded here".into())
    }
}

pub struct Real;
impl System for Real {
    fn catalogues(&self) -> Vec<(String, std::path::PathBuf)> {
        flathub::folders()
    }
    fn fetch(&self, url: &str, to: &std::path::Path) -> Result<(), String> {
        if !url.starts_with("https://") {
            return Err("Only secure addresses are fetched".into());
        }
        let part = to.with_extension("part");
        // no redirect may leave https; the size and the time are bounded
        let status = Command::new("curl").args(["--silent", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https", "--max-time", "30", "--max-filesize", "12000000", "--user-agent", "nacre-software", "--output"]).arg(&part).arg("--").arg(url).stdin(Stdio::null()).status().map_err(|e| format!("curl: {e}"))?;
        if !status.success() {
            let _ = std::fs::remove_file(&part);
            return Err("It could not be downloaded".into());
        }
        std::fs::rename(part, to).map_err(|e| e.to_string())
    }
    fn read(&self, argv: &[&str]) -> Result<String, String> {
        let (program, args) = argv.split_first().ok_or("nothing to run")?;
        let out = Command::new(program).args(args).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).output().map_err(|e| format!("{program}: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        // "nothing found" is an exit code for pacman, not a failure
        if out.status.success() || (!text.is_empty() && *program == "pacman") || (*program == "pacman" && out.stderr.is_empty()) {
            Ok(text)
        } else {
            let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if said.is_empty() { format!("{program} failed") } else { said })
        }
    }
    fn has(&self, program: &str) -> bool {
        std::env::var("PATH").unwrap_or_default().split(':').any(|d| PathBuf::from(d).join(program).is_file())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Source {
    /// The distribution's repositories.
    #[default]
    Repo,
    Aur,
    Flatpak,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub source: Source,
    /// The package name (Flatpak: the application id).
    pub name: String,
    /// A friendlier name when there is one.
    pub title: String,
    pub version: String,
    /// The version an update would bring.
    pub update: String,
    pub description: String,
    /// Repository ("extra"), Flatpak remote, or "AUR".
    pub origin: String,
    pub installed: bool,
    /// Installed because the user asked for it (not only as a dependency).
    pub explicit: bool,
    /// AUR: votes, whether flagged out of date, and its maintainer.
    pub votes: u32,
    pub flagged: bool,
    pub maintainer: String,
}

/// A package name that is safe to hand to any command.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 200 && !name.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || "@._+-".contains(c))
}

// ---------------------------------------------------------------------------------------------------------- pacman
/// Installed packages, by name.
pub fn installed(s: &dyn System) -> Result<Vec<Package>, String> {
    let all = s.read(&["pacman", "-Q"])?;
    let names = |args: &str| -> std::collections::HashSet<String> { s.read(&["pacman", args]).unwrap_or_default().lines().filter_map(|l| l.split_whitespace().next().map(String::from)).collect() };
    let (explicit, foreign) = (names("-Qe"), names("-Qm"));
    Ok(all
        .lines()
        .filter_map(|l| {
            let (name, version) = l.split_once(' ')?;
            let aur = foreign.contains(name);
            Some(Package { source: if aur { Source::Aur } else { Source::Repo }, name: name.into(), version: version.trim().into(), origin: if aur { "AUR / local".into() } else { String::new() }, installed: true, explicit: explicit.contains(name), ..Default::default() })
        })
        .collect())
}

/// Parse `pacman -Ss`: "repo/name version [installed]" then an indented description.
pub fn parse_search(text: &str) -> Vec<Package> {
    let mut out: Vec<Package> = vec![];
    for line in text.lines() {
        if line.starts_with(char::is_whitespace) {
            if let Some(p) = out.last_mut() {
                p.description = line.trim().to_string();
            }
            continue;
        }
        let mut words = line.split_whitespace();
        let (Some(full), Some(version)) = (words.next(), words.next()) else { continue };
        let Some((repo, name)) = full.split_once('/') else { continue };
        let rest: String = words.collect::<Vec<_>>().join(" ");
        out.push(Package { source: Source::Repo, name: name.into(), version: version.into(), origin: repo.into(), installed: rest.contains("[installed"), ..Default::default() });
    }
    out
}
/// Names that match come first, exact before partial.
fn rank(list: &mut [Package], q: &str) {
    let q = q.to_lowercase();
    list.sort_by_key(|p| {
        let n = if p.title.is_empty() { p.name.to_lowercase() } else { p.title.to_lowercase() };
        let k = if n == q || p.name.eq_ignore_ascii_case(&q) { 0 } else if n.starts_with(&q) { 1 } else if n.contains(&q) { 2 } else { 3 };
        (k, u32::MAX - p.votes, n.len())
    });
}
pub fn search_repos(s: &dyn System, query: &str) -> Result<Vec<Package>, String> {
    let words: Vec<&str> = query.split_whitespace().filter(|w| !w.starts_with('-')).collect();
    if words.is_empty() {
        return Ok(vec![]);
    }
    // the words are patterns: only plain characters, so nothing is read as an expression
    let safe: Vec<String> = words.iter().map(|w| w.chars().filter(|c| c.is_alphanumeric() || "@_-".contains(*c)).collect::<String>()).filter(|w| !w.is_empty()).collect();
    if safe.is_empty() {
        return Ok(vec![]);
    }
    let mut argv = vec!["pacman", "-Ss", "--"];
    argv.extend(safe.iter().map(String::as_str));
    let mut list = parse_search(&s.read(&argv)?);
    rank(&mut list, query);
    list.truncate(300);
    Ok(list)
}

// ---------------------------------------------------------------------------------------------------------- AUR
pub const AUR: &str = "https://aur.archlinux.org";
fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn fetch(s: &dyn System, url: &str) -> Result<String, String> {
    s.read(&["curl", "--silent", "--show-error", "--fail", "--max-time", "15", "--proto", "=https", "--user-agent", "glass-software", url]).map_err(|e| format!("The AUR could not be reached: {e}"))
}
/// Parse an AUR RPC answer.
pub fn parse_aur(json: &str) -> Result<Vec<Package>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| "The AUR sent something unreadable".to_string())?;
    if v["type"] == "error" {
        return Err(v["error"].as_str().unwrap_or("The AUR refused the search").to_string());
    }
    let text = |r: &serde_json::Value, k: &str| r[k].as_str().unwrap_or("").chars().take(400).collect::<String>();
    Ok(v["results"].as_array().map(|a| a.iter().map(|r| Package { source: Source::Aur, name: text(r, "Name"), version: text(r, "Version"), description: text(r, "Description"), origin: "AUR".into(), votes: r["NumVotes"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32, flagged: !r["OutOfDate"].is_null(), maintainer: text(r, "Maintainer"), ..Default::default() }).filter(|p| valid_name(&p.name)).collect()).unwrap_or_default())
}
pub fn search_aur(s: &dyn System, query: &str) -> Result<Vec<Package>, String> {
    let q = query.trim();
    if q.chars().count() < 2 {
        return Ok(vec![]);
    }
    let mut list = parse_aur(&fetch(s, &format!("{AUR}/rpc/v5/search/{}?by=name-desc", encode(q)))?)?;
    let have: std::collections::HashSet<String> = s.read(&["pacman", "-Qq"]).unwrap_or_default().lines().map(String::from).collect();
    list.iter_mut().for_each(|p| p.installed = have.contains(&p.name));
    rank(&mut list, q);
    list.truncate(300);
    Ok(list)
}
/// The build recipe of an AUR package: a script that will run on this computer, to be read before installing.
pub fn pkgbuild(s: &dyn System, name: &str) -> Result<String, String> {
    if !valid_name(name) {
        return Err("Not a package name".into());
    }
    fetch(s, &format!("{AUR}/cgit/aur.git/plain/PKGBUILD?h={}", encode(name)))
}

/// Full details of a repository or installed package, as "label: value" pairs.
pub fn details(s: &dyn System, p: &Package) -> Result<Vec<(String, String)>, String> {
    if !valid_name(&p.name) {
        return Err("Not a package name".into());
    }
    let text = match p.source {
        Source::Flatpak => s.read(&["flatpak", "info", &p.name])?,
        _ => s.read(&["pacman", if p.installed { "-Qi" } else { "-Si" }, "--", &p.name])?,
    };
    let mut out: Vec<(String, String)> = vec![];
    for line in text.lines() {
        match line.split_once(':') {
            Some((k, v)) if !line.starts_with("                ") && !k.trim().is_empty() => out.push((k.trim().into(), v.trim().into())),
            _ => {
                if let Some(last) = out.last_mut() {
                    last.1 = format!("{} {}", last.1, line.trim()).trim().to_string();
                }
            }
        }
        if out.len() > 60 {
            break;
        }
    }
    out.retain(|(_, v)| !v.is_empty() && v != "None");
    Ok(out)
}

// ---------------------------------------------------------------------------------------------------------- Flatpak
fn table(text: &str, columns: usize) -> impl Iterator<Item = Vec<String>> + '_ {
    text.lines().map(|l| l.split('\t').map(|c| c.trim().to_string()).collect::<Vec<_>>()).filter(move |c| c.len() >= columns && !c[0].is_empty())
}
pub fn flatpak_installed(s: &dyn System) -> Result<Vec<Package>, String> {
    let text = s.read(&["flatpak", "list", "--app", "--columns=application,name,version,origin"])?;
    Ok(table(&text, 4).map(|c| Package { source: Source::Flatpak, name: c[0].clone(), title: c[1].clone(), version: c[2].clone(), origin: c[3].clone(), installed: true, explicit: true, ..Default::default() }).filter(|p| valid_name(&p.name)).collect())
}
pub fn flatpak_search(s: &dyn System, query: &str) -> Result<Vec<Package>, String> {
    let q = query.trim();
    if q.is_empty() || q.starts_with('-') {
        return Ok(vec![]);
    }
    let text = s.read(&["flatpak", "search", "--columns=application,name,version,description,remotes", q])?;
    let have: std::collections::HashSet<String> = flatpak_installed(s).unwrap_or_default().into_iter().map(|p| p.name).collect();
    let mut list: Vec<Package> = table(&text, 5).map(|c| Package { source: Source::Flatpak, installed: have.contains(&c[0]), name: c[0].clone(), title: c[1].clone(), version: c[2].clone(), description: c[3].clone(), origin: c[4].split(',').next().unwrap_or("").to_string(), ..Default::default() }).filter(|p| valid_name(&p.name)).collect();
    rank(&mut list, q);
    list.truncate(300);
    Ok(list)
}
/// (name, address, for this user only) of each Flatpak remote.
pub fn flatpak_remotes(s: &dyn System) -> Result<Vec<(String, String, bool)>, String> {
    let text = s.read(&["flatpak", "remotes", "--columns=name,url,options"])?;
    Ok(table(&text, 3).map(|c| (c[0].clone(), c[1].clone(), c[2].contains("user"))).collect())
}

// ---------------------------------------------------------------------------------------------------------- updates
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Updates {
    pub packages: Vec<Package>,
    /// What could not be checked, said plainly.
    pub notes: Vec<String>,
}
/// "name old -> new"
pub fn parse_upgrades(text: &str, source: Source) -> Vec<Package> {
    text.lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            (w.len() >= 4 && w[2] == "->" && valid_name(w[0]) && !l.contains("[ignored]")).then(|| Package { source, name: w[0].into(), version: w[1].into(), update: w[3].into(), installed: true, origin: if source == Source::Aur { "AUR".into() } else { String::new() }, ..Default::default() })
        })
        .collect()
}
/// Fetch fresh package lists into a private copy of the database (never the system's) and compare. Needs `fakeroot`.
fn fresh_repo_updates(s: &dyn System, scratch: &std::path::Path) -> Result<Vec<Package>, String> {
    std::fs::create_dir_all(scratch).map_err(|e| e.to_string())?;
    let local = scratch.join("local");
    if std::fs::symlink_metadata(&local).is_err() {
        std::os::unix::fs::symlink("/var/lib/pacman/local", &local).map_err(|e| e.to_string())?;
    }
    let db = scratch.display().to_string();
    s.read(&["fakeroot", "--", "pacman", "-Sy", "--disable-sandbox", "--dbpath", &db, "--logfile", "/dev/null"])?;
    Ok(parse_upgrades(&s.read(&["pacman", "-Qu", "--dbpath", &db])?, Source::Repo))
}
/// Everything that can be updated. `scratch`: where fresh package lists may be kept (the user's cache).
pub fn updates(s: &dyn System, scratch: &std::path::Path) -> Updates {
    let mut out = Updates::default();
    if s.has("pacman") {
        let fresh = s.has("fakeroot").then(|| fresh_repo_updates(s, scratch));
        match fresh {
            Some(Ok(list)) => out.packages.extend(list),
            other => {
                let why = match other {
                    Some(Err(e)) => format!("({})", e.lines().next().unwrap_or("")),
                    _ => "(fakeroot is not installed)".into(),
                };
                out.notes.push(format!("Repository updates are as of the last system refresh {why}"));
                out.packages.extend(parse_upgrades(&s.read(&["pacman", "-Qu"]).unwrap_or_default(), Source::Repo));
            }
        }
    }
    if let Some(helper) = aur_helper(s) {
        match s.read(&[helper, "-Qua"]) {
            Ok(t) => out.packages.extend(parse_upgrades(&t, Source::Aur)),
            // helpers fail quietly when there is nothing to update
            Err(e) if e.ends_with("failed") => {}
            Err(e) => out.notes.push(format!("AUR updates could not be checked: {e}")),
        }
    }
    if s.has("flatpak") {
        match s.read(&["flatpak", "remote-ls", "--updates", "--app", "--columns=application,name,version"]) {
            Ok(t) => out.packages.extend(table(&t, 3).map(|c| Package { source: Source::Flatpak, name: c[0].clone(), title: c[1].clone(), update: c[2].clone(), installed: true, origin: "Flatpak".into(), ..Default::default() }).filter(|p| valid_name(&p.name))),
            Err(e) => out.notes.push(format!("Flatpak updates could not be checked: {e}")),
        }
    }
    out
}

pub fn aur_helper(s: &dyn System) -> Option<&'static str> {
    ["paru", "yay"].into_iter().find(|h| s.has(h))
}

// ---------------------------------------------------------------------------------------------------------- changes
/// Something that changes the computer: what to say, what to run, and whether it runs in a terminal window (where
/// questions can be answered and a password typed).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub title: String,
    pub argv: Vec<String>,
    pub terminal: bool,
}
fn change(title: String, argv: &[&str], terminal: bool) -> Change {
    Change { title, argv: argv.iter().map(|s| s.to_string()).collect(), terminal }
}
/// What would be installed or removed along with this package.
pub fn affected(s: &dyn System, p: &Package, remove: bool) -> Result<Vec<String>, String> {
    if !valid_name(&p.name) {
        return Err("Not a package name".into());
    }
    if p.source != Source::Repo && !remove {
        return Ok(vec![]);
    }
    if p.source == Source::Flatpak {
        return Ok(vec![]);
    }
    let text = s.read(&["pacman", if remove { "-Rsp" } else { "-Sp" }, "--print-format", "%n %v", "--", &p.name])?;
    // a blocked removal is reported on the output, naming who needs the package
    let needed: Vec<&str> = text.lines().filter(|l| l.contains("breaks dependency")).filter_map(|l| l.rsplit(" required by ").next()).collect();
    if !needed.is_empty() {
        let mut few: Vec<&str> = needed.clone();
        few.dedup();
        let more = few.len().saturating_sub(8);
        few.truncate(8);
        return Err(format!("It cannot be removed: {} other package{} need it ({}{})", needed.len(), if needed.len() == 1 { "" } else { "s" }, few.join(", "), if more > 0 { format!(" and {more} more") } else { String::new() }));
    }
    let list: Vec<String> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(':') && !l.starts_with("error:")).map(String::from).collect();
    if list.is_empty() {
        return Err(text.lines().next().unwrap_or("pacman could not work out what would change").trim_start_matches(':').trim().to_string());
    }
    Ok(list)
}
pub fn install(s: &dyn System, p: &Package) -> Result<Change, String> {
    if !valid_name(&p.name) || !valid_name(if p.origin.is_empty() || p.origin.contains(' ') { "x" } else { &p.origin }) {
        return Err("Not a package name".into());
    }
    let title = format!("Installing {}", if p.title.is_empty() { &p.name } else { &p.title });
    match p.source {
        Source::Repo => Ok(change(title, &["pkexec", "pacman", "-S", "--noconfirm", "--needed", "--", &p.name], false)),
        // the helper shows the recipe, asks its questions and builds: all in view
        Source::Aur => match aur_helper(s) {
            Some(h) => Ok(change(title, &[h, "-S", "--", &p.name], true)),
            None => Err("Installing from the AUR needs a helper (yay or paru), which is not installed".into()),
        },
        Source::Flatpak => {
            let mine = flatpak_remotes(s).unwrap_or_default().iter().any(|r| r.0 == p.origin && r.2);
            Ok(change(title, &["flatpak", "install", if mine { "--user" } else { "--system" }, "--noninteractive", "-y", &p.origin, &p.name], false))
        }
    }
}
pub fn remove(p: &Package) -> Result<Change, String> {
    if !valid_name(&p.name) {
        return Err("Not a package name".into());
    }
    let title = format!("Removing {}", if p.title.is_empty() { &p.name } else { &p.title });
    Ok(match p.source {
        Source::Flatpak => change(title, &["flatpak", "uninstall", "--noninteractive", "-y", &p.name], false),
        // with the dependencies nothing else needs; pacman refuses when something else needs the package itself
        _ => change(title, &["pkexec", "pacman", "-Rs", "--noconfirm", "--", &p.name], false),
    })
}
/// Update the system's packages (and the AUR ones when a helper is installed), in a terminal.
pub fn update_system(s: &dyn System) -> Change {
    match aur_helper(s) {
        Some(h) => change("Updating the system".into(), &[h, "-Syu"], true),
        None => change("Updating the system".into(), &["sudo", "pacman", "-Syu"], true),
    }
}
pub fn update_flatpaks() -> Change {
    change("Updating Flatpak applications".into(), &["flatpak", "update", "--noninteractive", "-y"], false)
}
pub fn add_flathub() -> Change {
    change("Adding Flathub".into(), &["flatpak", "remote-add", "--user", "--if-not-exists", "flathub", "https://dl.flathub.org/repo/flathub.flatpakrepo"], false)
}
/// The command that runs a change in a terminal window that stays open until Enter is pressed. The change's own words
/// are passed as arguments, never pasted into the script.
pub fn in_terminal(s: &dyn System, c: &Change) -> Result<Vec<String>, String> {
    const SCRIPT: &str = "\"$@\"; status=$?; echo; if [ $status -eq 0 ]; then echo 'Done.'; else echo \"Ended with an error ($status).\"; fi; printf 'Press Enter to close this window. '; read -r _";
    let terminal = ["kitty", "alacritty", "foot", "konsole", "gnome-terminal", "xterm"].into_iter().find(|t| s.has(t)).ok_or("No terminal program is installed")?;
    let mut argv = vec![terminal.to_string()];
    match terminal {
        "konsole" | "alacritty" | "xterm" => argv.push("-e".into()),
        "gnome-terminal" => argv.push("--".into()),
        _ => {}
    }
    argv.extend(["sh".into(), "-c".into(), SCRIPT.into(), "glass-software".into()]);
    argv.extend(c.argv.iter().cloned());
    Ok(argv)
}

pub mod fake {
    //! A stand-in computer for tests: canned answers by command line.
    use super::System;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct Fake {
        pub answers: HashMap<String, Result<String, String>>,
        pub programs: Vec<&'static str>,
        pub asked: Mutex<Vec<String>>,
        /// Catalogue folders, pictures by address, and whether other pictures are really downloaded.
        pub catalogues: Vec<(String, std::path::PathBuf)>,
        pub pictures: HashMap<String, Vec<u8>>,
        pub online: bool,
    }
    impl Fake {
        pub fn answer(mut self, command: &str, text: &str) -> Fake {
            self.answers.insert(command.to_string(), Ok(text.to_string()));
            self
        }
    }
    impl System for Fake {
        fn read(&self, argv: &[&str]) -> Result<String, String> {
            let line = argv.join(" ");
            self.asked.lock().unwrap().push(line.clone());
            // fetches are matched by their address
            let key = if argv[0] == "curl" { format!("curl {}", argv.last().unwrap_or(&"")) } else { line.clone() };
            self.answers.get(&key).cloned().unwrap_or_else(|| Err(format!("no answer for: {key}")))
        }
        fn has(&self, program: &str) -> bool {
            self.programs.contains(&program)
        }
        fn catalogues(&self) -> Vec<(String, std::path::PathBuf)> {
            self.catalogues.clone()
        }
        fn fetch(&self, url: &str, to: &std::path::Path) -> Result<(), String> {
            self.asked.lock().unwrap().push(format!("fetch {url}"));
            match self.pictures.get(url) {
                Some(bytes) => std::fs::write(to, bytes).map_err(|e| e.to_string()),
                None if self.online => super::Real.fetch(url, to),
                None => Err("no such picture".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    #[test]
    fn pacman_answers_are_understood() {
        let f = Fake::default().answer("pacman -Q", "fzf 0.75.0-1\nmy-tool 1.0-1\nzlib 1.3-2\n").answer("pacman -Qe", "fzf 0.75.0-1\nmy-tool 1.0-1\n").answer("pacman -Qm", "my-tool 1.0-1\n");
        let v = installed(&f).unwrap();
        assert_eq!(v.len(), 3);
        assert!(v[0].explicit && v[0].source == Source::Repo);
        assert!(v[1].source == Source::Aur && !v[2].explicit);
        let s = parse_search("extra/fzf 0.75.0-1 [installed]\n    Command-line fuzzy finder\ncore/zlib 1.3-2 (base)\n    Compression\n");
        assert_eq!((s[0].name.as_str(), s[0].origin.as_str(), s[0].installed, s[0].description.as_str()), ("fzf", "extra", true, "Command-line fuzzy finder"));
        assert!(!s[1].installed);
        let u = parse_upgrades("fzf 0.75.0-1 -> 0.76.0-1\nold 1 -> 2 [ignored]\nnonsense\n", Source::Repo);
        assert_eq!((u.len(), u[0].update.as_str()), (1, "0.76.0-1"));
    }

    #[test]
    fn searches_never_pass_expressions_or_options() {
        let f = Fake::default().answer("pacman -Ss -- fzf", "extra/fzf 1-1\n    x\n");
        assert_eq!(search_repos(&f, "fzf .* -y $()").unwrap().len(), 1);
        assert!(search_repos(&f, "-Syu").unwrap().is_empty() && search_repos(&f, "  ").unwrap().is_empty());
        for bad in ["", "-Syu", "a b", "x;rm", "$(id)", "a/b"] {
            assert!(!valid_name(bad), "{bad}");
            assert!(remove(&Package { name: bad.into(), ..Default::default() }).is_err());
        }
    }

    #[test]
    fn aur_and_flatpak() {
        let json = r#"{"type":"search","results":[{"Name":"zed-git","Version":"1-1","Description":"editor","NumVotes":3,"OutOfDate":null,"Maintainer":"someone"},{"Name":"zed","Version":"2-1","Description":null,"NumVotes":90,"OutOfDate":1700000000,"Maintainer":null},{"Name":"bad name","Version":"1"}]}"#;
        let mut f = Fake::default().answer("curl https://aur.archlinux.org/rpc/v5/search/zed%20x?by=name-desc", json).answer("pacman -Qq", "zed\n");
        let v = search_aur(&f, "zed x").unwrap();
        assert_eq!(v.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["zed", "zed-git"], "popular first");
        assert!(v[0].installed && v[0].flagged && v[0].votes == 90);
        assert!(parse_aur(r#"{"type":"error","error":"Too many package results."}"#).unwrap_err().contains("Too many"));
        assert!(parse_aur("<html>").is_err());
        assert!(search_aur(&f, "z").unwrap().is_empty(), "one letter is not searched");
        // installing needs a helper, and runs where it can be seen
        assert!(install(&f, &v[1]).unwrap_err().contains("helper"));
        f.programs = vec!["yay", "kitty"];
        let c = install(&f, &v[1]).unwrap();
        assert_eq!((c.argv, c.terminal), (vec!["yay".to_string(), "-S".into(), "--".into(), "zed-git".into()], true));
        let f = Fake::default().answer("flatpak list --app --columns=application,name,version,origin", "org.a.App\tApp\t1.0\tflathub\n").answer("flatpak search --columns=application,name,version,description,remotes app", "org.a.App\tApp\t1.0\tThe app\tflathub\norg.b.Other\tOther app\t2\tAnother\tflathub,fedora\n").answer("flatpak remotes --columns=name,url,options", "flathub\thttps://x\tuser\n");
        let v = flatpak_search(&f, "app").unwrap();
        assert!(v[0].installed && !v[1].installed && v[1].origin == "flathub");
        assert_eq!(install(&f, &v[1]).unwrap().argv, ["flatpak", "install", "--user", "--noninteractive", "-y", "flathub", "org.b.Other"]);
        assert_eq!(remove(&v[0]).unwrap().argv[1], "uninstall");
    }

    #[test]
    fn updates_use_a_private_database_and_changes_are_explicit() {
        let scratch = std::env::temp_dir().join(format!("glass-pkg-db-{}", std::process::id()));
        let db = scratch.display().to_string();
        let mut f = Fake::default().answer(&format!("fakeroot -- pacman -Sy --disable-sandbox --dbpath {db} --logfile /dev/null"), "").answer(&format!("pacman -Qu --dbpath {db}"), "fzf 1-1 -> 2-1\n").answer("yay -Qua", "zed 1 -> 2\n").answer("flatpak remote-ls --updates --app --columns=application,name,version", "org.a.App\tApp\t1.1\n");
        f.programs = vec!["pacman", "fakeroot", "yay", "flatpak"];
        let u = updates(&f, &scratch);
        assert_eq!(u.packages.len(), 3, "{u:?}");
        assert!(u.notes.is_empty());
        assert!(f.asked.lock().unwrap().iter().all(|c| !c.starts_with("pacman -Sy")), "the system database is never refreshed");
        // without fakeroot: the old database, and it says so
        f.programs = vec!["pacman"];
        f = Fake { answers: f.answers.clone(), programs: f.programs.clone(), asked: Default::default() }.answer("pacman -Qu", "");
        assert!(updates(&f, &scratch).notes[0].contains("as of the last system refresh"));
        let _ = std::fs::remove_dir_all(&scratch);
        // a package others need says so
        let f2 = Fake::default().answer("pacman -Rsp --print-format %n %v -- zlib", ":: removing zlib breaks dependency 'zlib' required by android-sdk\n:: removing zlib breaks dependency 'zlib' required by file\n").answer("pacman -Rsp --print-format %n %v -- fzf", "fzf 1-1\n");
        let p = |n: &str| Package { name: n.into(), ..Default::default() };
        assert!(affected(&f2, &p("zlib"), true).unwrap_err().contains("2 other packages need it (android-sdk, file)"));
        assert_eq!(affected(&f2, &p("fzf"), true).unwrap(), ["fzf 1-1"]);
        // removal goes through pkexec; terminal commands get the words as arguments
        let c = remove(&Package { name: "fzf".into(), ..Default::default() }).unwrap();
        assert_eq!(c.argv, ["pkexec", "pacman", "-Rs", "--noconfirm", "--", "fzf"]);
        let f = Fake { programs: vec!["kitty"], ..Default::default() };
        let t = in_terminal(&f, &update_system(&f)).unwrap();
        assert_eq!(&t[..3], ["kitty", "sh", "-c"]);
        assert_eq!(&t[t.len() - 3..], ["sudo", "pacman", "-Syu"]);
        assert!(!t[3].contains("pacman"));
    }
}
