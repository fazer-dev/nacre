//! The installation engine of the Glass OS installer: validation, disk discovery and safety rules, the exact list of
//! operations that turn a blank disk into an installed system (`plan`), and a runner that executes them.
//!
//! The plan is data (`Vec<Step>` of `Op`s): it can be printed (`--plan`), unit-tested, and run. Passwords only ever travel
//! as stdin of `chpasswd`; they are never part of a title, a log line or a printed plan.
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Firmware {
    Uefi,
    Bios,
}
impl Firmware {
    pub fn detect() -> Firmware {
        if Path::new("/sys/firmware/efi").exists() { Firmware::Uefi } else { Firmware::Bios }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Whole-disk device to erase and install onto, e.g. /dev/vda or /dev/nvme0n1.
    pub disk: String,
    pub hostname: String,
    pub username: String,
    pub password: String,
    /// e.g. "Europe/Berlin".
    pub timezone: String,
    /// e.g. "en_US.UTF-8".
    pub locale: String,
    /// Log the user in automatically on tty1 (Glass starts right away).
    pub autologin: bool,
    pub firmware: Firmware,
    /// Also use the first serial port as a kernel/login console (set when the live system was started that way: VMs, servers).
    #[serde(default)]
    pub serial_console: bool,
    /// Install SDDM with the Glass theme as the graphical login screen (instead of logging in on the text console).
    #[serde(default = "yes")]
    pub login_screen: bool,
    /// Which graphics drivers the new system gets.
    #[serde(default)]
    pub graphics: Graphics,
    /// Also install Steam, 32-bit graphics libraries and GameMode, and the settings games want.
    #[serde(default)]
    pub gaming: bool,
}

/// The kind of graphics hardware to set up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Graphics {
    /// Whatever is found in this computer.
    #[default]
    Auto,
    /// NVIDIA's driver (GeForce GTX 16 / RTX 20 and newer).
    Nvidia,
    /// Older NVIDIA cards, with the open driver (nouveau).
    Nouveau,
    Amd,
    Intel,
    /// Intel or AMD graphics together with an NVIDIA card (laptops).
    Hybrid,
    /// A virtual machine, or nothing special.
    Basic,
}
impl Graphics {
    pub const ALL: [Graphics; 7] = [Graphics::Auto, Graphics::Nvidia, Graphics::Nouveau, Graphics::Amd, Graphics::Intel, Graphics::Hybrid, Graphics::Basic];
    pub fn label(self) -> &'static str {
        match self {
            Graphics::Auto => "Automatic",
            Graphics::Nvidia => "NVIDIA (GTX 16 / RTX 20 or newer)",
            Graphics::Nouveau => "Older NVIDIA (open driver)",
            Graphics::Amd => "AMD",
            Graphics::Intel => "Intel",
            Graphics::Hybrid => "Intel or AMD with NVIDIA (laptop)",
            Graphics::Basic => "Virtual machine / basic",
        }
    }
    /// What fits these (vendor, device) PCI ids.
    pub fn detect(cards: &[(u16, u16)]) -> Graphics {
        // NVIDIA's open kernel modules start with the Turing generation (device ids from 0x1e00)
        let new_nvidia = cards.iter().any(|c| c.0 == 0x10de && c.1 >= 0x1e00);
        let old_nvidia = cards.iter().any(|c| c.0 == 0x10de && c.1 < 0x1e00);
        let amd = cards.iter().any(|c| c.0 == 0x1002);
        let intel = cards.iter().any(|c| c.0 == 0x8086);
        match (new_nvidia, old_nvidia, amd, intel) {
            (true, _, a, i) if a || i => Graphics::Hybrid,
            (true, ..) => Graphics::Nvidia,
            (false, true, ..) => Graphics::Nouveau,
            (_, _, true, _) => Graphics::Amd,
            (_, _, _, true) => Graphics::Intel,
            _ => Graphics::Basic,
        }
    }
    /// The graphics cards of this computer.
    pub fn cards(sys: &std::path::Path) -> Vec<(u16, u16)> {
        let Ok(dir) = std::fs::read_dir(sys.join("class/drm")) else { return vec![] };
        let hex = |p: PathBuf| std::fs::read_to_string(p).ok().and_then(|s| u16::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok());
        dir.filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().strip_prefix("card").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
            .filter_map(|e| Some((hex(e.path().join("device/vendor"))?, hex(e.path().join("device/device"))?)))
            .collect()
    }
    /// Automatic resolved for the cards present.
    pub fn resolve(self, cards: &[(u16, u16)]) -> Graphics {
        if self == Graphics::Auto { Graphics::detect(cards) } else { self }
    }
    fn nvidia(self) -> bool {
        matches!(self, Graphics::Nvidia | Graphics::Hybrid)
    }
    /// Packages added to the new system.
    pub fn packages(self) -> Vec<&'static str> {
        match self {
            Graphics::Nvidia => vec!["nvidia-open", "nvidia-utils", "nvidia-settings"],
            Graphics::Hybrid => vec!["nvidia-open", "nvidia-utils", "nvidia-settings", "nvidia-prime", "intel-media-driver"],
            Graphics::Intel => vec!["intel-media-driver"],
            _ => vec![],
        }
    }
    /// 32-bit libraries games need.
    pub fn gaming_packages(self) -> Vec<&'static str> {
        let mut v = vec!["steam", "gamemode", "lib32-gamemode", "lib32-mesa", "lib32-vulkan-icd-loader"];
        v.extend(match self {
            Graphics::Nvidia => vec!["lib32-nvidia-utils"],
            Graphics::Hybrid => vec!["lib32-nvidia-utils", "lib32-vulkan-intel", "lib32-vulkan-radeon"],
            Graphics::Amd => vec!["lib32-vulkan-radeon"],
            Graphics::Intel => vec!["lib32-vulkan-intel"],
            Graphics::Nouveau => vec!["lib32-vulkan-nouveau"],
            // every open driver, so Steam never has to guess
            _ => vec!["lib32-vulkan-radeon", "lib32-vulkan-intel", "lib32-vulkan-nouveau"],
        });
        v
    }
}
fn yes() -> bool {
    true
}

/// SDDM's configuration for the Glass login screen.
pub fn sddm_conf(user: &str, autologin: bool) -> String {
    let mut s = String::from("[Theme]\nCurrent=glass\n\n[General]\nHaltCommand=/usr/bin/systemctl poweroff\nRebootCommand=/usr/bin/systemctl reboot\n");
    if autologin {
        s.push_str(&format!("\n[Autologin]\nUser={user}\nSession=glass.desktop\nRelogin=false\n"));
    }
    s
}

// ---------------------------------------------------------------------------------------------------------------- validation
pub fn valid_hostname(h: &str) -> Result<(), &'static str> {
    if h.is_empty() || h.len() > 63 {
        return Err("The computer name must be 1 to 63 characters");
    }
    if h.starts_with('-') || h.ends_with('-') || !h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("Use letters, digits and hyphens only (no leading or trailing hyphen)");
    }
    Ok(())
}
pub fn valid_username(u: &str) -> Result<(), &'static str> {
    const RESERVED: [&str; 8] = ["root", "daemon", "bin", "sys", "nobody", "http", "systemd-network", "dbus"];
    let mut ch = u.chars();
    let first_ok = ch.next().map(|c| c.is_ascii_lowercase() || c == '_').unwrap_or(false);
    if !first_ok || u.len() > 32 || !u.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
        return Err("The user name must start with a lowercase letter and use lowercase letters, digits, _ or -");
    }
    if RESERVED.contains(&u) {
        return Err("That user name is reserved");
    }
    Ok(())
}
pub fn valid_password(p: &str, confirm: &str) -> Result<(), &'static str> {
    if p.len() < 4 {
        return Err("The password must have at least 4 characters");
    }
    if p.contains(['\n', '\r', ':']) {
        return Err("The password cannot contain a colon or a line break");
    }
    if p != confirm {
        return Err("The two passwords do not match");
    }
    Ok(())
}
pub fn valid_timezone(tz: &str) -> Result<(), &'static str> {
    if tz.is_empty() || tz.contains("..") || tz.starts_with('/') || !tz.chars().all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c)) {
        return Err("Unknown time zone");
    }
    Ok(())
}
pub fn valid_locale(l: &str) -> Result<(), &'static str> {
    let ok = l.len() < 40 && l.ends_with(".UTF-8") && l.chars().all(|c| c.is_ascii_alphanumeric() || "._@-".contains(c)) && l.split('.').next().map(|b| b.contains('_') || b == "C").unwrap_or(false);
    if ok { Ok(()) } else { Err("Locale must look like en_US.UTF-8") }
}
impl Config {
    pub fn validate(&self) -> Result<(), String> {
        valid_hostname(&self.hostname).map_err(String::from)?;
        valid_username(&self.username).map_err(String::from)?;
        valid_password(&self.password, &self.password).map_err(String::from)?;
        valid_timezone(&self.timezone).map_err(String::from)?;
        valid_locale(&self.locale).map_err(String::from)?;
        if !self.disk.starts_with("/dev/") || self.disk.contains("..") || self.disk.len() > 40 {
            return Err("Pick a disk".into());
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------------------------- disks
#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    pub path: String,
    pub size: u64,
    pub model: String,
    pub removable: bool,
    /// Mount points of the disk or its partitions.
    pub mounts: Vec<String>,
}
impl Disk {
    pub fn size_text(&self) -> String {
        let gb = self.size as f64 / 1e9;
        if gb >= 1000.0 { format!("{:.1} TB", gb / 1000.0) } else { format!("{:.0} GB", gb) }
    }
    /// The medium the live system booted from must never be offered as a target.
    pub fn is_live_medium(&self) -> bool {
        self.mounts.iter().any(|m| m.starts_with("/run/archiso") || m == "/run/media/live" || m.contains("bootmnt"))
    }
}
pub const MIN_DISK: u64 = 8 * 1024 * 1024 * 1024;

/// Parse `lsblk -J -b -o NAME,PATH,SIZE,MODEL,TYPE,RM,RO,MOUNTPOINTS` output into candidate target disks.
pub fn parse_lsblk(json: &str) -> Vec<Disk> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    let mut out = vec![];
    fn mounts(n: &serde_json::Value, acc: &mut Vec<String>) {
        if let Some(m) = n.get("mountpoints").and_then(|m| m.as_array()) {
            acc.extend(m.iter().filter_map(|x| x.as_str().map(String::from)));
        }
        if let Some(ch) = n.get("children").and_then(|c| c.as_array()) {
            for c in ch {
                mounts(c, acc);
            }
        }
    }
    let flag = |n: &serde_json::Value, k: &str| n.get(k).map(|x| x.as_bool().unwrap_or_else(|| x.as_str() == Some("1") || x.as_u64() == Some(1))).unwrap_or(false);
    for n in v.get("blockdevices").and_then(|b| b.as_array()).cloned().unwrap_or_default() {
        if n.get("type").and_then(|t| t.as_str()) != Some("disk") || flag(&n, "ro") {
            continue;
        }
        let path = n.get("path").and_then(|p| p.as_str()).unwrap_or_default().to_string();
        let size = n.get("size").and_then(|s| s.as_u64().or_else(|| s.as_str().and_then(|x| x.parse().ok()))).unwrap_or(0);
        if !path.starts_with("/dev/") || path.contains("/dev/loop") || path.contains("/dev/zram") || path.contains("/dev/sr") || size < MIN_DISK {
            continue;
        }
        let mut ms = vec![];
        mounts(&n, &mut ms);
        out.push(Disk { path, size, model: n.get("model").and_then(|m| m.as_str()).unwrap_or("").trim().to_string(), removable: flag(&n, "rm"), mounts: ms });
    }
    out.retain(|d| !d.is_live_medium());
    out
}
pub fn list_disks() -> Vec<Disk> {
    Command::new("lsblk").args(["-J", "-b", "-o", "NAME,PATH,SIZE,MODEL,TYPE,RM,RO,MOUNTPOINTS"]).output().map(|o| parse_lsblk(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}
/// /dev/vda -> /dev/vda1; /dev/nvme0n1 -> /dev/nvme0n1p1.
pub fn partition(disk: &str, n: u32) -> String {
    if disk.chars().last().map(|c| c.is_ascii_digit()).unwrap_or(false) { format!("{disk}p{n}") } else { format!("{disk}{n}") }
}

// ---------------------------------------------------------------------------------------------------------------- the plan
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Run a program. `chroot`: inside the new system (arch-chroot). `stdin` carries secrets and is never printed.
    Run { prog: String, args: Vec<String>, chroot: bool, stdin: Option<String>, stdout_append: Option<String> },
    /// Write a file inside the new system (path is absolute within it).
    Write { path: String, content: String, mode: u32 },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub title: String,
    pub ops: Vec<Op>,
}
fn run(prog: &str, args: &[&str]) -> Op {
    Op::Run { prog: prog.into(), args: args.iter().map(|s| s.to_string()).collect(), chroot: false, stdin: None, stdout_append: None }
}
fn chroot(prog: &str, args: &[&str]) -> Op {
    Op::Run { prog: prog.into(), args: args.iter().map(|s| s.to_string()).collect(), chroot: true, stdin: None, stdout_append: None }
}

/// Packages installed into the new system (from the live image's list).
pub const DEFAULT_PACKAGES: &str = include_str!("../packages-target.txt");
pub fn package_list(text: &str) -> Vec<String> {
    text.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty()).map(String::from).collect()
}

/// Everything the installer does, in order. `root` is where the new system is mounted (normally /mnt).
pub fn plan(cfg: &Config, packages: &[String], root: &str) -> Vec<Step> {
    let disk = cfg.disk.as_str();
    let (p1, p2) = (partition(disk, 1), partition(disk, 2));
    let uefi = cfg.firmware == Firmware::Uefi;
    let mut steps = vec![];

    let mut part = vec![run("umount", &["-R", root]), run("sgdisk", &["--zap-all", disk])];
    if uefi {
        part.push(run("sgdisk", &["-n1:0:+512M", "-t1:ef00", "-c1:ESP", "-n2:0:0", "-t2:8300", "-c2:glass-root", disk]));
    } else {
        part.push(run("sgdisk", &["-n1:0:+1M", "-t1:ef02", "-c1:bios-boot", "-n2:0:0", "-t2:8300", "-c2:glass-root", disk]));
    }
    part.push(run("partprobe", &[disk]));
    part.push(run("udevadm", &["settle"]));
    steps.push(Step { title: "Partitioning the disk".into(), ops: part });

    let mut fmt = vec![];
    if uefi {
        fmt.push(run("mkfs.fat", &["-F32", "-n", "ESP", &p1]));
    }
    fmt.push(run("mkfs.ext4", &["-F", "-L", "glass-root", &p2]));
    steps.push(Step { title: "Creating file systems".into(), ops: fmt });

    let mut mount = vec![run("mount", &[&p2, root])];
    if uefi {
        mount.push(run("mkdir", &["-p", &format!("{root}/boot")]));
        mount.push(run("mount", &[&p1, &format!("{root}/boot")]));
    }
    steps.push(Step { title: "Mounting".into(), ops: mount });

    // plan() is given a resolved choice; an unresolved one means nothing special
    let graphics = if cfg.graphics == Graphics::Auto { Graphics::Basic } else { cfg.graphics };
    let mut pac = vec!["-K".to_string(), root.to_string()];
    pac.extend(packages.iter().cloned());
    pac.extend(graphics.packages().into_iter().map(String::from).filter(|p| !packages.contains(p)));
    steps.push(Step { title: "Installing Arch Linux (this takes a few minutes)".into(), ops: vec![Op::Run { prog: "pacstrap".into(), args: pac, chroot: false, stdin: None, stdout_append: None }] });

    steps.push(Step {
        title: "Writing the file system table".into(),
        ops: vec![Op::Run { prog: "genfstab".into(), args: vec!["-U".into(), root.into()], chroot: false, stdin: None, stdout_append: Some(format!("{root}/etc/fstab")) }],
    });

    steps.push(Step {
        title: "Installing the Glass desktop".into(),
        ops: vec![
            run("sh", &["-c", &format!("tar -C / -cf - -T /usr/share/glass-installer/glass-files.txt | tar -C {root} -xf -")]),
            chroot("sh", &["-c", "mkdir -p /usr/share/wayland-sessions && test -x /usr/local/bin/glass-start && test -x /usr/local/bin/glass-session"]),
        ],
    });

    let u = cfg.username.as_str();
    let mut conf = vec![
        chroot("ln", &["-sf", &format!("/usr/share/zoneinfo/{}", cfg.timezone), "/etc/localtime"]),
        chroot("hwclock", &["--systohc"]),
        Op::Write { path: "/etc/locale.gen".into(), content: format!("{} UTF-8\n", cfg.locale), mode: 0o644 },
        chroot("locale-gen", &[]),
        Op::Write { path: "/etc/locale.conf".into(), content: format!("LANG={}\n", cfg.locale), mode: 0o644 },
        Op::Write { path: "/etc/hostname".into(), content: format!("{}\n", cfg.hostname), mode: 0o644 },
        Op::Write { path: "/etc/hosts".into(), content: format!("127.0.0.1 localhost\n::1 localhost\n127.0.1.1 {0}.localdomain {0}\n", cfg.hostname), mode: 0o644 },
        chroot("useradd", &["-m", "-G", "wheel,video,input,audio", "-s", "/bin/bash", u]),
        Op::Run { prog: "chpasswd".into(), args: vec![], chroot: true, stdin: Some(format!("{}:{}\n", u, cfg.password)), stdout_append: None },
        chroot("passwd", &["-l", "root"]),
        Op::Write { path: "/etc/sudoers.d/10-wheel".into(), content: "%wheel ALL=(ALL:ALL) ALL\n".into(), mode: 0o440 },
        chroot("systemctl", &["enable", "NetworkManager", "systemd-timesyncd", "cups.socket"]),
    ];
    if cfg.login_screen {
        // the graphical login screen: SDDM with the Glass theme; picking the Glass session (or logging in automatically) starts the desktop
        conf.push(Op::Write { path: "/etc/sddm.conf.d/10-glass.conf".into(), content: sddm_conf(u, cfg.autologin), mode: 0o644 });
        conf.push(chroot("systemctl", &["enable", "sddm"]));
    } else {
        // no login manager: logging in on the first console starts the desktop
        conf.push(Op::Write {
            path: format!("/home/{u}/.bash_profile"),
            content: "# Start the Glass desktop when logging in on the first console\n[ -f ~/.bashrc ] && . ~/.bashrc\nif [ -z \"$WAYLAND_DISPLAY\" ] && [ \"$(tty)\" = /dev/tty1 ]; then\n  exec glass-start\nfi\n".into(),
            mode: 0o644,
        });
        conf.push(chroot("chown", &[&format!("{u}:{u}"), &format!("/home/{u}/.bash_profile")]));
    }
    if cfg.autologin && !cfg.login_screen {
        conf.push(Op::Write {
            path: "/etc/systemd/system/getty@tty1.service.d/autologin.conf".into(),
            content: format!("[Service]\nExecStart=\nExecStart=-/sbin/agetty --autologin {u} --noclear %I $TERM\n"),
            mode: 0o644,
        });
    }
    steps.push(Step { title: "Configuring the system and creating your account".into(), ops: conf });

    if cfg.gaming {
        let mut args = vec!["-Syu".to_string(), "--noconfirm".into(), "--needed".into()];
        args.extend(graphics.gaming_packages().into_iter().map(String::from));
        steps.push(Step {
            title: "Setting up for games (Steam and 32-bit libraries)".into(),
            ops: vec![
                // 32-bit packages live in the multilib repository
                chroot("sed", &["-i", "/^#\\[multilib\\]/,/^#Include/s/^#//", "/etc/pacman.conf"]),
                Op::Run { prog: "pacman".into(), args, chroot: true, stdin: None, stdout_append: None },
                Op::Write { path: "/etc/sysctl.d/80-glass-games.conf".into(), content: "vm.max_map_count = 1048576\n".into(), mode: 0o644 },
                Op::Write { path: "/etc/modules-load.d/ntsync.conf".into(), content: "ntsync\n".into(), mode: 0o644 },
                chroot("usermod", &["-aG", "gamemode", u]),
            ],
        });
    }

    let mut boot = vec![];
    let mut options = vec![];
    if cfg.serial_console {
        options.push("loglevel=4 console=tty0 console=ttyS0,115200");
    } else if graphics.nvidia() {
        options.push("loglevel=3 quiet");
    }
    if graphics.nvidia() {
        options.push("nvidia_drm.modeset=1");
    }
    if !options.is_empty() {
        let line = format!("s|^GRUB_CMDLINE_LINUX_DEFAULT=.*|GRUB_CMDLINE_LINUX_DEFAULT=\"{}\"|", options.join(" "));
        boot.push(chroot("sed", &["-i", &line, "/etc/default/grub"]));
    }
    boot.extend(if uefi {
        vec![
            chroot("grub-install", &["--target=x86_64-efi", "--efi-directory=/boot", "--bootloader-id=Glass", "--removable"]),
            chroot("grub-mkconfig", &["-o", "/boot/grub/grub.cfg"]),
        ]
    } else {
        vec![chroot("grub-install", &["--target=i386-pc", disk]), chroot("grub-mkconfig", &["-o", "/boot/grub/grub.cfg"])]
    });
    steps.push(Step { title: "Installing the boot loader".into(), ops: boot });

    steps.push(Step { title: "Finishing".into(), ops: vec![run("sync", &[]), run("umount", &["-R", root])] });
    steps
}

/// Human-readable plan (secrets hidden): what `--plan` prints.
pub fn describe(steps: &[Step]) -> String {
    let mut s = String::new();
    for (i, st) in steps.iter().enumerate() {
        s.push_str(&format!("{}. {}\n", i + 1, st.title));
        for op in &st.ops {
            match op {
                Op::Run { prog, args, chroot, stdin, stdout_append } => {
                    s.push_str(&format!("     {}{} {}{}{}\n", if *chroot { "[in new system] " } else { "" }, prog, args.join(" "), if stdin.is_some() { "   (secret on stdin)" } else { "" }, stdout_append.as_ref().map(|p| format!("  >> {p}")).unwrap_or_default()));
                }
                Op::Write { path, mode, .. } => s.push_str(&format!("     write {path} (mode {mode:o})\n")),
            }
        }
    }
    s
}

// ---------------------------------------------------------------------------------------------------------------- runner
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Step { index: usize, total: usize, title: String },
    Line(String),
    Failed(String),
    Finished,
}

/// Execute the plan. `emit` receives progress; stops at the first failing operation.
pub fn execute(steps: &[Step], root: &str, mut emit: impl FnMut(Event)) -> Result<(), String> {
    let total = steps.len();
    for (i, st) in steps.iter().enumerate() {
        emit(Event::Step { index: i + 1, total, title: st.title.clone() });
        for op in &st.ops {
            if let Err(e) = exec_op(op, root, &mut emit) {
                // an unmount of something that is not mounted is not a failure
                if matches!(op, Op::Run { prog, args, .. } if prog == "umount" && args.first().map(|a| a == "-R").unwrap_or(false) && i == 0) {
                    continue;
                }
                emit(Event::Failed(e.clone()));
                return Err(e);
            }
        }
    }
    emit(Event::Finished);
    Ok(())
}

fn exec_op(op: &Op, root: &str, emit: &mut impl FnMut(Event)) -> Result<(), String> {
    match op {
        Op::Write { path, content, mode } => {
            let target = PathBuf::from(format!("{root}{path}"));
            if let Some(dir) = target.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
            }
            std::fs::write(&target, content).map_err(|e| format!("write {}: {e}", target.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(*mode)).map_err(|e| e.to_string())?;
            }
            emit(Event::Line(format!("wrote {path}")));
            Ok(())
        }
        Op::Run { prog, args, chroot, stdin, stdout_append } => {
            let mut cmd = if *chroot {
                let mut c = Command::new("arch-chroot");
                c.arg(root).arg(prog).args(args);
                c
            } else {
                let mut c = Command::new(prog);
                c.args(args);
                c
            };
            cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
            emit(Event::Line(format!("$ {}{} {}", if *chroot { "[chroot] " } else { "" }, prog, args.join(" "))));
            let mut child = cmd.spawn().map_err(|e| format!("{prog}: {e}"))?;
            if let (Some(data), Some(mut si)) = (stdin, child.stdin.take()) {
                let _ = si.write_all(data.as_bytes());
            }
            let (tx, rx) = std::sync::mpsc::channel::<(bool, String)>();
            let mut readers = vec![];
            if let Some(o) = child.stdout.take() {
                let tx = tx.clone();
                readers.push(std::thread::spawn(move || {
                    for l in BufReader::new(o).lines().map_while(Result::ok) {
                        let _ = tx.send((true, l));
                    }
                }));
            }
            if let Some(e) = child.stderr.take() {
                let tx = tx.clone();
                readers.push(std::thread::spawn(move || {
                    for l in BufReader::new(e).lines().map_while(Result::ok) {
                        let _ = tx.send((false, l));
                    }
                }));
            }
            drop(tx);
            let mut captured = String::new();
            for (is_out, l) in rx {
                if is_out && stdout_append.is_some() {
                    captured.push_str(&l);
                    captured.push('\n');
                } else {
                    emit(Event::Line(l));
                }
            }
            for r in readers {
                let _ = r.join();
            }
            let status = child.wait().map_err(|e| e.to_string())?;
            if let Some(path) = stdout_append {
                let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).map_err(|e| format!("{path}: {e}"))?;
                f.write_all(captured.as_bytes()).map_err(|e| e.to_string())?;
            }
            if status.success() { Ok(()) } else { Err(format!("{prog} failed ({status})")) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(disk: &str, fw: Firmware) -> Config {
        Config { disk: disk.into(), hostname: "glass-pc".into(), username: "sam".into(), password: "s3cret!".into(), timezone: "Europe/Berlin".into(), locale: "en_US.UTF-8".into(), autologin: true, firmware: fw, serial_console: false, login_screen: true, graphics: Graphics::Basic, gaming: false }
    }

    #[test]
    fn graphics_are_detected_and_planned() {
        use Graphics::*;
        for (cards, want) in [
            (vec![(0x10de, 0x2504)], Nvidia),
            (vec![(0x10de, 0x1b80)], Nouveau),
            (vec![(0x8086, 0x9a49), (0x10de, 0x25a0)], Hybrid),
            (vec![(0x1002, 0x73bf)], Amd),
            (vec![(0x8086, 0x4680)], Intel),
            (vec![(0x1af4, 0x1050)], Basic),
            (vec![], Basic),
        ] {
            assert_eq!(Graphics::detect(&cards), want, "{cards:x?}");
            assert_eq!(Auto.resolve(&cards), want);
            assert_eq!(Amd.resolve(&cards), Amd, "a choice is kept");
        }
        let packages = package_list(DEFAULT_PACKAGES);
        let mut c = cfg("/dev/vda", Firmware::Uefi);
        c.graphics = Nvidia;
        c.gaming = true;
        let text = describe(&plan(&c, &packages, "/mnt"));
        assert!(text.contains("nvidia-open nvidia-utils") && text.contains("nvidia_drm.modeset=1") && text.contains("lib32-nvidia-utils") && text.contains("multilib") && text.contains("/etc/sysctl.d/80-glass-games.conf"), "{text}");
        assert!(text.find("multilib").unwrap() < text.find("lib32-nvidia-utils").unwrap(), "the repository is enabled first");
        c.graphics = Amd;
        c.gaming = false;
        let text = describe(&plan(&c, &packages, "/mnt"));
        assert!(!text.contains("nvidia") && !text.contains("multilib") && !text.contains("GRUB_CMDLINE"), "{text}");
        // an older configuration file still loads, with automatic graphics
        let old: Config = serde_json::from_str(r#"{"disk":"/dev/vda","hostname":"a","username":"b","password":"c","timezone":"UTC","locale":"en_US.UTF-8","autologin":false,"firmware":"Uefi"}"#).unwrap();
        assert_eq!((old.graphics, old.gaming), (Auto, false));
    }

    #[test]
    fn partition_names() {
        assert_eq!(partition("/dev/vda", 1), "/dev/vda1");
        assert_eq!(partition("/dev/sda", 2), "/dev/sda2");
        assert_eq!(partition("/dev/nvme0n1", 2), "/dev/nvme0n1p2");
        assert_eq!(partition("/dev/mmcblk0", 1), "/dev/mmcblk0p1");
    }

    #[test]
    fn validation_rules() {
        assert!(valid_hostname("glass-pc").is_ok());
        for bad in ["", "-a", "a-", "has space", "under_score", &"x".repeat(64)] {
            assert!(valid_hostname(bad).is_err(), "{bad}");
        }
        assert!(valid_username("sam").is_ok() && valid_username("_svc-1").is_ok());
        for bad in ["", "Sam", "1sam", "root", "a b", "sam:x", &"a".repeat(33)] {
            assert!(valid_username(bad).is_err(), "{bad}");
        }
        assert!(valid_password("abcd", "abcd").is_ok());
        assert!(valid_password("abc", "abc").is_err());
        assert!(valid_password("abcd", "abce").is_err());
        assert!(valid_password("ab:cd", "ab:cd").is_err(), "a colon would corrupt chpasswd input");
        assert!(valid_timezone("Europe/Berlin").is_ok() && valid_timezone("America/Argentina/Buenos_Aires").is_ok() && valid_timezone("Etc/GMT+5").is_ok());
        for bad in ["", "../etc/passwd", "/etc/passwd", "a b", "x;rm"] {
            assert!(valid_timezone(bad).is_err(), "{bad}");
        }
        assert!(valid_locale("en_US.UTF-8").is_ok() && valid_locale("de_DE.UTF-8").is_ok());
        for bad in ["en_US", "en_US.ISO-8859-1", "$(x).UTF-8", ""] {
            assert!(valid_locale(bad).is_err(), "{bad}");
        }
        assert!(cfg("/dev/vda", Firmware::Uefi).validate().is_ok());
        assert!(cfg("vda", Firmware::Uefi).validate().is_err());
        assert!(cfg("/dev/../etc", Firmware::Uefi).validate().is_err());
    }

    #[test]
    fn lsblk_filtering_never_offers_the_live_medium_or_tiny_or_readonly_disks() {
        let json = r#"{"blockdevices":[
          {"name":"vda","path":"/dev/vda","size":21474836480,"model":"QEMU HARDDISK","type":"disk","rm":false,"ro":false,"mountpoints":[null],"children":[]},
          {"name":"sda","path":"/dev/sda","size":64000000000,"model":"USB Stick","type":"disk","rm":true,"ro":false,"mountpoints":[null],"children":[{"name":"sda1","path":"/dev/sda1","type":"part","mountpoints":["/run/archiso/bootmnt"]}]},
          {"name":"nvme0n1","path":"/dev/nvme0n1","size":500107862016,"model":"Fast SSD ","type":"disk","rm":false,"ro":false,"mountpoints":[null],"children":[{"name":"p1","type":"part","mountpoints":["/mnt/old"]}]},
          {"name":"loop0","path":"/dev/loop0","size":900000000,"type":"loop","rm":false,"ro":true,"mountpoints":["/run/archiso/airootfs"]},
          {"name":"tiny","path":"/dev/sdb","size":1000000000,"type":"disk","rm":false,"ro":false,"mountpoints":[null]},
          {"name":"cd","path":"/dev/sr0","size":900000000,"type":"rom","rm":true,"ro":true,"mountpoints":[null]}]}"#;
        let d = parse_lsblk(json);
        assert_eq!(d.iter().map(|x| x.path.as_str()).collect::<Vec<_>>(), ["/dev/vda", "/dev/nvme0n1"]);
        assert_eq!(d[0].size_text(), "21 GB");
        assert_eq!(d[1].model, "Fast SSD");
        assert_eq!(d[1].mounts, ["/mnt/old"], "mounted disks are reported so the UI can warn");
        assert!(parse_lsblk("not json").is_empty());
    }

    #[test]
    fn uefi_plan_is_complete_and_in_the_right_order() {
        let pk = package_list(DEFAULT_PACKAGES);
        assert!(pk.iter().any(|p| p == "base") && pk.iter().any(|p| p == "linux") && pk.iter().any(|p| p == "grub"), "{pk:?}");
        let p = plan(&cfg("/dev/vda", Firmware::Uefi), &pk, "/mnt");
        let titles: Vec<&str> = p.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles.len(), 9, "{titles:?}");
        assert!(titles[0].starts_with("Partitioning") && titles[3].starts_with("Installing Arch") && titles[7].contains("boot loader") && titles[8] == "Finishing");
        let text = describe(&p);
        assert!(text.contains("sgdisk -n1:0:+512M -t1:ef00") && text.contains("mkfs.fat -F32 -n ESP /dev/vda1") && text.contains("mkfs.ext4 -F -L glass-root /dev/vda2"));
        assert!(text.contains("mount /dev/vda1 /mnt/boot") && text.contains("grub-install --target=x86_64-efi --efi-directory=/boot --bootloader-id=Glass --removable"));
        assert!(text.contains("genfstab -U /mnt") && text.contains(">> /mnt/etc/fstab"));
        assert!(text.contains("useradd -m -G wheel,video,input,audio -s /bin/bash sam"));
        assert!(text.contains("/etc/sddm.conf.d/10-glass.conf") && text.contains("systemctl enable sddm"), "the graphical login screen is the default");
        assert!(!text.contains("autologin.conf") && !text.contains(".bash_profile"), "no text-console login when SDDM does the login");
        // the disk is only touched by the first steps: nothing after them mentions another device
        assert!(!text.contains("/dev/sda"));
    }

    #[test]
    fn the_login_screen_is_sddm_with_the_glass_theme_and_can_be_left_out() {
        let c = cfg("/dev/vda", Firmware::Uefi);
        let text = describe(&plan(&c, &[], "/mnt"));
        // the theme travels with the Glass files and SDDM is enabled in the new system, after the account exists
        assert!(text.contains("/etc/sddm.conf.d/10-glass.conf"), "{text}");
        let (user, sddm) = (text.find("useradd").unwrap(), text.find("systemctl enable sddm").unwrap());
        assert!(user < sddm);
        let conf = sddm_conf("sam", true);
        assert!(conf.contains("[Theme]\nCurrent=glass") && conf.contains("[Autologin]\nUser=sam\nSession=glass.desktop"), "{conf}");
        let manual = sddm_conf("sam", false);
        assert!(manual.contains("Current=glass") && !manual.contains("[Autologin]"), "no automatic login unless asked: {manual}");
        // without the login screen: the old console login, with the autologin override when asked
        let t2 = describe(&plan(&Config { login_screen: false, ..c.clone() }, &[], "/mnt"));
        assert!(!t2.contains("sddm") && t2.contains(".bash_profile") && t2.contains("autologin.conf"), "{t2}");
        let t3 = describe(&plan(&Config { login_screen: false, autologin: false, ..c }, &[], "/mnt"));
        assert!(!t3.contains("autologin.conf") && t3.contains(".bash_profile"));
        // the package list brings SDDM and what its theme needs
        let pk = package_list(DEFAULT_PACKAGES);
        assert!(["sddm", "qt6-declarative", "xorg-server"].iter().all(|p| pk.iter().any(|x| x == p)), "{pk:?}");
    }

    #[test]
    fn serial_console_is_added_only_when_asked() {
        let mut c = cfg("/dev/vda", Firmware::Uefi);
        assert!(!describe(&plan(&c, &[], "/mnt")).contains("ttyS0"));
        c.serial_console = true;
        let t = describe(&plan(&c, &[], "/mnt"));
        assert!(t.contains("console=ttyS0,115200"));
        let (a, b) = (t.find("console=ttyS0").unwrap(), t.find("grub-mkconfig").unwrap());
        assert!(a < b, "the kernel command line is set before grub-mkconfig reads it");
    }

    #[test]
    fn bios_plan_uses_a_bios_boot_partition_and_grub_i386() {
        let p = plan(&cfg("/dev/nvme0n1", Firmware::Bios), &["base".into()], "/mnt");
        let text = describe(&p);
        assert!(text.contains("-t1:ef02") && !text.contains("mkfs.fat"), "{text}");
        assert!(text.contains("mkfs.ext4 -F -L glass-root /dev/nvme0n1p2"));
        assert!(text.contains("grub-install --target=i386-pc /dev/nvme0n1"));
        assert!(!text.contains("--efi-directory"));
    }

    #[test]
    fn the_password_never_appears_in_a_plan_description() {
        let c = cfg("/dev/vda", Firmware::Uefi);
        let text = describe(&plan(&c, &["base".into()], "/mnt"));
        assert!(!text.contains(&c.password), "secret leaked into the printed plan");
        assert!(text.contains("(secret on stdin)"));
        let p = plan(&c, &[], "/mnt");
        let n = p.iter().flat_map(|s| &s.ops).filter(|o| matches!(o, Op::Run { stdin: Some(s), .. } if s == "sam:s3cret!\n")).count();
        assert_eq!(n, 1, "exactly one chpasswd receives it");
        let no_auto = plan(&Config { autologin: false, ..c }, &[], "/mnt");
        assert!(!describe(&no_auto).contains("autologin.conf"));
    }

    #[test]
    fn runner_writes_files_runs_commands_and_stops_at_the_first_failure() {
        let root = std::env::temp_dir().join(format!("glass-inst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let r = root.to_string_lossy().to_string();
        let steps = vec![
            Step { title: "one".into(), ops: vec![Op::Write { path: "/etc/hostname".into(), content: "box\n".into(), mode: 0o644 }, run("echo", &["hello"])] },
            Step {
                title: "two".into(),
                ops: vec![
                    Op::Run { prog: "echo".into(), args: vec!["fstab-line".into()], chroot: false, stdin: None, stdout_append: Some(format!("{r}/fstab")) },
                    Op::Run { prog: "cat".into(), args: vec![], chroot: false, stdin: Some("from-stdin\n".into()), stdout_append: None },
                ],
            },
            Step { title: "three fails".into(), ops: vec![run("false", &[])] },
            Step { title: "never reached".into(), ops: vec![Op::Write { path: "/etc/never".into(), content: "x".into(), mode: 0o644 }] },
        ];
        let mut ev = vec![];
        let res = execute(&steps, &r, |e| ev.push(e));
        assert!(res.is_err());
        assert_eq!(std::fs::read_to_string(root.join("etc/hostname")).unwrap(), "box\n");
        assert_eq!(std::fs::read_to_string(root.join("fstab")).unwrap(), "fstab-line\n");
        assert!(!root.join("etc/never").exists(), "nothing runs after a failure");
        assert!(ev.contains(&Event::Line("hello".into())) && ev.contains(&Event::Line("from-stdin".into())));
        assert!(!ev.contains(&Event::Line("fstab-line".into())), "captured output goes to the file, not the log");
        assert!(matches!(ev.last(), Some(Event::Failed(m)) if m.contains("false")));
        assert!(ev.iter().any(|e| matches!(e, Event::Step { index: 3, total: 4, .. })));
        let _ = std::fs::remove_dir_all(root);
    }
}
