//! Local user accounts, read from /etc/passwd and /etc/group (read-only; nothing here changes an account).
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    /// The "real name" (GECOS up to the first comma); empty when not set.
    pub full_name: String,
    pub home: PathBuf,
    pub shell: String,
    /// Member of an administrator group (wheel, sudo or admin).
    pub admin: bool,
    pub groups: Vec<String>,
}
impl Account {
    /// Name to show: the real name if there is one, else the user name.
    pub fn display(&self) -> &str {
        if self.full_name.is_empty() { &self.name } else { &self.full_name }
    }
    /// Up to two letters for an avatar.
    pub fn initials(&self) -> String {
        let words: Vec<&str> = self.display().split_whitespace().collect();
        let s: String = match words.as_slice() {
            [] => "?".into(),
            [one] => one.chars().take(2).collect(),
            [first, .., last] => first.chars().take(1).chain(last.chars().take(1)).collect(),
        };
        s.to_uppercase()
    }
    /// A stable hue (0..360) from the user name, for the avatar colour.
    pub fn hue(&self) -> f32 {
        let mut h: u32 = 2166136261;
        for b in self.name.bytes() {
            h = (h ^ b as u32).wrapping_mul(16777619);
        }
        (h % 360) as f32
    }
}

pub const ADMIN_GROUPS: [&str; 3] = ["wheel", "sudo", "admin"];

/// People who can log in: UID 1000..65533 with a real shell. (System accounts and `nobody` are left out.)
pub fn parse(passwd: &str, group: &str) -> Vec<Account> {
    let groups: Vec<(String, u32, Vec<String>)> = group
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() >= 4).then(|| (f[0].to_string(), f[2].parse().unwrap_or(u32::MAX), f[3].split(',').filter(|m| !m.is_empty()).map(String::from).collect()))
        })
        .collect();
    let mut out: Vec<Account> = passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            if f.len() < 7 {
                return None;
            }
            let (uid, gid): (u32, u32) = (f[2].parse().ok()?, f[3].parse().ok()?);
            let shell = f[6].trim();
            if !(1000..65534).contains(&uid) || shell.is_empty() || shell.ends_with("nologin") || shell.ends_with("/false") {
                return None;
            }
            let mut gs: Vec<String> = groups.iter().filter(|(_, g, m)| *g == gid || m.iter().any(|x| x == f[0])).map(|(n, _, _)| n.clone()).collect();
            gs.sort();
            gs.dedup();
            let admin = gs.iter().any(|g| ADMIN_GROUPS.contains(&g.as_str()));
            Some(Account { name: f[0].into(), uid, gid, full_name: f[4].split(',').next().unwrap_or("").trim().into(), home: f[5].into(), shell: shell.into(), admin, groups: gs })
        })
        .collect();
    out.sort_by_key(|a| a.uid);
    out
}

pub fn list() -> Vec<Account> {
    parse(&std::fs::read_to_string("/etc/passwd").unwrap_or_default(), &std::fs::read_to_string("/etc/group").unwrap_or_default())
}

/// The account of the running user, even when it is not an ordinary login (e.g. root).
pub fn current() -> Option<Account> {
    let name = std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).ok().or_else(|| std::fs::read_to_string("/proc/self/loginuid").ok().and(None))?;
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
    // same parser, but without the "interactive" filter: look the exact name up
    let line = passwd.lines().find(|l| l.split(':').next() == Some(name.as_str()))?;
    let f: Vec<&str> = line.split(':').collect();
    if f.len() < 7 {
        return None;
    }
    let (uid, gid): (u32, u32) = (f[2].parse().ok()?, f[3].parse().ok()?);
    let mut groups: Vec<String> = group
        .lines()
        .filter_map(|l| {
            let g: Vec<&str> = l.split(':').collect();
            (g.len() >= 4 && (g[2].parse::<u32>().ok() == Some(gid) || g[3].split(',').any(|m| m == name))).then(|| g[0].to_string())
        })
        .collect();
    groups.sort();
    groups.dedup();
    let admin = uid == 0 || groups.iter().any(|g| ADMIN_GROUPS.contains(&g.as_str()));
    Some(Account { name, uid, gid, full_name: f[4].split(',').next().unwrap_or("").trim().into(), home: f[5].into(), shell: f[6].into(), admin, groups })
}

/// Login sessions installed on this system: (name, command line), from the wayland-sessions / xsessions directories.
pub fn sessions() -> Vec<(String, String)> {
    let mut dirs: Vec<PathBuf> = vec![];
    for base in std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into()).split(':').filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(base).join("wayland-sessions"));
    }
    if let Ok(d) = std::env::var("GLASS_SESSIONS_DIRS") {
        dirs = d.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    }
    sessions_in(&dirs)
}
pub fn sessions_in(dirs: &[PathBuf]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "desktop")).collect();
        files.sort();
        for p in files {
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{k}=")).map(|v| v.trim().to_string()));
            if get("Hidden").as_deref() == Some("true") || get("NoDisplay").as_deref() == Some("true") {
                continue;
            }
            if let (Some(name), Some(exec)) = (get("Name"), get("Exec")) {
                if !out.iter().any(|(n, _)| *n == name) {
                    out.push((name, exec));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\nnobody:x:65534:65534:Kernel Overflow User:/:/usr/bin/nologin\nsddm:x:964:964:SDDM:/var/lib/sddm:/usr/bin/nologin\nada:x:1000:1000:Ada Lovelace,,,:/home/ada:/bin/bash\nbob:x:1001:1001::/home/bob:/usr/bin/zsh\nsvc:x:1002:1002:Service:/srv:/usr/bin/nologin\ncarol:x:1003:100:Carol Ann Danvers,Room 1:/home/carol:/bin/fish\n";
    const GROUP: &str = "root:x:0:\nwheel:x:998:ada,carol\nusers:x:100:bob\nada:x:1000:\nbob:x:1001:\ndocker:x:970:ada,bob\n";

    #[test]
    fn only_real_people_are_listed_with_roles_and_groups() {
        let a = parse(PASSWD, GROUP);
        assert_eq!(a.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["ada", "bob", "carol"], "root, nobody and service accounts are not login accounts");
        assert!(a[0].admin && !a[1].admin && a[2].admin);
        assert_eq!(a[0].groups, ["ada", "docker", "wheel"]);
        assert_eq!(a[1].groups, ["bob", "docker", "users"], "primary + supplementary groups, sorted");
        assert_eq!(a[2].groups, ["users", "wheel"], "gid 100 is the primary group of carol");
        assert_eq!(a[0].full_name, "Ada Lovelace", "GECOS is cut at the first comma");
        assert_eq!(a[1].display(), "bob", "no real name: the user name");
    }
    #[test]
    fn avatar_initials_and_colour() {
        let a = parse(PASSWD, GROUP);
        assert_eq!((a[0].initials().as_str(), a[1].initials().as_str(), a[2].initials().as_str()), ("AL", "BO", "CD"), "first+last word, or two letters of one word");
        assert_eq!(a[0].hue(), a[0].hue());
        assert_ne!(a[0].hue(), a[1].hue());
        assert!(a.iter().all(|x| x.hue() < 360.0));
    }
    #[test]
    fn sessions_are_read_from_desktop_entries() {
        let d = std::env::temp_dir().join(format!("glass-sessions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.desktop"), "[Desktop Entry]\nName=Glass\nExec=glass-start\n").unwrap();
        std::fs::write(d.join("b.desktop"), "[Desktop Entry]\nName=Hidden one\nExec=x\nNoDisplay=true\n").unwrap();
        std::fs::write(d.join("c.desktop"), "[Desktop Entry]\nName=GNOME\nExec=gnome-session\n").unwrap();
        assert_eq!(sessions_in(&[d.clone()]), vec![("Glass".to_string(), "glass-start".to_string()), ("GNOME".to_string(), "gnome-session".to_string())]);
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn the_running_user_can_be_found() {
        // works for whoever runs the tests (even root, which is not an ordinary login account)
        if std::env::var("USER").is_ok() {
            let me = current().expect("current user");
            assert_eq!(Some(me.name.clone()), std::env::var("USER").ok());
            assert!(!me.home.as_os_str().is_empty());
        }
    }
}
