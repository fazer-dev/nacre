//! What starts when you sign in (XDG autostart): list the entries, switch them on and off, add apps or your own commands
//! and scripts, remove yours. System entries are never changed: turning one off writes your own override.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The file name, which identifies the entry across the directories.
    pub file: String,
    pub path: PathBuf,
    pub name: String,
    pub command: String,
    pub enabled: bool,
    /// Installed for everyone (it can be turned off, not removed).
    pub system: bool,
    /// Added here (Task Manager).
    pub custom: bool,
    /// Meant for another desktop only, so it does not start in Glass.
    pub other_desktop: bool,
}

fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut in_entry = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
        } else if in_entry {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim() == key {
                    return Some(v.trim());
                }
            }
        }
    }
    None
}
/// `text` with `key=val` in its [Desktop Entry] section (replaced or added).
fn with_value(text: &str, key: &str, val: &str) -> String {
    let mut out: Vec<String> = vec![];
    let (mut in_entry, mut done) = (false, false);
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            if in_entry && !done {
                out.push(format!("{key}={val}"));
                done = true;
            }
            in_entry = t == "[Desktop Entry]";
        } else if in_entry && t.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            if !done {
                out.push(format!("{key}={val}"));
                done = true;
            }
            continue;
        }
        out.push(l.to_string());
    }
    if !done {
        if !in_entry {
            out.push("[Desktop Entry]".into());
        }
        out.push(format!("{key}={val}"));
    }
    out.join("\n") + "\n"
}
fn off(text: &str) -> bool {
    value(text, "Hidden").is_some_and(|v| v.eq_ignore_ascii_case("true")) || value(text, "X-GNOME-Autostart-enabled").is_some_and(|v| v.eq_ignore_ascii_case("false"))
}

/// Every entry of the directories (`dirs[0]` is yours and overrides the others), by name.
pub fn list(dirs: &[PathBuf]) -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    for (k, d) in dirs.iter().enumerate() {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            let file = e.file_name().to_string_lossy().into_owned();
            if !file.ends_with(".desktop") || file.starts_with('.') {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            if let Some(x) = out.iter_mut().find(|x| x.file == file) {
                // yours is listed already; remember that a system one lies underneath, and borrow missing details
                x.system |= k > 0;
                if x.command.is_empty() {
                    x.command = value(&text, "Exec").unwrap_or_default().to_string();
                }
                if x.name == x.file {
                    x.name = value(&text, "Name").unwrap_or(&file).to_string();
                }
                continue;
            }
            let only = value(&text, "OnlyShowIn").is_some_and(|v| !v.split(';').any(|s| s == "Glass"));
            let not = value(&text, "NotShowIn").is_some_and(|v| v.split(';').any(|s| s == "Glass"));
            out.push(Entry {
                name: value(&text, "Name").unwrap_or(&file).to_string(),
                command: value(&text, "Exec").unwrap_or_default().to_string(),
                enabled: !off(&text),
                system: k > 0,
                custom: value(&text, "X-Glass-Custom") == Some("true"),
                other_desktop: only || not,
                file,
                path,
            });
        }
    }
    out.sort_by_key(|e| e.name.to_lowercase());
    out
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("glass-tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Turn an entry on or off for you.
pub fn set_enabled(dirs: &[PathBuf], file: &str, on: bool) -> Result<(), String> {
    check_name(file)?;
    let mine = dirs.first().ok_or("no folder for your entries")?.join(file);
    let system = dirs.iter().skip(1).map(|d| d.join(file)).find(|p| p.is_file());
    let text = std::fs::read_to_string(&mine).ok().or_else(|| system.as_ref().and_then(|p| std::fs::read_to_string(p).ok())).ok_or("The entry no longer exists")?;
    let mut new = with_value(&text, "Hidden", if on { "false" } else { "true" });
    if value(&new, "X-GNOME-Autostart-enabled").is_some() {
        new = with_value(&new, "X-GNOME-Autostart-enabled", if on { "true" } else { "false" });
    }
    // turning a system entry back on: if your copy only differs by the switch, drop the copy
    if on {
        if let Some(s) = system.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) {
            let strip = |t: &str| t.lines().filter(|l| !l.starts_with("Hidden=") && !l.starts_with("X-GNOME-Autostart-enabled=")).map(str::trim_end).collect::<Vec<_>>().join("\n");
            if !off(&s) && strip(&s) == strip(&new) {
                return match std::fs::remove_file(&mine) {
                    Ok(()) => Ok(()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(e) => Err(e.to_string()),
                };
            }
        }
    }
    write(&mine, &new)
}

fn check_name(file: &str) -> Result<(), String> {
    if file.ends_with(".desktop") && !file.contains('/') && !file.starts_with('.') {
        Ok(())
    } else {
        Err("Not a startup entry".into())
    }
}

/// An `Exec=` argument, quoted for the desktop entry format.
fn quote(a: &str) -> String {
    if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:@+,".contains(c)) {
        return a.to_string();
    }
    let mut q = String::from("\"");
    for c in a.chars() {
        if matches!(c, '"' | '\\' | '$' | '`') {
            q.push('\\');
        }
        if c == '%' {
            q.push('%');
        }
        q.push(c);
    }
    q.push('"');
    q
}
/// The `Exec=` line for a program with arguments.
pub fn exec_of(argv: &[String]) -> String {
    argv.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")
}
/// What to run for something typed: a script file (run with `sh` if it is not executable), or a command line (run by the shell).
pub fn argv_for_command(command: &str) -> Vec<String> {
    let c = command.trim();
    let expanded = match c.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
        None => c.to_string(),
    };
    let p = Path::new(&expanded);
    if p.is_file() {
        use std::os::unix::fs::PermissionsExt;
        let executable = p.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
        return if executable { vec![expanded] } else { vec!["sh".into(), expanded] };
    }
    vec!["sh".into(), "-c".into(), c.to_string()]
}

/// Add your own entry. Returns its file name.
pub fn add(dirs: &[PathBuf], name: &str, argv: &[String]) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.contains('\n') {
        return Err("Give it a name".into());
    }
    if argv.is_empty() || argv.iter().any(|a| a.contains('\n')) {
        return Err("Enter a command or the path of a script (on one line)".into());
    }
    let dir = dirs.first().ok_or("no folder for your entries")?;
    let slug: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect::<String>().trim_matches('-').chars().take(40).collect();
    let slug = if slug.is_empty() { "entry".to_string() } else { slug };
    let mut file = format!("glass-custom-{slug}.desktop");
    let mut n = 2;
    while dir.join(&file).exists() {
        file = format!("glass-custom-{slug}-{n}.desktop");
        n += 1;
    }
    write(&dir.join(&file), &format!("[Desktop Entry]\nType=Application\nName={name}\nExec={}\nX-Glass-Custom=true\nHidden=false\n", exec_of(argv)))?;
    Ok(file)
}

/// Remove an entry you added. System entries can only be turned off.
pub fn remove(dirs: &[PathBuf], file: &str) -> Result<(), String> {
    check_name(file)?;
    if dirs.iter().skip(1).any(|d| d.join(file).is_file()) {
        return Err("This one belongs to the system: it can be turned off, not removed".into());
    }
    std::fs::remove_file(dirs.first().ok_or("no folder")?.join(file)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list_toggle_add_remove_round_trip_through_what_login_starts() {
        let base = std::env::temp_dir().join(format!("glass-startup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dirs = vec![base.join("user"), base.join("system")];
        std::fs::create_dir_all(&dirs[1]).unwrap();
        std::fs::write(dirs[1].join("tray.desktop"), "[Desktop Entry]\nType=Application\nName=Tray\nExec=trayd --x\n").unwrap();
        std::fs::write(dirs[1].join("gnome.desktop"), "[Desktop Entry]\nType=Application\nName=Gnome thing\nExec=g\nOnlyShowIn=GNOME;\n").unwrap();
        let starts = || crate::apps::autostart(&dirs);
        let l = list(&dirs);
        assert_eq!(l.iter().map(|e| (e.name.as_str(), e.enabled, e.system, e.other_desktop)).collect::<Vec<_>>(), vec![("Gnome thing", true, true, true), ("Tray", true, true, false)]);
        assert_eq!(starts(), vec![vec!["trayd".to_string(), "--x".to_string()]]);
        // off: an override of yours; the system file is untouched
        let before = std::fs::read_to_string(dirs[1].join("tray.desktop")).unwrap();
        set_enabled(&dirs, "tray.desktop", false).unwrap();
        assert!(starts().is_empty() && !list(&dirs).iter().find(|e| e.file == "tray.desktop").unwrap().enabled);
        assert_eq!(std::fs::read_to_string(dirs[1].join("tray.desktop")).unwrap(), before);
        assert!(remove(&dirs, "tray.desktop").is_err(), "system entries cannot be removed");
        set_enabled(&dirs, "tray.desktop", true).unwrap();
        assert!(!dirs[0].join("tray.desktop").exists(), "the override is cleaned up");
        assert_eq!(starts().len(), 1);
        // your own commands, with everything that needs quoting, come back exactly
        let cmd = r#"echo "hi $USER" && sleep 1; printf '100%' > /tmp/x\y"#;
        let f = add(&dirs, "My script!", &argv_for_command(cmd)).unwrap();
        assert_eq!(f, "glass-custom-my-script.desktop");
        assert!(starts().contains(&vec!["sh".to_string(), "-c".to_string(), cmd.to_string()]), "{:?}", starts());
        let script = base.join("with space.sh");
        std::fs::write(&script, "true\n").unwrap();
        assert_eq!(argv_for_command(script.to_str().unwrap()), vec!["sh".to_string(), script.to_string_lossy().into_owned()]);
        let f2 = add(&dirs, "My script!", &argv_for_command(script.to_str().unwrap())).unwrap();
        assert_ne!(f, f2);
        assert!(list(&dirs).iter().any(|e| e.file == f && e.custom && !e.system));
        set_enabled(&dirs, &f, false).unwrap();
        assert_eq!(starts().len(), 2);
        remove(&dirs, &f).unwrap();
        remove(&dirs, &f2).unwrap();
        assert_eq!(starts().len(), 1);
        assert!(add(&dirs, "  ", &["x".into()]).is_err() && set_enabled(&dirs, "../evil.desktop", true).is_err());
        let _ = std::fs::remove_dir_all(base);
    }
}
