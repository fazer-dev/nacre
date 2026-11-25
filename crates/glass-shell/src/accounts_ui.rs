//! What the Users & Accounts and Login & Security pages show: read from the system, never written.
use glass_auth::accounts::{self, Account};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct SecInfo {
    pub me: Option<Account>,
    pub others: Vec<Account>,
    /// ~/.face and friends, if there is a picture.
    pub avatar_path: Option<PathBuf>,
    /// "sddm", "gdm", "greetd", "lightdm", ... or empty when the machine starts in a text console.
    pub login_manager: String,
    /// Where the Glass session entry is registered, if it is.
    pub glass_entry: Option<PathBuf>,
    /// "Off", or "<user> (<manager>)".
    pub autologin: String,
    /// "Not installed", "Installed, not in use", "In use by greetd".
    pub glass_greeter: String,
    /// Helper scripts found next to the running binaries / in the source tree.
    pub useradd: Option<PathBuf>,
    pub install_session: Option<PathBuf>,
}

fn etc() -> PathBuf {
    std::env::var("GLASS_ETC").map(PathBuf::from).unwrap_or_else(|_| "/etc".into())
}

/// Which display manager starts at boot: the target of display-manager.service.
pub fn login_manager(etc: &Path) -> String {
    if let Ok(t) = std::fs::read_link(etc.join("systemd/system/display-manager.service")) {
        if let Some(n) = t.file_stem() {
            return n.to_string_lossy().to_string();
        }
    }
    String::new()
}

/// Automatic login, from SDDM (`[Autologin] User=`) or greetd (`[initial_session] user =`).
pub fn autologin(etc: &Path) -> String {
    let mut sddm: Option<String> = None;
    let mut files: Vec<PathBuf> = vec![etc.join("sddm.conf")];
    if let Ok(rd) = std::fs::read_dir(etc.join("sddm.conf.d")) {
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "conf")).collect();
        v.sort();
        files.extend(v);
    }
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        let mut in_auto = false;
        for l in text.lines().map(str::trim) {
            if l.starts_with('[') {
                in_auto = l.eq_ignore_ascii_case("[Autologin]");
            } else if in_auto {
                if let Some(v) = l.strip_prefix("User=") {
                    // an empty value in a later file does not erase an earlier one
                    if !v.trim().is_empty() {
                        sddm = Some(v.trim().to_string());
                    }
                }
            }
        }
    }
    if let Some(u) = sddm {
        return format!("{u} (SDDM)");
    }
    if let Ok(text) = std::fs::read_to_string(etc.join("greetd/config.toml")) {
        let mut in_init = false;
        for l in text.lines().map(str::trim) {
            if l.starts_with('[') {
                in_init = l == "[initial_session]";
            } else if in_init {
                if let Some(v) = l.strip_prefix("user").map(|r| r.trim_start().trim_start_matches('=').trim().trim_matches('"')) {
                    if !v.is_empty() {
                        return format!("{v} (greetd)");
                    }
                }
            }
        }
    }
    "Off".into()
}

pub fn glass_greeter(etc: &Path, installed: bool) -> String {
    let in_use = std::fs::read_to_string(etc.join("greetd/config.toml")).map(|t| t.contains("glass-greeter")).unwrap_or(false);
    if in_use {
        "In use by greetd".into()
    } else if installed {
        "Installed, not in use".into()
    } else {
        "Not installed".into()
    }
}

/// A helper script shipped with Glass: in the same directory as our binaries, or in the source tree's tools/.
pub fn find_tool(names: &[&str]) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bin = exe.parent()?;
    for dir in [bin.to_path_buf(), bin.join("../../tools"), bin.join("../tools")] {
        for n in names {
            let p = dir.join(n);
            if p.is_file() {
                return std::fs::canonicalize(&p).ok().or(Some(p));
            }
        }
    }
    None
}

pub fn load() -> SecInfo {
    let etc = etc();
    let me = accounts::current();
    let mut all = accounts::list();
    if let Some(m) = &me {
        all.retain(|a| a.name != m.name);
    }
    let avatar_path = me.as_ref().and_then(|m| {
        [m.home.join(".face"), m.home.join(".face.icon"), PathBuf::from("/var/lib/AccountsService/icons").join(&m.name)].into_iter().find(|p| p.is_file())
    });
    let glass_entry = {
        let dirs: Vec<PathBuf> = std::env::var("GLASS_SESSIONS_DIRS").map(|d| d.split(':').map(PathBuf::from).collect()).unwrap_or_else(|_| {
            let mut v: Vec<PathBuf> = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into()).split(':').filter(|s| !s.is_empty()).map(|d| PathBuf::from(d).join("wayland-sessions")).collect();
            v.push("/usr/share/wayland-sessions".into());
            v
        });
        dirs.into_iter().map(|d| d.join("glass.desktop")).find(|p| std::fs::read_to_string(p).is_ok_and(|t| t.lines().any(|l| l == "X-Glass-Managed=true")))
    };
    SecInfo {
        me,
        others: all,
        avatar_path,
        login_manager: login_manager(&etc),
        glass_entry,
        autologin: autologin(&etc),
        glass_greeter: glass_greeter(&etc, crate::apps::in_path("glass-greeter")),
        useradd: find_tool(&["glass-useradd"]),
        install_session: find_tool(&["glass-install-session", "install-session.sh"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("glass-etc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_login_manager_is_the_target_of_display_manager_service() {
        let etc = fixture("dm");
        std::fs::create_dir_all(etc.join("systemd/system")).unwrap();
        std::os::unix::fs::symlink("/usr/lib/systemd/system/sddm.service", etc.join("systemd/system/display-manager.service")).unwrap();
        assert_eq!(login_manager(&etc), "sddm");
        assert_eq!(login_manager(&fixture("none")), "", "a text-console machine has none");
    }

    #[test]
    fn automatic_login_is_read_from_sddm_and_greetd_without_being_changed() {
        let etc = fixture("auto");
        assert_eq!(autologin(&etc), "Off");
        std::fs::create_dir_all(etc.join("sddm.conf.d")).unwrap();
        std::fs::write(etc.join("sddm.conf.d/a.conf"), "[Theme]\nUser=not-this\n[Autologin]\nUser=ada\nSession=glass\n").unwrap();
        assert_eq!(autologin(&etc), "ada (SDDM)", "only the [Autologin] section counts");
        std::fs::write(etc.join("sddm.conf.d/z.conf"), "[Autologin]\nUser=\n").unwrap();
        assert_eq!(autologin(&etc), "ada (SDDM)", "an empty later value does not erase it");
        let etc2 = fixture("auto2");
        std::fs::create_dir_all(etc2.join("greetd")).unwrap();
        std::fs::write(etc2.join("greetd/config.toml"), "[default_session]\nuser = \"greeter\"\n[initial_session]\ncommand = \"glass-start\"\nuser = \"bob\"\n").unwrap();
        assert_eq!(autologin(&etc2), "bob (greetd)");
        assert_eq!(glass_greeter(&etc2, true), "Installed, not in use");
        std::fs::write(etc2.join("greetd/config.toml"), "[default_session]\ncommand = \"glass-session --drm --spawn glass-greeter\"\n").unwrap();
        assert_eq!(glass_greeter(&etc2, true), "In use by greetd");
        assert_eq!(glass_greeter(&fixture("g3"), false), "Not installed");
    }
}
