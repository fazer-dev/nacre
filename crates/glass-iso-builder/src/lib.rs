//! The engine of the Glass ISO Builder: what is needed, whether it is there, the exact command that builds the image, and
//! how to turn the build tool's output into a progress value. The GUI (main.rs) is a thin layer over this.
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub struct Opts {
    /// Directory containing `build-iso.sh` (tools/iso).
    pub tools_dir: PathBuf,
    /// Folder with the built Glass programs (glass-session, glass-shell, glass-files, glass-installer).
    pub src_dir: PathBuf,
    pub out_dir: PathBuf,
    pub name: String,
    pub extra_packages: String,
    pub serial: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Auth {
    /// Already running as root.
    Root,
    /// Password typed into the app, fed to `sudo -S` (never stored or logged).
    Password,
    /// The system's graphical authentication dialog.
    Pkexec,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub label: String,
    pub ok: bool,
    /// What to do when it is not ok.
    pub hint: String,
}

pub const PROGRAMS: [&str; 4] = ["glass-session", "glass-shell", "glass-files", "glass-installer"];
pub const MIN_FREE_GB: u64 = 7;

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 31 && n.chars().next().map(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).unwrap_or(false) && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}
pub fn valid_packages(p: &str) -> bool {
    p.split_whitespace().all(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "@._+-".contains(c)))
}

/// Where `build-iso.sh` lives: $GLASS_ISO_TOOLS, `tools/iso` above the executable (a source checkout), or an installed copy.
pub fn find_tools() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = vec![];
    if let Ok(d) = std::env::var("GLASS_ISO_TOOLS") {
        c.push(PathBuf::from(d));
    }
    if let Ok(exe) = std::env::current_exe() {
        for up in 1..=4 {
            if let Some(a) = exe.ancestors().nth(up) {
                c.push(a.join("tools/iso"));
                c.push(a.join("share/glass-desktop/iso"));
            }
        }
    }
    c.into_iter().find(|d| d.join("build-iso.sh").is_file())
}
/// Folder with the Glass programs: next to this executable, or target/release of a checkout.
pub fn find_programs() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let here = exe.parent()?.to_path_buf();
    [here.clone(), here.join("../../target/release"), PathBuf::from("/usr/local/bin")].into_iter().find(|d| PROGRAMS.iter().all(|p| d.join(p).is_file()))
}

pub fn which(prog: &str) -> bool {
    std::env::var("PATH").unwrap_or_default().split(':').any(|d| !d.is_empty() && Path::new(d).join(prog).is_file())
}
/// Free space (GB) of the file system holding `dir` (walks up to an existing parent).
pub fn free_gb(dir: &Path) -> Option<u64> {
    let mut d = dir.to_path_buf();
    while !d.exists() {
        d = d.parent()?.to_path_buf();
    }
    let o = Command::new("df").args(["-P", "-B1"]).arg(&d).output().ok()?;
    let t = String::from_utf8_lossy(&o.stdout);
    let avail: u64 = t.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
    Some(avail / (1024 * 1024 * 1024))
}

pub fn preflight(o: &Opts, auth: Auth) -> Vec<Check> {
    let mut v = vec![];
    let tools = o.tools_dir.join("build-iso.sh").is_file();
    v.push(Check { label: "Build script found".into(), ok: tools, hint: "The tools/iso folder is missing. Run the builder from a Glass source checkout.".into() });
    let missing: Vec<&str> = PROGRAMS.iter().copied().filter(|p| !o.src_dir.join(p).is_file()).collect();
    v.push(Check { label: "Glass programs built".into(), ok: missing.is_empty(), hint: format!("Missing in {}: {}. Run: cargo build --release", o.src_dir.display(), missing.join(", ")) });
    let arch = Path::new("/etc/arch-release").exists() || which("pacman");
    v.push(Check { label: "Arch Linux host (pacman)".into(), ok: arch, hint: "The ISO is built from Arch packages: use an Arch Linux machine or container.".into() });
    v.push(Check { label: "archiso installed (mkarchiso)".into(), ok: which("mkarchiso"), hint: "Install it with: sudo pacman -S archiso".into() });
    v.push(Check { label: "squashfs and ISO tools".into(), ok: which("mksquashfs") && which("xorriso"), hint: "Install them with: sudo pacman -S squashfs-tools libisoburn dosfstools mtools".into() });
    let auth_ok = match auth {
        Auth::Root => true,
        Auth::Password => which("sudo"),
        Auth::Pkexec => which("pkexec"),
    };
    v.push(Check { label: "Administrator access available".into(), ok: auth_ok, hint: "sudo (or pkexec for the system dialog) is needed for the image build step.".into() });
    let free = free_gb(&o.out_dir);
    v.push(Check { label: format!("Disk space (needs {MIN_FREE_GB} GB, have {} GB)", free.map(|g| g.to_string()).unwrap_or("?".into())), ok: free.map(|g| g >= MIN_FREE_GB).unwrap_or(false), hint: "Choose an output folder on a disk with more free space.".into() });
    v.push(Check { label: "ISO name and packages valid".into(), ok: valid_name(&o.name) && valid_packages(&o.extra_packages), hint: "The name uses lowercase letters, digits and hyphens; packages are plain package names.".into() });
    v
}
pub fn all_ok(c: &[Check]) -> bool {
    c.iter().all(|x| x.ok)
}

/// The program, its arguments and (for sudo) the secret stdin that start the build.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub prog: String,
    pub args: Vec<String>,
    pub stdin: Option<String>,
}
pub fn build_launch(o: &Opts, auth: Auth, password: &str, uid: u32, gid: u32) -> Launch {
    let script = o.tools_dir.join("build-iso.sh").to_string_lossy().to_string();
    let mut script_args = vec![script, "--src".into(), o.src_dir.to_string_lossy().into(), "--out".into(), o.out_dir.to_string_lossy().into(), "--name".into(), o.name.clone(), "--owner".into(), format!("{uid}:{gid}")];
    if !o.extra_packages.trim().is_empty() {
        script_args.push("--extra-packages".into());
        script_args.push(o.extra_packages.trim().to_string());
    }
    if o.serial {
        script_args.push("--serial".into());
    }
    match auth {
        Auth::Root => Launch { prog: "bash".into(), args: script_args, stdin: None },
        Auth::Password => {
            let mut a = vec!["-S".into(), "-p".into(), "".into(), "--".into(), "bash".into()];
            a.extend(script_args);
            Launch { prog: "sudo".into(), args: a, stdin: Some(format!("{password}\n")) }
        }
        Auth::Pkexec => {
            let mut a = vec!["bash".into()];
            a.extend(script_args);
            Launch { prog: "pkexec".into(), args: a, stdin: None }
        }
    }
}
/// The command shown to the user (no secrets).
pub fn describe(l: &Launch) -> String {
    format!("{} {}", l.prog, l.args.join(" "))
}
pub fn iso_path(o: &Opts) -> Option<PathBuf> {
    let mut isos: Vec<PathBuf> = std::fs::read_dir(&o.out_dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().map(|e| e == "iso").unwrap_or(false) && p.file_name().map(|n| n.to_string_lossy().starts_with(&o.name)).unwrap_or(false)).collect();
    isos.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    isos.pop()
}

// ---------------------------------------------------------------------------------------------------------------- progress
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// 0..1
    pub value: f32,
    pub phase: String,
    packages: u32,
    pub finished: bool,
}
/// Expected number of packages in the image (for the install phase).
const EXPECTED_PACKAGES: f32 = 330.0;

impl Progress {
    /// Feed one output line.
    pub fn line(&mut self, l: &str) {
        let l = l.trim();
        let set = |p: &mut Progress, v: f32, phase: &str| {
            if v > p.value {
                p.value = v;
            }
            p.phase = phase.to_string();
        };
        if l.contains("building the ISO") {
            set(self, 0.02, "Preparing the image");
        } else if l.starts_with("Packages (") || l.contains("Retrieving packages") || l.contains("downloading ") {
            set(self, 0.08, "Downloading packages");
        } else if l.contains("Installing packages to") || l.contains("Installing packages") {
            set(self, 0.12, "Installing the system");
        } else if let Some(rest) = l.strip_prefix("installing ") {
            let _ = rest;
            self.packages += 1;
            let v = 0.12 + 0.55 * (self.packages as f32 / EXPECTED_PACKAGES).min(1.0);
            set(self, v, "Installing the system");
        } else if l.contains("Creating SquashFS") || l.contains("Creating EROFS") {
            set(self, 0.74, "Compressing the system (this is the slow part)");
        } else if l.contains("Creating FAT image") || l.contains("GRUB set up") || l.contains("Setting up GRUB") || l.contains("syslinux") && l.contains("BIOS") {
            set(self, 0.9, "Making it bootable (BIOS and UEFI)");
        } else if l.contains("Creating ISO image") {
            set(self, 0.94, "Writing the ISO file");
        } else if l.contains("Image creation") || l.contains("Done! Created") || l.contains("Image file") {
            set(self, 0.98, "Finishing");
        }
    }
    pub fn done(&mut self) {
        self.value = 1.0;
        self.finished = true;
        self.phase = "Done".into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> Opts {
        Opts { tools_dir: "/repo/tools/iso".into(), src_dir: "/repo/target/release".into(), out_dir: "/tmp/out".into(), name: "glass-os".into(), extra_packages: "".into(), serial: false }
    }

    #[test]
    fn names_and_packages_are_validated() {
        assert!(valid_name("glass-os") && valid_name("g1") && valid_name("0day"));
        for bad in ["", "-x", "Glass", "has space", "a_b", &"x".repeat(32), "../etc"] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert!(valid_packages("") && valid_packages("firefox gimp lib32-mesa") && valid_packages("a@b c.d e+f"));
        for bad in ["fire fox;rm", "$(x)", "a|b", "Name", "a/b"] {
            assert!(!valid_packages(bad), "{bad}");
        }
    }

    #[test]
    fn launch_commands_are_exact_and_keep_the_password_out_of_the_text() {
        let mut o = opts();
        o.serial = true;
        o.extra_packages = " firefox  gimp ".into();
        let l = build_launch(&o, Auth::Password, "hunter2", 1000, 1001);
        assert_eq!(l.prog, "sudo");
        assert_eq!(&l.args[..5], ["-S", "-p", "", "--", "bash"]);
        assert!(l.args.contains(&"/repo/tools/iso/build-iso.sh".to_string()));
        assert!(l.args.windows(2).any(|w| w == ["--owner", "1000:1001"]));
        assert!(l.args.windows(2).any(|w| w == ["--extra-packages", "firefox  gimp"]));
        assert!(l.args.contains(&"--serial".to_string()));
        assert_eq!(l.stdin.as_deref(), Some("hunter2\n"));
        assert!(!describe(&l).contains("hunter2"), "the shown command must not contain the password");
        let p = build_launch(&opts(), Auth::Pkexec, "ignored", 1, 1);
        assert_eq!((p.prog.as_str(), p.args[0].as_str(), p.stdin), ("pkexec", "bash", None));
        assert!(!p.args.contains(&"--serial".to_string()) && !p.args.contains(&"--extra-packages".to_string()));
        let r = build_launch(&opts(), Auth::Root, "", 0, 0);
        assert_eq!((r.prog.as_str(), r.stdin), ("bash", None));
    }

    #[test]
    fn preflight_reports_what_is_missing_and_how_to_fix_it() {
        let mut o = opts();
        o.tools_dir = "/definitely/not/here".into();
        o.src_dir = "/definitely/not/here/either".into();
        let c = preflight(&o, Auth::Root);
        let tools = c.iter().find(|x| x.label.starts_with("Build script")).unwrap();
        assert!(!tools.ok && tools.hint.contains("tools/iso"));
        let progs = c.iter().find(|x| x.label.starts_with("Glass programs")).unwrap();
        assert!(!progs.ok && progs.hint.contains("cargo build --release") && progs.hint.contains("glass-installer"));
        assert!(!all_ok(&c));
        let bad = Opts { name: "Bad Name".into(), ..opts() };
        assert!(!preflight(&bad, Auth::Root).iter().find(|x| x.label.starts_with("ISO name")).unwrap().ok);
        assert!(preflight(&opts(), Auth::Root).iter().find(|x| x.label.starts_with("Administrator")).unwrap().ok);
    }

    #[test]
    fn progress_follows_the_build_output_and_never_goes_backwards() {
        let mut p = Progress::default();
        let mut last = 0.0;
        let log = ["building the ISO into /x", ":: Retrieving packages...", "downloading linux-6.1.pkg.tar.zst", "[mkarchiso] INFO: Installing packages to '/x/airootfs/'...", "installing filesystem...", "installing glibc...", "installing mesa...", "[mkarchiso] INFO: Creating SquashFS image, this may take some time...", "[mkarchiso] INFO: Creating FAT image of size: 23 MiB...", "[mkarchiso] INFO: Creating ISO image...", "[mkarchiso] INFO: Image creation complete"];
        for l in log {
            p.line(l);
            assert!(p.value >= last, "{l}: {} < {last}", p.value);
            last = p.value;
        }
        assert!(p.value > 0.9 && p.value < 1.0 && !p.finished);
        p.line("installing late-package..."); // an out-of-order line cannot move the bar back
        assert!(p.value >= last);
        p.done();
        assert_eq!((p.value, p.finished, p.phase.as_str()), (1.0, true, "Done"));
        let mut q = Progress::default();
        for _ in 0..1000 {
            q.line("installing x...");
        }
        assert!(q.value <= 0.68, "package installs cannot exceed their share: {}", q.value);
        let mut z = Progress::default();
        z.line("");
        z.line("random noise");
        assert_eq!(z.value, 0.0);
    }

    #[test]
    fn free_space_is_reported_for_an_existing_or_future_folder() {
        assert!(free_gb(Path::new("/tmp")).is_some());
        assert!(free_gb(Path::new("/tmp/does/not/exist/yet")).is_some(), "walks up to an existing parent");
    }
}
