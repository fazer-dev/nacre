//! The installed system, reached from the start-up image: find it, unlock it, mount it, change it.
use crate::app::{Answer, Job};
use glass_installer::{disks, sddm_conf};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const MAPPED: &str = "nacre-root";

/// A word from the kernel command line: `value("root=…")`.
pub fn cmdline_value<'a>(cmdline: &'a str, key: &str) -> Option<&'a str> {
    cmdline.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
}
/// `UUID=…`, `PARTUUID=…`, `LABEL=…` or a path, as a device path.
pub fn device_of(spec: &str) -> Option<PathBuf> {
    for (tag, dir) in [("UUID=", "by-uuid"), ("PARTUUID=", "by-partuuid"), ("LABEL=", "by-label")] {
        if let Some(v) = spec.strip_prefix(tag) {
            let v = v.trim_matches('"');
            return (!v.contains('/')).then(|| PathBuf::from(format!("/dev/disk/{dir}/{v}")));
        }
    }
    spec.starts_with("/dev/").then(|| PathBuf::from(spec))
}
/// Accounts a person signs in with, and root last.
pub fn accounts(passwd: &str) -> Vec<String> {
    let mut v: Vec<String> = passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            let uid: u32 = f.get(2)?.parse().ok()?;
            ((1000..60000).contains(&uid) && glass_installer::valid_username(f[0]).is_ok()).then(|| f[0].to_string())
        })
        .collect();
    v.push("root".into());
    v
}
/// Is this folder an installed Nacre (and not the system we run from)?
pub fn is_nacre(root: &Path) -> bool {
    root != Path::new("/") && root.join("etc/os-release").exists() && (root.join("usr/bin/glass-installer").exists() || root.join("usr/local/bin/glass-installer").exists())
}
fn empty(dir: &Path) -> Result<(), String> {
    // never through a link: a folder that is one is left alone
    if std::fs::symlink_metadata(dir).map(|m| !m.is_dir()).unwrap_or(true) {
        return Ok(());
    }
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
        let p = e.path();
        let kind = e.file_type().map_err(|e| e.to_string())?;
        let r = if kind.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
        r.map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(())
}
/// Remove people, their passwords and their files; keep the system. `chroot` runs a command inside it.
pub fn erase_at(root: &Path, chroot: &mut dyn FnMut(&[&str]) -> Result<(), String>) -> Result<(), String> {
    if !is_nacre(root) {
        return Err("This does not look like a Nacre installation".into());
    }
    let passwd = std::fs::read_to_string(root.join("etc/passwd")).map_err(|e| format!("passwd: {e}"))?;
    for user in accounts(&passwd).iter().filter(|u| *u != "root") {
        chroot(&["userdel", "-f", "-r", user])?;
    }
    for dir in ["home", "root", "etc/NetworkManager/system-connections", "var/lib/bluetooth", "var/lib/iwd", "var/log/journal", "var/lib/AccountsService/users", "var/spool/mail", "var/spool/cups", "tmp", "var/tmp"] {
        empty(&root.join(dir))?;
    }
    let _ = chroot(&["passwd", "-l", "root"]);
    let _ = std::fs::remove_file(root.join("etc/cups/printers.conf"));
    // nobody is signed in by themselves any more
    let conf = root.join("etc/sddm.conf.d");
    std::fs::create_dir_all(&conf).map_err(|e| e.to_string())?;
    std::fs::write(conf.join("10-glass.conf"), sddm_conf("", false)).map_err(|e| e.to_string())?;
    let flag = root.join("var/lib/nacre");
    std::fs::create_dir_all(&flag).map_err(|e| e.to_string())?;
    std::fs::write(flag.join("first-boot"), "\n").map_err(|e| e.to_string())?;
    chroot(&["systemctl", "enable", "nacre-setup"])
}

fn call(prog: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
    let mut child = Command::new(prog).args(args).stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{prog}: {e}"))?;
    if let (Some(data), Some(mut si)) = (input, child.stdin.take()) {
        let _ = si.write_all(data.as_bytes());
    }
    let o = child.wait_with_output().map_err(|e| format!("{prog}: {e}"))?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).into_owned()) } else { Err(format!("{prog}: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("failed"))) }
}

enum Place {
    Plain(PathBuf),
    Locked(PathBuf),
}

pub struct System {
    cmdline: String,
    pub mount: PathBuf,
    place: Option<Place>,
    mounted: Vec<PathBuf>,
}
impl System {
    pub fn new(cmdline: String) -> System {
        System { cmdline, mount: PathBuf::from("/nacre-root"), place: None, mounted: vec![] }
    }
    /// The installed system's partition: what the start-up options name, else whatever disk holds one.
    fn find(&mut self) -> Result<bool, String> {
        self.close();
        if let Some(spec) = cmdline_value(&self.cmdline, "cryptdevice").and_then(|v| v.split(':').next()) {
            if let Some(d) = device_of(spec).filter(|d| d.exists()) {
                self.place = Some(Place::Locked(d));
            }
        } else if let Some(d) = cmdline_value(&self.cmdline, "root").and_then(device_of).filter(|d| d.exists()) {
            self.place = Some(Place::Plain(d));
        }
        if self.place.is_none() {
            let parts: Vec<_> = disks::list().into_iter().flat_map(|d| d.parts).collect();
            for p in parts.iter().filter(|p| ["ext4", "btrfs", "xfs"].contains(&p.fs.as_str())) {
                if self.mount_root(Path::new(&p.path)).is_ok() {
                    let ours = is_nacre(&self.mount);
                    self.unmount();
                    if ours {
                        self.place = Some(Place::Plain(PathBuf::from(&p.path)));
                        break;
                    }
                }
            }
            if self.place.is_none() {
                self.place = parts.iter().find(|p| p.fs == "crypto_LUKS").map(|p| Place::Locked(PathBuf::from(&p.path)));
            }
        }
        match &self.place {
            Some(Place::Locked(_)) => Ok(!Path::new("/dev/mapper").join(MAPPED).exists()),
            Some(Place::Plain(_)) => Ok(false),
            None => Err("No Nacre installation was found on the disks".into()),
        }
    }
    fn device(&self) -> Result<PathBuf, String> {
        match &self.place {
            Some(Place::Plain(d)) => Ok(d.clone()),
            Some(Place::Locked(_)) => Ok(Path::new("/dev/mapper").join(MAPPED)),
            None => Err("No Nacre installation was found".into()),
        }
    }
    fn unlock(&mut self, passphrase: &str) -> Result<(), String> {
        let Some(Place::Locked(d)) = &self.place else { return Ok(()) };
        let d = d.to_string_lossy().into_owned();
        call("cryptsetup", &["open", "--key-file=-", &d, MAPPED], Some(passphrase)).map(|_| ()).map_err(|e| if e.contains("No key available") { "That passphrase does not open the disk".into() } else { e })
    }
    fn mount_root(&mut self, dev: &Path) -> Result<(), String> {
        std::fs::create_dir_all(&self.mount).map_err(|e| e.to_string())?;
        let m = self.mount.to_string_lossy().into_owned();
        call("mount", &[&dev.to_string_lossy(), &m], None)?;
        self.mounted.push(self.mount.clone());
        Ok(())
    }
    /// Mount the system with what belongs to it (a separate home or boot) and what programs inside it need.
    pub fn open(&mut self) -> Result<PathBuf, String> {
        if !self.mounted.is_empty() {
            return Ok(self.mount.clone());
        }
        let dev = self.device()?;
        self.mount_root(&dev)?;
        if !self.mount.join("etc/os-release").exists() {
            self.unmount();
            return Err("That partition does not hold an installed system".into());
        }
        let fstab = std::fs::read_to_string(self.mount.join("etc/fstab")).unwrap_or_default();
        for line in fstab.lines().filter(|l| !l.trim_start().starts_with('#')) {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() > 1 && ["/home", "/boot", "/efi", "/var"].contains(&f[1]) {
                if let Some(d) = device_of(f[0]).filter(|d| d.exists()) {
                    let at = self.mount.join(&f[1][1..]);
                    if call("mount", &[&d.to_string_lossy(), &at.to_string_lossy()], None).is_ok() {
                        self.mounted.push(at);
                    } else if f[1] == "/home" {
                        self.unmount();
                        return Err("The separate home partition could not be mounted".into());
                    }
                }
            }
        }
        for (from, to) in [("/proc", "proc"), ("/sys", "sys"), ("/dev", "dev"), ("/run", "run")] {
            let at = self.mount.join(to);
            if call("mount", &["--rbind", from, &at.to_string_lossy()], None).is_ok() {
                let _ = call("mount", &["--make-rslave", &at.to_string_lossy()], None);
                self.mounted.push(at);
            }
        }
        Ok(self.mount.clone())
    }
    pub fn unmount(&mut self) {
        let _ = call("sync", &[], None);
        while let Some(m) = self.mounted.pop() {
            let m = m.to_string_lossy().into_owned();
            if call("umount", &["-R", &m], None).is_err() {
                let _ = call("umount", &["-l", &m], None);
            }
        }
    }
    /// Leave the disks as the normal start expects them.
    pub fn close(&mut self) {
        self.unmount();
        if matches!(self.place, Some(Place::Locked(_))) && Path::new("/dev/mapper").join(MAPPED).exists() {
            let _ = call("cryptsetup", &["close", MAPPED], None);
        }
    }
    fn chroot(&self, args: &[&str], input: Option<&str>) -> Result<(), String> {
        let m = self.mount.to_string_lossy().into_owned();
        let mut a = vec![m.as_str()];
        a.extend_from_slice(args);
        call("chroot", &a, input).map(|_| ())
    }
    pub fn run(&mut self, job: Job) -> Result<Answer, String> {
        match job {
            Job::Find => self.find().map(|locked| Answer::Found { locked }),
            Job::Unlock(p) => self.unlock(&p).map(|_| Answer::Unlocked),
            Job::Users => {
                let root = self.open()?;
                let passwd = std::fs::read_to_string(root.join("etc/passwd")).map_err(|e| format!("passwd: {e}"));
                self.unmount();
                Ok(Answer::Users(accounts(&passwd?)))
            }
            Job::SetPassword { user, password } => {
                self.open()?;
                let r = self.chroot(&["chpasswd"], Some(&format!("{user}:{password}\n")));
                self.unmount();
                r.map(|_| Answer::PasswordSet)
            }
            Job::Erase => {
                let root = self.open()?;
                let r = erase_at(&root, &mut |args| self.chroot(args, None));
                self.unmount();
                r.map(|_| Answer::Erased)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_start_options_name_the_system() {
        let c = "BOOT_IMAGE=/vmlinuz root=UUID=1234-ab rw cryptdevice=UUID=9f:nacre-root quiet";
        assert_eq!(cmdline_value(c, "root"), Some("UUID=1234-ab"));
        assert_eq!(cmdline_value(c, "cryptdevice").and_then(|v| v.split(':').next()).and_then(device_of), Some("/dev/disk/by-uuid/9f".into()));
        assert_eq!(device_of("PARTUUID=aa"), Some("/dev/disk/by-partuuid/aa".into()));
        assert_eq!(device_of("/dev/vda2"), Some("/dev/vda2".into()));
        assert!(device_of("UUID=../../etc").is_none() && device_of("none").is_none());
        assert_eq!(accounts("root:x:0:0::/root:/bin/bash\nbin:x:1:1::/:/usr/bin/nologin\nada:x:1000:1000::/home/ada:/bin/bash\nnobody:x:65534:65534::/:/bin/false\n"), ["ada", "root"]);
    }
    #[test]
    fn erasing_removes_people_and_keeps_the_system() {
        let root = std::env::temp_dir().join(format!("nacre-erase-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let outside = root.with_extension("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep"), "x").unwrap();
        for (p, text) in [("etc/os-release", "ID=arch\n"), ("etc/passwd", "root:x:0:0::/root:/bin/bash\nada:x:1000:1000::/home/ada:/bin/bash\n"), ("home/ada/diary", "secret"), ("root/.bash_history", "x"), ("etc/NetworkManager/system-connections/wifi", "psk"), ("usr/share/app", "app"), ("etc/sddm.conf.d/10-glass.conf", "[Autologin]\nUser=ada\n")] {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        // a link inside a home must not lead the erasing outside
        std::os::unix::fs::symlink(&outside, root.join("home/ada/way-out")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("var-tmp-link")).unwrap();
        std::fs::create_dir_all(root.join("var")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("var/tmp")).unwrap();
        let mut ran = vec![];
        let mut chroot = |a: &[&str]| {
            ran.push(a.join(" "));
            Ok(())
        };
        assert!(erase_at(&root, &mut chroot).is_err(), "not without Nacre in it");
        std::fs::create_dir_all(root.join("usr/bin")).unwrap();
        std::fs::write(root.join("usr/bin/glass-installer"), "").unwrap();
        erase_at(&root, &mut chroot).unwrap();
        assert!(erase_at(Path::new("/"), &mut chroot).is_err());
        assert_eq!(ran, ["userdel -f -r ada", "passwd -l root", "systemctl enable nacre-setup"]);
        assert!(!root.join("home/ada").exists() && !root.join("root/.bash_history").exists() && !root.join("etc/NetworkManager/system-connections/wifi").exists());
        assert!(root.join("usr/share/app").exists() && root.join("var/lib/nacre/first-boot").exists() && outside.join("keep").exists());
        assert!(!std::fs::read_to_string(root.join("etc/sddm.conf.d/10-glass.conf")).unwrap().contains("Autologin"));
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }
}
