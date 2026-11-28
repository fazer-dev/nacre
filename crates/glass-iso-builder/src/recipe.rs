//! What goes into an image: its type, the apps and packages, the defaults installs start from, and files to copy. Kept
//! between runs, and written out as a folder the build script reads.
use glass_installer::{DEFAULT_PACKAGES, Preset, package_list, valid_flatpak, valid_hostname, valid_layout, valid_locale, valid_package, valid_timezone};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Apps that come with Nacre and may be left out: package and name.
pub const INCLUDED: [(&str, &str); 3] = [("firefox", "Firefox web browser"), ("vlc", "VLC media player"), ("kitty", "Kitty terminal")];
/// Popular apps to add with one click.
pub const OPTIONAL: [(&str, &str); 18] = [
    ("libreoffice-fresh", "LibreOffice"),
    ("thunderbird", "Thunderbird mail"),
    ("chromium", "Chromium"),
    ("gimp", "GIMP"),
    ("inkscape", "Inkscape"),
    ("krita", "Krita"),
    ("obs-studio", "OBS Studio"),
    ("kdenlive", "Kdenlive video"),
    ("audacity", "Audacity"),
    ("blender", "Blender"),
    ("discord", "Discord"),
    ("telegram-desktop", "Telegram"),
    ("code", "Code editor"),
    ("keepassxc", "KeePassXC"),
    ("qbittorrent", "qBittorrent"),
    ("syncthing", "Syncthing"),
    ("git", "Git"),
    ("fastfetch", "Fastfetch"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recipe {
    pub name: String,
    /// Writes Nacre to disks, to be set up at its first start (instead of a live system with an installer).
    pub flash: bool,
    /// Carries every package, so installing needs no internet.
    pub offline: bool,
    pub serial: bool,
    /// Optional apps that are on.
    pub apps: BTreeSet<String>,
    /// Included apps that are left out.
    pub removed: BTreeSet<String>,
    pub packages: String,
    pub aur: String,
    pub package_folder: String,
    pub flatpaks: String,
    /// Empty means "ask during installation".
    pub hostname: String,
    pub timezone: String,
    pub locale: String,
    pub keyboard: String,
    pub encrypt: bool,
    pub autologin: bool,
    pub login_screen: bool,
    pub firewall: bool,
    pub drivers: bool,
    pub gaming: bool,
    pub dark: bool,
    /// New users start with this user's desktop settings.
    pub my_settings: bool,
    pub home_files: String,
    pub system_files: String,
}
impl Default for Recipe {
    fn default() -> Recipe {
        Recipe { name: "nacre".into(), flash: false, offline: false, serial: false, apps: Default::default(), removed: Default::default(), packages: String::new(), aur: String::new(), package_folder: String::new(), flatpaks: String::new(), hostname: String::new(), timezone: String::new(), locale: String::new(), keyboard: String::new(), encrypt: false, autologin: false, login_screen: true, firewall: true, drivers: true, gaming: false, dark: true, my_settings: false, home_files: String::new(), system_files: String::new() }
    }
}

/// `~/…` as a full path.
pub fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    match (p.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => Path::new(&home).join(rest),
        _ => PathBuf::from(p),
    }
}
/// How many files a folder holds (links count, but are not followed), up to a limit.
pub fn count_files(dir: &Path, limit: usize) -> usize {
    let mut n = 0;
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => todo.push(e.path()),
                Ok(_) => n += 1,
                Err(_) => {}
            }
            if n >= limit {
                return n;
            }
        }
    }
    n
}
pub fn package_files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".pkg.tar.") && !n.ends_with(".sig")).collect();
    v.sort();
    v
}
/// Copy a folder as it is: links stay links, other kinds of files are left out.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst, kind) = (e.path(), to.join(e.file_name()), e.file_type()?);
        if kind.is_dir() {
            copy_tree(&src, &dst)?;
        } else if kind.is_symlink() {
            let _ = std::fs::remove_file(&dst);
            std::os::unix::fs::symlink(std::fs::read_link(&src)?, &dst)?;
        } else if kind.is_file() {
            std::fs::copy(&src, &dst)?;
        }
    }
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())
}

impl Recipe {
    pub fn load(path: &Path) -> Recipe {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self).unwrap_or_default())
    }
    /// Every package added to what Nacre comes with, from the repositories.
    pub fn extra_packages(&self) -> Vec<String> {
        let mut v: Vec<String> = self.apps.iter().filter(|a| OPTIONAL.iter().any(|o| o.0 == a.as_str())).cloned().collect();
        v.extend(self.packages.split_whitespace().map(String::from));
        let mut seen = BTreeSet::new();
        v.retain(|p| seen.insert(p.clone()));
        v
    }
    /// The package list installs start from.
    pub fn target_list(&self) -> Vec<String> {
        package_list(DEFAULT_PACKAGES).into_iter().filter(|p| !self.removed.contains(p) || !INCLUDED.iter().any(|i| i.0 == p)).collect()
    }
    /// The first thing that is wrong, if anything.
    pub fn validate(&self) -> Result<(), String> {
        if !crate::valid_name(&self.name) {
            return Err("The image name uses lowercase letters, digits and hyphens".into());
        }
        for (what, list) in [("package", &self.packages), ("AUR package", &self.aur)] {
            if let Some(bad) = list.split_whitespace().find(|p| !valid_package(p)) {
                return Err(format!("\"{bad}\" is not a {what} name"));
            }
        }
        if let Some(bad) = self.flatpaks.split_whitespace().find(|p| !valid_flatpak(p)) {
            return Err(format!("\"{bad}\" is not a Flatpak app ID (like org.gimp.GIMP)"));
        }
        if !self.hostname.is_empty() {
            valid_hostname(&self.hostname).map_err(String::from)?;
        }
        if !self.timezone.is_empty() {
            valid_timezone(&self.timezone).map_err(String::from)?;
        }
        if !self.locale.is_empty() {
            valid_locale(&self.locale).map_err(String::from)?;
        }
        if !self.keyboard.is_empty() && !valid_layout(&self.keyboard) {
            return Err("Unknown keyboard layout".into());
        }
        if !self.package_folder.trim().is_empty() {
            let d = expand(&self.package_folder);
            if package_files(&d).is_empty() {
                return Err(format!("No package files (*.pkg.tar.zst) in {}", d.display()));
            }
        }
        for (what, f) in [("new users' files", &self.home_files), ("system files", &self.system_files)] {
            if !f.trim().is_empty() {
                let d = expand(f);
                if !d.is_dir() {
                    return Err(format!("The folder for {what} does not exist: {}", d.display()));
                }
                if d == Path::new("/") || std::env::var("HOME").is_ok_and(|h| d == Path::new(&h)) {
                    return Err(format!("Choose a folder for {what}, not your whole home or system"));
                }
                if count_files(&d, 20_001) > 20_000 {
                    return Err(format!("The folder for {what} holds more than 20000 files"));
                }
            }
        }
        Ok(())
    }
    pub fn preset(&self) -> Preset {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        Preset { hostname: some(&self.hostname), timezone: some(&self.timezone), locale: some(&self.locale), keyboard: some(&self.keyboard), encrypt: Some(self.encrypt), autologin: Some(self.autologin), login_screen: Some(self.login_screen), firewall: Some(self.firewall), drivers: Some(self.drivers), gaming: Some(self.gaming), dark: Some(self.dark), extra_packages: self.extra_packages(), flatpaks: self.flatpaks.split_whitespace().map(String::from).collect(), offline_config: None, preset_dir: None }
    }
    /// Write the folder the build script reads. `settings` is the desktop settings file of the person building.
    pub fn stage(&self, dir: &Path, settings: &Path) -> Result<(), String> {
        let fail = |what: &str, e: std::io::Error| format!("{what}: {e}");
        if dir.exists() {
            std::fs::remove_dir_all(dir).map_err(|e| fail("clear the recipe folder", e))?;
        }
        std::fs::create_dir_all(dir).map_err(|e| fail("make the recipe folder", e))?;
        std::fs::write(dir.join("preset.json"), serde_json::to_string_pretty(&self.preset()).map_err(|e| e.to_string())?).map_err(|e| fail("write the defaults", e))?;
        std::fs::write(dir.join("packages-target.txt"), self.target_list().join("\n") + "\n").map_err(|e| fail("write the package list", e))?;
        for (from, to) in [(&self.home_files, "skel"), (&self.system_files, "root")] {
            if !from.trim().is_empty() {
                copy_tree(&expand(from), &dir.join(to)).map_err(|e| fail(&format!("copy {from}"), e))?;
            }
        }
        if self.my_settings {
            let at = dir.join("skel/.config/glass-desktop");
            if let Some(config) = settings.parent() {
                keep_sounds(config, &at).map_err(|e| fail("keep the sound packs", e))?;
            }
            if settings.is_file() {
                std::fs::create_dir_all(&at).map_err(|e| fail("keep the settings", e))?;
                std::fs::copy(settings, at.join("settings.json")).map_err(|e| fail("keep the settings", e))?;
            }
        }
        Ok(())
    }
}

/// The sound choices, your own packs and any loose replacement sounds, as new users should have them: only plain
/// files with the names Nacre uses.
fn keep_sounds(config: &Path, to: &Path) -> std::io::Result<()> {
    use glass_ui::sound::ALL;
    use glass_ui::soundpack;
    let plain = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    let copy = |from: PathBuf, to: PathBuf| -> std::io::Result<()> {
        if plain(&from) {
            std::fs::create_dir_all(to.parent().expect("inside the folder"))?;
            std::fs::copy(from, to)?;
        }
        Ok(())
    };
    copy(config.join("sounds.json"), to.join("sounds.json"))?;
    let names: Vec<String> = ALL.iter().map(|a| format!("{}.wav", a.1)).collect();
    for name in &names {
        copy(config.join("sounds").join(name), to.join("sounds").join(name))?;
    }
    for pack in soundpack::list(config) {
        let (from, into) = (soundpack::dir(config, &pack), soundpack::dir(to, &pack));
        // an empty pack is a pack too
        std::fs::create_dir_all(&into)?;
        for name in names.iter().map(String::as_str).chain(["designs.json"]) {
            copy(from.join(name), into.join(name))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn apps_are_added_and_left_out() {
        let mut r = Recipe::default();
        assert!(r.validate().is_ok() && r.target_list().iter().any(|p| p == "firefox"));
        r.removed.insert("firefox".into());
        // only the included apps can be left out, never the system
        r.removed.insert("base".into());
        r.apps.insert("gimp".into());
        r.apps.insert("not-in-the-catalogue".into());
        r.packages = "htop gimp  htop".into();
        let list = r.target_list();
        assert!(!list.iter().any(|p| p == "firefox") && list.iter().any(|p| p == "base"));
        assert_eq!(r.extra_packages(), ["gimp", "htop"]);
        assert!(OPTIONAL.iter().all(|o| valid_package(o.0)) && INCLUDED.iter().all(|i| package_list(DEFAULT_PACKAGES).iter().any(|p| p == i.0)));
        r.packages = "a;rm".into();
        assert!(r.validate().unwrap_err().contains("a;rm"));
        r.packages.clear();
        r.flatpaks = "gimp".into();
        assert!(r.validate().unwrap_err().contains("Flatpak"));
        r.flatpaks = "org.gimp.GIMP".into();
        r.home_files = "/definitely/not/here".into();
        assert!(r.validate().unwrap_err().contains("does not exist"));
        r.home_files = "/".into();
        assert!(r.validate().unwrap_err().contains("whole"));
    }
    #[test]
    fn the_recipe_folder_holds_defaults_files_and_settings() {
        let base = std::env::temp_dir().join(format!("nacre-recipe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let files = base.join("mine");
        std::fs::create_dir_all(files.join(".config/app")).unwrap();
        std::fs::write(files.join(".config/app/conf"), "x=1").unwrap();
        std::os::unix::fs::symlink("/etc/hostname", files.join("link")).unwrap();
        std::fs::write(base.join("settings.json"), "{}").unwrap();
        // the person's sound choices and packs go with the settings
        std::fs::write(base.join("sounds.json"), "{\"pack\":\"Mine\"}").unwrap();
        let pack = glass_ui::soundpack::dir(&base, "Mine");
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::write(pack.join("tap.wav"), glass_ui::soundpack::Synth::default().render()).unwrap();
        std::fs::write(pack.join("private.txt"), "not a sound").unwrap();
        std::os::unix::fs::symlink("/etc/hostname", pack.join("key.wav")).unwrap();
        let r = Recipe { home_files: files.to_string_lossy().into(), my_settings: true, timezone: "Asia/Tokyo".into(), encrypt: true, apps: ["krita".to_string()].into(), ..Default::default() };
        r.save(&base.join("recipe.json")).unwrap();
        assert_eq!(Recipe::load(&base.join("recipe.json")), r);
        assert_eq!(Recipe::load(&base.join("nothing")), Recipe::default());
        let out = base.join("staged");
        r.stage(&out, &base.join("settings.json")).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("skel/.config/app/conf")).unwrap(), "x=1");
        assert!(std::fs::symlink_metadata(out.join("skel/link")).unwrap().file_type().is_symlink(), "a link is not followed");
        assert!(out.join("skel/.config/glass-desktop/settings.json").exists() && !out.join("root").exists());
        let kept = out.join("skel/.config/glass-desktop");
        assert!(kept.join("sounds.json").is_file() && kept.join("sound-packs/Mine/tap.wav").is_file());
        assert!(!kept.join("sound-packs/Mine/private.txt").exists() && std::fs::symlink_metadata(kept.join("sound-packs/Mine/key.wav")).is_err());
        // the installer reads it back
        let p = Preset::load(&out.join("preset.json"));
        assert_eq!((p.timezone.as_deref(), p.encrypt, p.extra_packages, p.hostname), (Some("Asia/Tokyo"), Some(true), vec!["krita".to_string()], None));
        assert!(std::fs::read_to_string(out.join("packages-target.txt")).unwrap().starts_with("base\n"));
        std::fs::remove_dir_all(base).unwrap();
    }
}
