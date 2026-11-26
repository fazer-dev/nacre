//! Discovery of installed applications from XDG desktop entries (`*.desktop`).
//! Read-only: this module never writes anything.
use std::path::{Path, PathBuf};

/// A desktop-entry action ("New Window", "New Private Window", ...).
#[derive(Clone, Debug, PartialEq)]
pub struct AppAction {
    pub name: String,
    pub argv: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DesktopApp {
    /// Desktop-file id, e.g. "glass-files.desktop".
    pub id: String,
    pub name: String,
    /// StartupWMClass (the window's app id), empty when the entry does not say.
    pub wm_class: String,
    pub argv: Vec<String>,
    pub comment: String,
    /// Handles http(s) links (MimeType x-scheme-handler/http or Categories WebBrowser).
    pub browser: bool,
    /// `Icon=` value: an icon-theme name or an absolute path.
    pub icon: String,
    /// `Terminal=true`: a console program, started inside a terminal emulator.
    pub terminal: bool,
    pub actions: Vec<AppAction>,
    /// DBusActivatable without an Exec line: started with `gio launch <file>`.
    pub dbus_only: bool,
    /// The file types it says it opens (`MimeType=`).
    pub mime: Vec<String>,
}

/// Directories searched, highest precedence first. `GLASS_APPS_DIRS` (colon separated) overrides (used by tests).
pub fn app_dirs() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("GLASS_APPS_DIRS") {
        return v.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    }
    let mut dirs = vec![];
    let home_data = std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share"));
    dirs.push(home_data.join("applications"));
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    for d in sys.split(':').filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(d).join("applications"));
    }
    // Glass's own packages: next to our binary (an installed prefix) or in the source tree (development)
    if let Ok(exe) = std::env::current_exe() {
        if let Some(bin) = exe.parent() {
            dirs.push(bin.join("../share/applications"));
            dirs.push(bin.join("../../packaging/applications"));
        }
    }
    dirs
}

/// Scan directories; the first entry for a given desktop-file id wins; sorted by name.
pub fn scan(dirs: &[PathBuf]) -> Vec<DesktopApp> {
    let mut seen_ids = std::collections::HashSet::new();
    let mut out: Vec<DesktopApp> = vec![];
    let bindir = std::env::var("GLASS_BINDIR").ok().or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_string_lossy().to_string()))).unwrap_or_default();
    for dir in dirs {
        walk(dir, dir, &bindir, &mut seen_ids, &mut out, false);
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.name.cmp(&b.name)));
    out.dedup_by(|a, b| a.name == b.name && a.argv == b.argv);
    out
}

fn walk(root: &Path, dir: &Path, bindir: &str, seen: &mut std::collections::HashSet<String>, out: &mut Vec<DesktopApp>, autostart: bool) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            walk(root, &p, bindir, seen, out, autostart);
        } else if p.extension().is_some_and(|x| x == "desktop") {
            // desktop-file id: path relative to the applications dir with '/' -> '-'
            let id = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('/', "-");
            if !seen.insert(id) {
                continue;
            }
            if let Ok(mut text) = std::fs::read_to_string(&p) {
                if autostart {
                    // autostart entries are usually hidden from menus (NoDisplay) and may be switched off the GNOME way
                    text = text.lines().filter(|l| !l.trim_start().starts_with("NoDisplay")).map(|l| if l.trim().eq_ignore_ascii_case("X-GNOME-Autostart-enabled=false") { "Hidden=true" } else { l }).collect::<Vec<_>>().join("\n");
                }
                // packaging entries use @BINDIR@ for the directory our own binaries live in
                if let Some(mut app) = parse_desktop(&text.replace("@BINDIR@", bindir)) {
                    if app.dbus_only {
                        app.argv = vec!["gio".into(), "launch".into(), p.to_string_lossy().to_string()];
                    }
                    app.id = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('/', "-");
                    out.push(app);
                }
            }
        }
    }
}

/// Directories with autostart entries, user first (a user file of the same name overrides a system one).
/// `GLASS_AUTOSTART_DIRS` (colon separated) overrides (used by tests).
pub fn autostart_dirs() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("GLASS_AUTOSTART_DIRS") {
        return v.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    }
    let home = std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    let mut dirs = vec![home.join("autostart")];
    for d in std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".into()).split(':').filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(d).join("autostart"));
    }
    dirs
}

/// What to start at login: every enabled autostart entry once, in a stable order.
pub fn autostart(dirs: &[PathBuf]) -> Vec<Vec<String>> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<DesktopApp> = vec![];
    for dir in dirs {
        walk(dir, dir, "", &mut seen, &mut out, true);
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.iter().map(launch_argv).collect()
}

pub fn in_path(prog: &str) -> bool {
    if prog.contains('/') {
        return Path::new(prog).exists();
    }
    std::env::var("PATH").unwrap_or_default().split(':').any(|d| Path::new(d).join(prog).exists())
}

/// Parse one desktop entry. Returns None for entries that must not be shown or cannot be launched here.
pub fn parse_desktop(text: &str) -> Option<DesktopApp> {
    #[derive(PartialEq)]
    enum Sec {
        Entry,
        Action(String),
        Other,
    }
    let mut sec = Sec::Other;
    let (mut name, mut exec, mut comment, mut wm_class) = (None, None, String::new(), String::new());
    let mut browser = false;
    let mut mime: Vec<String> = vec![];
    let (mut icon, mut action_ids, mut dbus) = (String::new(), Vec::<String>::new(), false);
    let mut action_data: std::collections::HashMap<String, (String, String)> = Default::default();
    let (mut typ, mut hidden, mut terminal, mut try_exec, mut only_show_in, mut not_show_in) = (None, false, false, None, false, false);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            sec = if line == "[Desktop Entry]" {
                Sec::Entry
            } else if let Some(id) = line.strip_prefix("[Desktop Action ").and_then(|r| r.strip_suffix(']')) {
                Sec::Action(id.to_string())
            } else {
                Sec::Other
            };
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if let Sec::Action(id) = &sec {
            let e = action_data.entry(id.clone()).or_default();
            match k {
                "Name" => e.0 = v.to_string(),
                "Exec" => e.1 = v.to_string(),
                _ => {}
            }
            continue;
        }
        if sec != Sec::Entry {
            continue;
        }
        match k {
            "Type" => typ = Some(v.to_string()),
            "Name" => name = Some(v.to_string()),
            "Comment" => comment = v.to_string(),
            "StartupWMClass" => wm_class = v.to_string(),
            "Exec" => exec = Some(v.to_string()),
            "Icon" => icon = v.to_string(),
            "Actions" => action_ids = v.split(';').filter(|a| !a.is_empty()).map(|a| a.to_string()).collect(),
            "DBusActivatable" => dbus = v.eq_ignore_ascii_case("true"),
            "TryExec" => try_exec = Some(v.to_string()),
            "NoDisplay" | "Hidden" => hidden |= v.eq_ignore_ascii_case("true"),
            "Terminal" => terminal = v.eq_ignore_ascii_case("true"),
            "MimeType" => {
                browser |= v.split(';').any(|m| m == "x-scheme-handler/http" || m == "x-scheme-handler/https");
                mime = v.split(';').filter(|m| !m.is_empty()).map(|m| m.to_string()).collect();
            }
            "Categories" => browser |= v.split(';').any(|m| m == "WebBrowser"),
            "OnlyShowIn" => only_show_in = v.split(';').any(|s| !s.is_empty() && s != "Glass"),
            "NotShowIn" => not_show_in = v.split(';').any(|s| s == "Glass"),
            _ => {}
        }
    }
    if typ.as_deref() != Some("Application") || hidden || only_show_in || not_show_in {
        return None;
    }
    if let Some(t) = try_exec {
        if !in_path(&t) {
            return None;
        }
    }
    let argv = exec.map(|e| split_exec(&e)).unwrap_or_default();
    let dbus_only = argv.is_empty() && dbus;
    if argv.is_empty() && !dbus_only {
        return None;
    }
    let actions = action_ids
        .iter()
        .filter_map(|id| action_data.get(id))
        .filter(|(n, e)| !n.is_empty() && !e.is_empty())
        .map(|(n, e)| AppAction { name: n.clone(), argv: split_exec(e) })
        .filter(|a| !a.argv.is_empty())
        .collect();
    Some(DesktopApp { id: String::new(), name: name.filter(|n| !n.is_empty())?, wm_class, argv, comment, browser, icon, terminal, actions, dbus_only, mime })
}

/// Terminal emulators we know how to run a command in: (program, arguments placed before the command).
const TERMINALS: [(&str, &[&str]); 9] = [("kitty", &[]), ("foot", &[]), ("alacritty", &["-e"]), ("wezterm", &["start", "--"]), ("konsole", &["-e"]), ("gnome-terminal", &["--"]), ("kgx", &["--"]), ("xfce4-terminal", &["-x"]), ("xterm", &["-e"])];

/// The command line that starts `argv` inside a terminal emulator ($TERMINAL first, then whatever is installed).
pub fn terminal_wrap(argv: &[String], exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let env_term = std::env::var("TERMINAL").ok().filter(|t| !t.is_empty());
    let mut candidates: Vec<String> = env_term.into_iter().collect();
    candidates.extend(TERMINALS.iter().map(|(t, _)| t.to_string()));
    for t in candidates {
        if !exists(&t) {
            continue;
        }
        let base = Path::new(&t).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(t.clone());
        let pre: &[&str] = TERMINALS.iter().find(|(n, _)| *n == base).map(|(_, p)| *p).unwrap_or(&["-e"]);
        let mut out = vec![t.clone()];
        out.extend(pre.iter().map(|s| s.to_string()));
        out.extend(argv.iter().cloned());
        return out;
    }
    argv.to_vec()
}

/// What to run to start an application (console programs go through a terminal emulator).
pub fn launch_argv(a: &DesktopApp) -> Vec<String> {
    if a.terminal {
        terminal_wrap(&a.argv, &|p| in_path(p))
    } else {
        a.argv.clone()
    }
}

/// Split an Exec line into argv: honours double quotes and backslash escapes, drops field codes (%f %U ...), `%%` -> `%`.
pub fn split_exec(s: &str) -> Vec<String> {
    let mut args: Vec<String> = vec![];
    let mut cur = String::new();
    let mut in_arg = false;
    let mut quoted = false;
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                quoted = !quoted;
                in_arg = true;
            }
            '\\' if quoted => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            '%' => match chars.next() {
                Some('%') => {
                    cur.push('%');
                    in_arg = true;
                }
                Some(_) => {} // field code: dropped
                None => {}
            },
            c if c.is_whitespace() && !quoted => {
                if in_arg {
                    args.push(std::mem::take(&mut cur));
                    in_arg = false;
                }
            }
            c => {
                cur.push(c);
                in_arg = true;
            }
        }
    }
    if in_arg {
        args.push(cur);
    }
    args.into_iter().filter(|a| !a.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_splitting() {
        assert_eq!(split_exec("firefox %u"), ["firefox"]);
        assert_eq!(split_exec(r#""/opt/my app/run" --flag "a b" %F"#), ["/opt/my app/run", "--flag", "a b"]);
        assert_eq!(split_exec("env FOO=1 prog --open=%f 100%%"), ["env", "FOO=1", "prog", "--open=", "100%"]);
        assert_eq!(split_exec("  spaced   out  "), ["spaced", "out"]);
    }

    #[test]
    fn entry_filtering() {
        let ok = "[Desktop Entry]\nType=Application\nName=Calc\nExec=calc %U\nComment=Do sums\n";
        let a = parse_desktop(ok).unwrap();
        assert_eq!((a.name.as_str(), a.argv.as_slice(), a.comment.as_str()), ("Calc", &["calc".to_string()][..], "Do sums"));
        let w = parse_desktop("[Desktop Entry]\nType=Application\nName=Z\nExec=z\nStartupWMClass=zed\n").unwrap();
        assert_eq!(w.wm_class, "zed");
        for bad in [
            "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n",
            "[Desktop Entry]\nType=Application\nName=X\nExec=x\nHidden=true\n",
            "[Desktop Entry]\nType=Application\nName=X\nExec=x\nOnlyShowIn=GNOME;\n",
            "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNotShowIn=Glass;\n",
            "[Desktop Entry]\nType=Application\nName=X\nExec=x\nTryExec=/definitely/not/here\n",
            "[Desktop Entry]\nType=Link\nName=X\nExec=x\n",
            "[Desktop Entry]\nType=Application\nExec=x\n",
            "[Desktop Entry]\nType=Application\nName=X\n",
            "[Desktop Action new]\nType=Application\nName=X\nExec=x\n",
        ] {
            assert!(parse_desktop(bad).is_none(), "should be rejected: {bad:?}");
        }
        assert!(parse_desktop("[Desktop Entry]\nType=Application\nName=X\nExec=x\nOnlyShowIn=Glass;\n").is_some());
    }

    #[test]
    fn console_apps_actions_and_dbus_apps_are_launchable() {
        let t = parse_desktop("[Desktop Entry]\nType=Application\nName=Htop\nExec=htop\nTerminal=true\nIcon=htop\n").expect("terminal apps are listed");
        assert!(t.terminal && t.icon == "htop");
        let exists = |p: &str| p == "foot" || p == "xterm";
        assert_eq!(terminal_wrap(&["htop".into(), "-d".into(), "5".into()], &exists), ["foot", "htop", "-d", "5"]);
        assert_eq!(terminal_wrap(&["btm".into()], &|p| p == "alacritty"), ["alacritty", "-e", "btm"]);
        assert_eq!(terminal_wrap(&["x".into()], &|p| p == "gnome-terminal"), ["gnome-terminal", "--", "x"]);
        assert_eq!(terminal_wrap(&["x".into()], &|_| false), ["x"], "no terminal installed: unchanged (the launch then reports the problem)");
        let a = parse_desktop("[Desktop Entry]\nType=Application\nName=Browser\nExec=br %U\nActions=new-window;private;\n\n[Desktop Action new-window]\nName=New Window\nExec=br --new-window\n\n[Desktop Action private]\nName=New Private Window\nExec=br --private-window %U\n").unwrap();
        assert_eq!(a.actions.iter().map(|x| (x.name.as_str(), x.argv.join(" "))).collect::<Vec<_>>(), [("New Window", "br --new-window".to_string()), ("New Private Window", "br --private-window".to_string())]);
        let d = parse_desktop("[Desktop Entry]\nType=Application\nName=Dbus\nDBusActivatable=true\n").expect("D-Bus activatable apps need no Exec");
        assert!(d.dbus_only && d.argv.is_empty());
        assert!(parse_desktop("[Desktop Entry]\nType=Application\nName=NoExec\n").is_none());
    }

    #[test]
    fn scan_precedence_and_sorting() {
        let base = std::env::temp_dir().join(format!("glass-apps-test-{}", std::process::id()));
        let (a, b) = (base.join("a"), base.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let entry = |n: &str, e: &str| format!("[Desktop Entry]\nType=Application\nName={n}\nExec={e}\n");
        std::fs::write(a.join("zed.desktop"), entry("Zed", "zed-user")).unwrap();
        std::fs::write(b.join("zed.desktop"), entry("Zed", "zed-system")).unwrap(); // shadowed by dir a
        std::fs::write(b.join("alpha.desktop"), entry("alpha", "alpha")).unwrap();
        let apps = scan(&[a, b]);
        assert_eq!(apps.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["alpha", "Zed"]);
        assert_eq!(apps[1].argv, ["zed-user"], "higher-precedence dir wins");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn autostart_entries_start_once_and_the_user_can_switch_them_off() {
        let base = std::env::temp_dir().join(format!("glass-autostart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (user, sys) = (base.join("user"), base.join("sys"));
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&sys).unwrap();
        let entry = |extra: &str, exec: &str| format!("[Desktop Entry]\nType=Application\nName=x\nExec={exec}\n{extra}\n");
        std::fs::write(sys.join("a-sync.desktop"), entry("NoDisplay=true", "syncd --quiet")).unwrap(); // hidden from menus, still autostarts
        std::fs::write(sys.join("b-tray.desktop"), entry("", "trayd")).unwrap();
        std::fs::write(user.join("b-tray.desktop"), entry("Hidden=true", "trayd")).unwrap(); // user disabled the system one
        std::fs::write(sys.join("c-gnome.desktop"), entry("OnlyShowIn=GNOME;", "gnomed")).unwrap();
        std::fs::write(sys.join("d-off.desktop"), entry("X-GNOME-Autostart-enabled=false", "offd")).unwrap();
        std::fs::write(sys.join("e-missing.desktop"), entry("TryExec=/no/such/program", "missingd")).unwrap();
        std::fs::write(user.join("f-mine.desktop"), entry("", "mine --flag %u")).unwrap();
        let list = autostart(&[user, sys]);
        assert_eq!(list, vec![vec!["syncd".to_string(), "--quiet".into()], vec!["mine".into(), "--flag".into()]], "{list:?}");
        let _ = std::fs::remove_dir_all(base);
    }
}
