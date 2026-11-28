//! The installation engine of the Nacre installer: validation, disk discovery and safety rules, the exact list of
//! operations that turn a blank disk into an installed system (`plan`), and a runner that executes them.
//!
//! The plan is data (`Vec<Step>` of `Op`s): it can be printed (`--plan`), unit-tested, and run. Passwords only ever travel
//! as stdin of `chpasswd`; they are never part of a title, a log line or a printed plan.
pub mod choices;
pub mod disks;
pub mod hardware;
pub mod partition_ui;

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
    /// Log the user in automatically on tty1 (Nacre starts right away).
    pub autologin: bool,
    pub firmware: Firmware,
    /// Also use the first serial port as a kernel/login console (set when the live system was started that way: VMs, servers).
    #[serde(default)]
    pub serial_console: bool,
    /// Install SDDM with the Nacre theme as the graphical login screen (instead of logging in on the text console).
    #[serde(default = "yes")]
    pub login_screen: bool,
    /// Which graphics drivers the new system gets.
    #[serde(default)]
    pub graphics: Graphics,
    /// Also install Steam, 32-bit graphics libraries and GameMode, and the settings games want.
    #[serde(default)]
    pub gaming: bool,
    /// Where on the machine the system goes.
    #[serde(default)]
    pub target: Target,
    /// Encrypt the system partition (LUKS); the passphrase is asked at every start.
    #[serde(default)]
    pub encrypt: bool,
    #[serde(default, skip_serializing)]
    pub passphrase: String,
    /// Do not make an account now: the first start shows the welcome and setup screens (flashing mode).
    #[serde(default)]
    pub setup_later: bool,
    /// A firewall that refuses unasked-for connections, with the other protections.
    #[serde(default = "yes")]
    pub firewall: bool,
    /// Add the drivers and firmware this computer's hardware calls for.
    #[serde(default = "yes")]
    pub drivers: bool,
    #[serde(default)]
    pub hardware: hardware::Hardware,
    /// More packages the user (or the image's maker) wants.
    #[serde(default)]
    pub extra_packages: Vec<String>,
    /// Install from the packages carried on the medium (its pacman configuration file), without a network.
    #[serde(default)]
    pub offline_config: Option<String>,
    /// The image maker's own files: `<dir>/root` is copied over the new system, `<dir>/skel` into every new home.
    #[serde(default)]
    pub preset_dir: Option<String>,
    /// Flatpak applications installed at the first start with a network.
    #[serde(default)]
    pub flatpaks: Vec<String>,
    /// An XKB layout such as "us" or "de": for the login screen, the console and the encryption passphrase.
    #[serde(default = "us")]
    pub keyboard: String,
    #[serde(default = "yes")]
    pub dark: bool,
}

/// Where the system goes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Target {
    /// Erase `Config::disk` and use all of it.
    #[default]
    Erase,
    /// Use partitions that exist (see the partition editor). `root` is formatted; `efi` (UEFI) keeps its files unless
    /// `format_efi`; `boot` is an optional separate start-up partition, formatted.
    Partitions { root: String, efi: Option<String>, boot: Option<String>, format_efi: bool },
}

impl Default for Config {
    fn default() -> Config {
        Config { disk: String::new(), hostname: "nacre".into(), username: String::new(), password: String::new(), timezone: "UTC".into(), locale: "en_US.UTF-8".into(), autologin: false, firmware: Firmware::Uefi, serial_console: false, login_screen: true, graphics: Graphics::Auto, gaming: false, target: Target::Erase, encrypt: false, passphrase: String::new(), setup_later: false, firewall: true, drivers: true, hardware: Default::default(), extra_packages: vec![], offline_config: None, preset_dir: None, flatpaks: vec![], keyboard: "us".into(), dark: true }
    }
}

/// A package name safe to hand to pacman.
pub fn valid_package(p: &str) -> bool {
    !p.is_empty() && p.len() < 100 && !p.starts_with('-') && p.chars().all(|c| c.is_ascii_alphanumeric() || "@._+-".contains(c))
}
/// A Flatpak application id.
pub fn valid_flatpak(id: &str) -> bool {
    id.len() < 200 && id.split('.').count() >= 3 && id.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)))
}
pub fn valid_partition(p: &str) -> bool {
    p.starts_with("/dev/") && p.len() < 40 && !p.contains("..") && p[5..].chars().all(|c| c.is_ascii_alphanumeric() || "-_/".contains(c))
}
pub fn valid_passphrase(p: &str, confirm: &str) -> Result<(), &'static str> {
    if p.chars().count() < 6 {
        return Err("The encryption passphrase must have at least 6 characters");
    }
    if p.contains(['\n', '\r']) {
        return Err("The passphrase cannot contain a line break");
    }
    if p != confirm {
        return Err("The two passphrases do not match");
    }
    Ok(())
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
fn us() -> String {
    "us".into()
}

/// SDDM's configuration for the Nacre login screen.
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
        if !self.setup_later {
            valid_username(&self.username).map_err(String::from)?;
            valid_password(&self.password, &self.password).map_err(String::from)?;
        }
        if self.encrypt {
            valid_passphrase(&self.passphrase, &self.passphrase).map_err(String::from)?;
        }
        if let Target::Partitions { root, efi, boot, .. } = &self.target {
            let all: Vec<&String> = [Some(root), efi.as_ref(), boot.as_ref()].into_iter().flatten().collect();
            if all.iter().any(|p| !valid_partition(p)) {
                return Err("Pick partitions".into());
            }
            if all.iter().enumerate().any(|(i, p)| all[i + 1..].contains(p)) {
                return Err("Each partition can be used for one thing only".into());
            }
            if self.firmware == Firmware::Uefi && efi.is_none() {
                return Err("This computer starts with UEFI: choose its EFI partition".into());
            }
            if self.encrypt && self.firmware == Firmware::Bios && boot.is_none() {
                return Err("Encryption needs a separate, unencrypted boot partition".into());
            }
        }
        if let Some(bad) = self.extra_packages.iter().find(|p| !valid_package(p)) {
            return Err(format!("\"{bad}\" is not a package name"));
        }
        if let Some(bad) = self.flatpaks.iter().find(|p| !valid_flatpak(p)) {
            return Err(format!("\"{bad}\" is not a Flatpak application id"));
        }
        valid_timezone(&self.timezone).map_err(String::from)?;
        if !valid_layout(&self.keyboard) {
            return Err("Choose a keyboard layout".into());
        }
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
pub(crate) fn run(prog: &str, args: &[&str]) -> Op {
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

/// Is this process the administrator?
pub fn is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

/// The list a medium was made with (its maker may have added or removed apps), else the built-in one.
pub fn target_packages() -> Vec<String> {
    let file = std::env::var("NACRE_PACKAGES").unwrap_or_else(|_| "/usr/share/glass-installer/packages-target.txt".into());
    std::fs::read_to_string(file).ok().map(|t| package_list(&t)).filter(|l| l.iter().any(|p| p == "base")).unwrap_or_else(|| package_list(DEFAULT_PACKAGES))
}
/// Everything an install from the medium may ask for, whatever computer it is put on: what an offline medium must carry.
pub fn offline_packages(base: &[String]) -> Vec<String> {
    let mut v: Vec<String> = base.to_vec();
    v.extend(Graphics::ALL.iter().flat_map(|g| g.packages()).map(|p| p.to_string()));
    v.extend(hardware::ALL_PACKAGES.iter().chain(SECURITY_PACKAGES.iter()).map(|p| p.to_string()));
    v.push("cryptsetup".into());
    v.sort();
    v.dedup();
    v
}

/// A sed script that takes the "Loading Linux ..." messages out of GRUB's menu script.
pub const SILENCE_GRUB: &str = "/echo[[:space:]]*'\\$(echo \"\\$message\" | grub_quote)'/d";

/// The name the opened encrypted system gets.
pub const MAPPED: &str = "nacre-root";

/// The partitions a plan uses.
struct Layout {
    root: String,
    /// Mounted at /boot.
    boot: Option<String>,
    /// Mounted at /efi when /boot is elsewhere.
    efi: Option<String>,
}

/// Packages for a configuration: the list, graphics, hardware, security and the extras.
pub fn packages_for(cfg: &Config, base: &[String]) -> Vec<String> {
    let graphics = if cfg.graphics == Graphics::Auto { Graphics::Basic } else { cfg.graphics };
    let mut v: Vec<String> = base.to_vec();
    let mut add = |p: &str| {
        if !v.iter().any(|x| x == p) {
            v.push(p.to_string());
        }
    };
    graphics.packages().iter().for_each(|p| add(p));
    if cfg.drivers {
        cfg.hardware.packages().iter().for_each(|p| add(p.0));
    }
    if cfg.firewall {
        SECURITY_PACKAGES.iter().for_each(|p| add(p));
    }
    if cfg.encrypt {
        add("cryptsetup");
    }
    cfg.extra_packages.iter().filter(|p| valid_package(p)).for_each(|p| add(p));
    v
}
pub const SECURITY_PACKAGES: [&str; 3] = ["ufw", "apparmor", "arch-audit"];

/// Kernel and network settings that harden without getting in the way.
const HARDENING: &str = "# Nacre's protections\nkernel.kptr_restrict = 2\nkernel.dmesg_restrict = 1\nkernel.unprivileged_bpf_disabled = 1\nnet.core.bpf_jit_harden = 2\nnet.ipv4.conf.all.rp_filter = 1\nnet.ipv4.conf.default.rp_filter = 1\nnet.ipv4.conf.all.accept_redirects = 0\nnet.ipv6.conf.all.accept_redirects = 0\nnet.ipv4.conf.all.send_redirects = 0\nnet.ipv4.tcp_syncookies = 1\nfs.protected_fifos = 2\nfs.protected_regular = 2\n";

/// Runs once, on the first start with a network, and then removes itself.
fn flatpak_unit(ids: &[String]) -> String {
    format!("[Unit]\nDescription=Install the chosen Flatpak applications\nWants=network-online.target\nAfter=network-online.target\n\n[Service]\nType=oneshot\nExecStart=/usr/bin/flatpak remote-add --system --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo\nExecStart=/usr/bin/flatpak install --system --noninteractive -y flathub {}\nExecStartPost=/usr/bin/systemctl disable nacre-flatpaks.service\nRestart=on-failure\nRestartSec=60\n\n[Install]\nWantedBy=multi-user.target\n", ids.join(" "))
}

/// Everything the installer does, in order. `root` is where the new system is mounted (normally /mnt).
pub fn plan(cfg: &Config, packages: &[String], root: &str) -> Vec<Step> {
    let disk = cfg.disk.as_str();
    let uefi = cfg.firmware == Firmware::Uefi;
    let mut steps = vec![];
    let quiet_unmount = format!("umount -R {root} 2>/dev/null; cryptsetup close {MAPPED} 2>/dev/null; true");

    // ---- partitions
    let layout = match &cfg.target {
        Target::Erase => {
            let mut part = vec![run("sh", &["-c", &quiet_unmount]), run("wipefs", &["--all", disk]), run("sgdisk", &["--zap-all", disk])];
            let layout = if uefi {
                part.push(run("sgdisk", &["-n1:0:+1G", "-t1:ef00", "-c1:ESP", "-n2:0:0", "-t2:8300", "-c2:nacre-root", disk]));
                Layout { root: partition(disk, 2), boot: Some(partition(disk, 1)), efi: None }
            } else if cfg.encrypt {
                // the start-up files cannot be inside the encrypted part
                part.push(run("sgdisk", &["-n1:0:+1M", "-t1:ef02", "-c1:bios-boot", "-n2:0:+1G", "-t2:8300", "-c2:nacre-boot", "-n3:0:0", "-t3:8309", "-c3:nacre-root", disk]));
                Layout { root: partition(disk, 3), boot: Some(partition(disk, 2)), efi: None }
            } else {
                part.push(run("sgdisk", &["-n1:0:+1M", "-t1:ef02", "-c1:bios-boot", "-n2:0:0", "-t2:8300", "-c2:nacre-root", disk]));
                Layout { root: partition(disk, 2), boot: None, efi: None }
            };
            part.push(run("partprobe", &[disk]));
            part.push(run("udevadm", &["settle"]));
            steps.push(Step { title: "Partitioning the disk".into(), ops: part });
            layout
        }
        Target::Partitions { root: r, efi, boot, .. } => {
            steps.push(Step { title: "Preparing the partitions".into(), ops: vec![run("sh", &["-c", &quiet_unmount])] });
            match (efi, boot) {
                // a separate boot partition: the EFI partition (if any) goes beside it
                (e, Some(b)) => Layout { root: r.clone(), boot: Some(b.clone()), efi: e.clone().filter(|_| uefi) },
                (Some(e), None) if uefi => {
                    // an EFI partition shared with another system is often too small for kernels: then they stay on
                    // the system partition (not possible when that is encrypted)
                    if cfg.encrypt { Layout { root: r.clone(), boot: Some(e.clone()), efi: None } } else { Layout { root: r.clone(), boot: None, efi: Some(e.clone()) } }
                }
                _ => Layout { root: r.clone(), boot: None, efi: None },
            }
        }
    };

    // ---- encryption
    let system = if cfg.encrypt {
        let secret = |args: &[&str]| Op::Run { prog: "cryptsetup".into(), args: args.iter().map(|s| s.to_string()).collect(), chroot: false, stdin: Some(cfg.passphrase.clone()), stdout_append: None };
        steps.push(Step {
            title: "Encrypting the system".into(),
            ops: vec![secret(&["luksFormat", "--type", "luks2", "--batch-mode", "--key-file=-", &layout.root]), secret(&["open", "--key-file=-", &layout.root, MAPPED])],
        });
        format!("/dev/mapper/{MAPPED}")
    } else {
        layout.root.clone()
    };

    // ---- file systems
    let mut fmt = vec![];
    let format_efi = matches!(cfg.target, Target::Erase) || matches!(cfg.target, Target::Partitions { format_efi: true, .. });
    if uefi {
        let esp = layout.efi.clone().or_else(|| layout.boot.clone().filter(|b| matches!(&cfg.target, Target::Erase) || matches!(&cfg.target, Target::Partitions { efi: Some(e), .. } if e == b)));
        if let Some(esp) = esp.filter(|_| format_efi) {
            fmt.push(run("mkfs.fat", &["-F32", "-n", "ESP", &esp]));
        }
    }
    if let Some(b) = &layout.boot {
        let is_esp = uefi && (matches!(cfg.target, Target::Erase) || matches!(&cfg.target, Target::Partitions { efi: Some(e), .. } if e == b));
        if !is_esp {
            fmt.push(run("mkfs.ext4", &["-F", "-L", "nacre-boot", b]));
        }
    }
    fmt.push(run("mkfs.ext4", &["-F", "-L", "nacre-root", &system]));
    steps.push(Step { title: "Creating file systems".into(), ops: fmt });

    let mut mount = vec![run("mount", &[&system, root])];
    if let Some(b) = &layout.boot {
        mount.push(run("mount", &["--mkdir", b, &format!("{root}/boot")]));
    }
    if let Some(e) = &layout.efi {
        mount.push(run("mount", &["--mkdir", e, &format!("{root}/efi")]));
    }
    steps.push(Step { title: "Mounting".into(), ops: mount });

    // ---- packages
    // plan() is given a resolved choice; an unresolved one means nothing special
    let graphics = if cfg.graphics == Graphics::Auto { Graphics::Basic } else { cfg.graphics };
    let mut pac = vec![];
    if let Some(conf) = &cfg.offline_config {
        pac.extend(["-C".to_string(), conf.clone()]);
    }
    pac.extend(["-K".to_string(), root.to_string()]);
    pac.extend(packages_for(cfg, packages));
    // the medium makes its package keys as it starts: wait until they are there
    let keys = run("sh", &["-c", "systemctl start nacre-pacman-init.service || { pacman-key --init && pacman-key --populate; }"]);
    steps.push(Step { title: "Installing Arch Linux (this takes a few minutes)".into(), ops: vec![keys, Op::Run { prog: "pacstrap".into(), args: pac, chroot: false, stdin: None, stdout_append: None }] });

    steps.push(Step {
        title: "Writing the file system table".into(),
        ops: vec![Op::Run { prog: "genfstab".into(), args: vec!["-U".into(), root.into()], chroot: false, stdin: None, stdout_append: Some(format!("{root}/etc/fstab")) }],
    });

    // ---- the desktop, and the image maker's own files
    let mut desktop = vec![
        run("sh", &["-c", &format!("tar -C / -cf - -T /usr/share/glass-installer/glass-files.txt | tar -C {root} -xf -")]),
        chroot("sh", &["-c", "mkdir -p /usr/share/wayland-sessions && test -x /usr/local/bin/glass-start && test -x /usr/local/bin/glass-session"]),
    ];
    if let Some(preset) = cfg.preset_dir.as_ref().filter(|p| p.chars().all(|c| c.is_ascii_alphanumeric() || "/-_.".contains(c)) && !p.contains("..")) {
        desktop.push(run("sh", &["-c", &format!("if [ -d {preset}/root ]; then cp -a --no-preserve=ownership {preset}/root/. {root}/; fi")]));
        desktop.push(run("sh", &["-c", &format!("if [ -d {preset}/skel ]; then mkdir -p {root}/etc/skel && cp -a --no-preserve=ownership {preset}/skel/. {root}/etc/skel/; fi")]));
    }
    steps.push(Step { title: "Installing the Nacre desktop".into(), ops: desktop });

    // ---- configuration
    let u = cfg.username.as_str();
    let mut services = vec!["NetworkManager", "systemd-timesyncd", "cups.socket", "bluetooth"];
    if cfg.firewall {
        services.extend(["ufw", "apparmor"]);
    }
    if cfg.drivers {
        services.extend(cfg.hardware.services());
    }
    let mut conf = vec![
        chroot("ln", &["-sf", &format!("/usr/share/zoneinfo/{}", cfg.timezone), "/etc/localtime"]),
        chroot("hwclock", &["--systohc"]),
        Op::Write { path: "/etc/locale.gen".into(), content: format!("{} UTF-8\n", cfg.locale), mode: 0o644 },
        chroot("locale-gen", &[]),
        Op::Write { path: "/etc/locale.conf".into(), content: format!("LANG={}\n", cfg.locale), mode: 0o644 },
        Op::Write { path: "/etc/hostname".into(), content: format!("{}\n", cfg.hostname), mode: 0o644 },
        Op::Write { path: "/etc/hosts".into(), content: format!("127.0.0.1 localhost\n::1 localhost\n127.0.1.1 {0}.localdomain {0}\n", cfg.hostname), mode: 0o644 },
        chroot("passwd", &["-l", "root"]),
        Op::Write { path: "/etc/sudoers.d/10-wheel".into(), content: "%wheel ALL=(ALL:ALL) ALL\n".into(), mode: 0o440 },
        // before the start-up image is built, so that the passphrase is typed with the same layout
        Op::Write { path: "/etc/vconsole.conf".into(), content: format!("KEYMAP={}\nXKBLAYOUT={}\n", console_keymap(&cfg.keyboard), cfg.keyboard), mode: 0o644 },
        Op::Write { path: "/etc/X11/xorg.conf.d/00-keyboard.conf".into(), content: format!("Section \"InputClass\"\n    Identifier \"system-keyboard\"\n    MatchIsKeyboard \"on\"\n    Option \"XkbLayout\" \"{}\"\nEndSection\n", cfg.keyboard), mode: 0o644 },
    ];
    if !cfg.setup_later {
        // the new account starts with the chosen keyboard and appearance (unless the image maker gave settings)
        let settings = first_settings(&Setup { keyboard: cfg.keyboard.clone(), dark: cfg.dark, ..Default::default() });
        conf.push(Op::Write { path: "/etc/skel/.config/glass-desktop/settings.nacre-default.json".into(), content: settings, mode: 0o644 });
        conf.push(chroot("sh", &["-c", "cd /etc/skel/.config/glass-desktop && [ -e settings.json ] && rm settings.nacre-default.json || mv settings.nacre-default.json settings.json"]));
    }
    if cfg.firewall {
        // refuse what was not asked for, allow what goes out; switched on from the first start
        conf.push(chroot("sed", &["-i", "s/^ENABLED=.*/ENABLED=yes/", "/etc/ufw/ufw.conf"]));
        conf.push(Op::Write { path: "/etc/sysctl.d/60-nacre-hardening.conf".into(), content: HARDENING.into(), mode: 0o644 });
    }
    if !cfg.flatpaks.is_empty() {
        let ids: Vec<String> = cfg.flatpaks.iter().filter(|f| valid_flatpak(f)).cloned().collect();
        conf.push(Op::Write { path: "/etc/systemd/system/nacre-flatpaks.service".into(), content: flatpak_unit(&ids), mode: 0o644 });
        services.push("nacre-flatpaks");
    }
    if !cfg.setup_later {
        conf.push(chroot("useradd", &["-m", "-G", "wheel,video,input,audio", "-s", "/bin/bash", u]));
        conf.push(Op::Run { prog: "chpasswd".into(), args: vec![], chroot: true, stdin: Some(format!("{}:{}\n", u, cfg.password)), stdout_append: None });
    }
    let mut args = vec!["enable"];
    args.extend(services);
    conf.push(chroot("systemctl", &args));
    if cfg.login_screen || cfg.setup_later {
        // the graphical login screen: SDDM with the Nacre theme
        conf.push(Op::Write { path: "/etc/sddm.conf.d/10-glass.conf".into(), content: sddm_conf(u, cfg.autologin && !cfg.setup_later), mode: 0o644 });
        conf.push(chroot("systemctl", &["enable", "sddm"]));
    } else {
        // no login manager: logging in on the first console starts the desktop
        conf.push(Op::Write {
            path: format!("/home/{u}/.bash_profile"),
            content: "# Start the Nacre desktop when logging in on the first console\n[ -f ~/.bashrc ] && . ~/.bashrc\nif [ -z \"$WAYLAND_DISPLAY\" ] && [ \"$(tty)\" = /dev/tty1 ]; then\n  exec glass-start\nfi\n".into(),
            mode: 0o644,
        });
        conf.push(chroot("chown", &[&format!("{u}:{u}"), &format!("/home/{u}/.bash_profile")]));
        if cfg.autologin {
            conf.push(Op::Write {
                path: "/etc/systemd/system/getty@tty1.service.d/autologin.conf".into(),
                content: format!("[Service]\nExecStart=\nExecStart=-/sbin/agetty --autologin {u} --noclear %I $TERM\n"),
                mode: 0o644,
            });
        }
    }
    if cfg.setup_later {
        // the first start runs the welcome and setup instead of the login screen
        conf.push(Op::Write { path: "/var/lib/nacre/first-boot".into(), content: "\n".into(), mode: 0o644 });
        conf.push(chroot("systemctl", &["enable", "nacre-setup"]));
    }
    steps.push(Step { title: if cfg.setup_later { "Configuring the system" } else { "Configuring the system and creating your account" }.into(), ops: conf });

    if cfg.gaming {
        let mut args = vec!["-Syu".to_string(), "--noconfirm".into(), "--needed".into()];
        args.extend(graphics.gaming_packages().into_iter().map(String::from));
        let mut ops = vec![
            // 32-bit packages live in the multilib repository
            chroot("sed", &["-i", "/^#\\[multilib\\]/,/^#Include/s/^#//", "/etc/pacman.conf"]),
            Op::Run { prog: "pacman".into(), args, chroot: true, stdin: None, stdout_append: None },
            Op::Write { path: "/etc/sysctl.d/80-glass-games.conf".into(), content: "vm.max_map_count = 1048576\n".into(), mode: 0o644 },
            Op::Write { path: "/etc/modules-load.d/ntsync.conf".into(), content: "ntsync\n".into(), mode: 0o644 },
        ];
        if !cfg.setup_later {
            ops.push(chroot("usermod", &["-aG", "gamemode", u]));
        }
        steps.push(Step { title: "Setting up for games (Steam and 32-bit libraries)".into(), ops });
    }

    // ---- starting up: a silent start with the logo, recovery on Esc, and the boot loader
    let mut boot = vec![];
    // the recovery check comes after the keyboard and disks are ready, and before anything is unlocked or mounted
    let hooks = format!("HOOKS=(base udev keyboard autodetect microcode modconf kms keymap consolefont block nacre-recovery plymouth{} filesystems fsck)\n", if cfg.encrypt { " encrypt" } else { "" });
    boot.push(Op::Write { path: "/etc/mkinitcpio.conf.d/nacre.conf".into(), content: hooks, mode: 0o644 });
    boot.push(Op::Write { path: "/etc/plymouth/plymouthd.conf".into(), content: "[Daemon]\nTheme=nacre\nShowDelay=0\nDeviceTimeout=8\n".into(), mode: 0o644 });
    let mut options = vec!["quiet", "splash", "loglevel=3", "rd.udev.log_level=3", "vt.global_cursor_default=0"];
    if cfg.serial_console {
        options = vec!["splash", "loglevel=4", "console=tty0", "console=ttyS0,115200"];
    }
    if cfg.firewall {
        options.push("lsm=landlock,lockdown,yama,integrity,apparmor,bpf");
    }
    if graphics.nvidia() {
        options.push("nvidia_drm.modeset=1");
    }
    let set = |key: &str, value: &str| chroot("sed", &["-i", &format!("s|^#\\?{key}=.*|{key}={value}|"), "/etc/default/grub"]);
    boot.push(set("GRUB_CMDLINE_LINUX_DEFAULT", &format!("\"{}\"", options.join(" "))));
    boot.push(set("GRUB_TIMEOUT", "0"));
    boot.push(set("GRUB_TIMEOUT_STYLE", "hidden"));
    boot.push(set("GRUB_GFXPAYLOAD_LINUX", "keep"));
    if cfg.encrypt {
        // the partition is named by its identifier, read when this runs
        boot.push(chroot("sh", &["-c", &format!("sed -i \"s|^#\\?GRUB_CMDLINE_LINUX=.*|GRUB_CMDLINE_LINUX=\\\"cryptdevice=UUID=$(blkid -s UUID -o value {}):{MAPPED} root=/dev/mapper/{MAPPED}\\\"|\" /etc/default/grub", layout.root)]));
    }
    boot.push(chroot("mkinitcpio", &["-P"]));
    // GRUB says nothing while it loads: only its two "Loading ..." lines go (other echo lines build the menu)
    boot.push(chroot("sed", &["-i", SILENCE_GRUB, "/etc/grub.d/10_linux"]));
    if uefi {
        let esp = if layout.efi.is_some() { "--efi-directory=/efi" } else { "--efi-directory=/boot" };
        boot.push(chroot("grub-install", &["--target=x86_64-efi", esp, "--bootloader-id=Nacre"]));
        // also where firmware looks when it has forgotten its entries, unless another system's loader is there
        let at = if layout.efi.is_some() { "/efi" } else { "/boot" };
        boot.push(chroot("sh", &["-c", &format!("test -e {at}/EFI/BOOT/BOOTX64.EFI || install -D {at}/EFI/Nacre/grubx64.efi {at}/EFI/BOOT/BOOTX64.EFI")]));
    } else {
        boot.push(chroot("grub-install", &["--target=i386-pc", disk]));
    }
    boot.push(chroot("grub-mkconfig", &["-o", "/boot/grub/grub.cfg"]));
    steps.push(Step { title: "Installing the boot loader".into(), ops: boot });

    // the key helper that pacstrap started inside the new system would keep it busy
    let release = format!("gpgconf --homedir {root}/etc/pacman.d/gnupg --kill all 2>/dev/null; sync; for i in 1 2 3 4 5; do umount -R {root} && exit 0; sleep 2; done; umount -R -l {root}");
    let mut end = vec![run("sh", &["-c", &release])];
    if cfg.encrypt {
        end.push(run("cryptsetup", &["close", "--deferred", MAPPED]));
    }
    steps.push(Step { title: "Finishing".into(), ops: end });
    steps
}

// ---------------------------------------------------------------------------------------------------------------- setup
/// What the first start asks for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub hostname: String,
    pub username: String,
    #[serde(skip_serializing)]
    pub password: String,
    pub timezone: String,
    pub locale: String,
    /// An XKB layout such as "us" or "de".
    pub keyboard: String,
    pub dark: bool,
    pub autologin: bool,
    pub gaming_group: bool,
}

pub fn valid_layout(l: &str) -> bool {
    (2..=8).contains(&l.len()) && l.chars().all(|c| c.is_ascii_lowercase() || c == '_' )
}
/// The console keymap that goes with a graphical layout.
pub fn console_keymap(layout: &str) -> &str {
    match layout {
        "gb" => "uk",
        "br" => "br-abnt2",
        "latam" => "la-latin1",
        "se" => "sv-latin1",
        "no" => "no-latin1",
        "dk" => "dk-latin1",
        "pt" => "pt-latin1",
        "de" => "de-latin1",
        "fr" => "fr-latin9",
        "jp" => "jp106",
        "tr" => "trq",
        "cz" => "cz-lat2",
        "pl" => "pl2",
        "ch" => "de_CH-latin1",
        other => other,
    }
}
/// The user's desktop settings as setup leaves them.
pub fn first_settings(s: &Setup) -> String {
    serde_json::json!({"theme": if s.dark { 1 } else { 0 }, "kb_layouts": [s.keyboard], "dock_version": 1, "look_version": 1}).to_string()
}
impl Setup {
    pub fn validate(&self) -> Result<(), String> {
        valid_hostname(&self.hostname).map_err(String::from)?;
        valid_username(&self.username).map_err(String::from)?;
        valid_password(&self.password, &self.password).map_err(String::from)?;
        valid_timezone(&self.timezone).map_err(String::from)?;
        valid_locale(&self.locale).map_err(String::from)?;
        if !valid_layout(&self.keyboard) {
            return Err("Choose a keyboard layout".into());
        }
        Ok(())
    }
}
/// Is the running system's disk encrypted? (Its start options name the encrypted partition.)
pub fn encrypted(cmdline: &str) -> bool {
    cmdline.split_whitespace().any(|w| w.starts_with("cryptdevice="))
}
/// What finishing setup does to the running system (`root` is "" on a real computer). On an encrypted computer the
/// keyboard used before the disk is unlocked stays as it was when the passphrase was chosen: changing it could lock the
/// owner out.
pub fn setup_plan(s: &Setup, root: &str, encrypted: bool) -> Vec<Step> {
    let u = s.username.as_str();
    let home = format!("/home/{u}");
    let mut ops = vec![
        run("ln", &["-sf", &format!("/usr/share/zoneinfo/{}", s.timezone), &format!("{root}/etc/localtime")]),
        Op::Write { path: "/etc/locale.gen".into(), content: format!("{} UTF-8\n", s.locale), mode: 0o644 },
        run("locale-gen", &[]),
        Op::Write { path: "/etc/locale.conf".into(), content: format!("LANG={}\n", s.locale), mode: 0o644 },
        Op::Write { path: "/etc/hostname".into(), content: format!("{}\n", s.hostname), mode: 0o644 },
        Op::Write { path: "/etc/hosts".into(), content: format!("127.0.0.1 localhost\n::1 localhost\n127.0.1.1 {0}.localdomain {0}\n", s.hostname), mode: 0o644 },
        Op::Write { path: "/etc/X11/xorg.conf.d/00-keyboard.conf".into(), content: format!("Section \"InputClass\"\n    Identifier \"system-keyboard\"\n    MatchIsKeyboard \"on\"\n    Option \"XkbLayout\" \"{}\"\nEndSection\n", s.keyboard), mode: 0o644 },
        run("useradd", &["-m", "-G", "wheel,video,input,audio", "-s", "/bin/bash", u]),
    ];
    if !encrypted {
        ops.insert(0, Op::Write { path: "/etc/vconsole.conf".into(), content: format!("KEYMAP={}\nXKBLAYOUT={}\n", console_keymap(&s.keyboard), s.keyboard), mode: 0o644 });
    }
    ops.push(Op::Run { prog: "chpasswd".into(), args: vec![], chroot: false, stdin: Some(format!("{}:{}\n", u, s.password)), stdout_append: None });
    if s.gaming_group {
        ops.push(run("sh", &["-c", &format!("getent group gamemode >/dev/null && usermod -aG gamemode {u}; true")]));
    }
    ops.push(Op::Write { path: format!("{home}/.config/glass-desktop/settings.json"), content: first_settings(s), mode: 0o644 });
    ops.push(run("chown", &["-R", &format!("{u}:{u}"), &format!("{root}{home}/.config")]));
    ops.push(Op::Write { path: "/etc/sddm.conf.d/10-glass.conf".into(), content: sddm_conf(u, s.autologin), mode: 0o644 });
    // the keys typed at the start (an encrypted disk's passphrase) follow the chosen layout
    ops.push(run("mkinitcpio", &["-P"]));
    // setup is over: the login screen takes it from here
    ops.push(run("rm", &["-f", &format!("{root}/var/lib/nacre/first-boot")]));
    ops.push(run("systemctl", &["disable", "nacre-setup"]));
    ops.push(run("sync", &[]));
    vec![Step { title: "Setting up your computer".into(), ops }]
}

/// Defaults the image maker chose (`/usr/share/nacre/preset.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub hostname: Option<String>,
    pub timezone: Option<String>,
    pub locale: Option<String>,
    pub keyboard: Option<String>,
    pub encrypt: Option<bool>,
    pub autologin: Option<bool>,
    pub login_screen: Option<bool>,
    pub firewall: Option<bool>,
    pub drivers: Option<bool>,
    pub gaming: Option<bool>,
    pub dark: Option<bool>,
    pub extra_packages: Vec<String>,
    pub flatpaks: Vec<String>,
    /// Pacman configuration for installing from the medium.
    pub offline_config: Option<String>,
    /// Folder with `root/` and `skel/` to copy over.
    pub preset_dir: Option<String>,
}
pub const PRESET_FILE: &str = "/usr/share/nacre/preset.json";
impl Preset {
    /// What the medium's maker chose. A package configuration (`pacman-install.conf`) or a folder of files (`preset/`)
    /// lying next to the file is used too.
    pub fn load(path: &Path) -> Preset {
        let mut p: Preset = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if let Some(dir) = path.parent() {
            let beside = |name: &str| Some(dir.join(name)).filter(|f| f.exists()).map(|f| f.to_string_lossy().into_owned());
            p.offline_config = p.offline_config.or_else(|| beside("pacman-install.conf"));
            p.preset_dir = p.preset_dir.or_else(|| beside("preset"));
        }
        p
    }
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
        Config { disk: disk.into(), hostname: "glass-pc".into(), username: "sam".into(), password: "s3cret!".into(), timezone: "Europe/Berlin".into(), autologin: true, firmware: fw, graphics: Graphics::Basic, ..Default::default() }
    }

    /// What a plan writes into a file of the new system.
    fn written(steps: &[Step], path: &str) -> String {
        steps.iter().flat_map(|s| &s.ops).filter_map(|o| match o { Op::Write { path: p, content, .. } if p == path => Some(content.clone()), _ => None }).collect()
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
        assert!(!text.contains("nvidia") && !text.contains("multilib"), "{text}");
        // an older configuration file still loads, with automatic graphics
        let old: Config = serde_json::from_str(r#"{"disk":"/dev/vda","hostname":"a","username":"b","password":"c","timezone":"UTC","locale":"en_US.UTF-8","autologin":false,"firmware":"Uefi"}"#).unwrap();
        assert_eq!((old.graphics, old.gaming, old.encrypt, old.firewall, old.drivers), (Auto, false, false, true, true));
        assert_eq!(old.target, Target::Erase);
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
        assert!(text.contains("sgdisk -n1:0:+1G -t1:ef00") && text.contains("mkfs.fat -F32 -n ESP /dev/vda1") && text.contains("mkfs.ext4 -F -L nacre-root /dev/vda2"));
        assert!(text.contains("mount --mkdir /dev/vda1 /mnt/boot") && text.contains("grub-install --target=x86_64-efi --efi-directory=/boot --bootloader-id=Nacre"));
        assert!(!text.contains("cryptsetup luksFormat") && !text.contains(" encrypt "), "no encryption unless asked");
        // a silent start, the recovery hook, and protections on by default
        let hooks = written(&p, "/etc/mkinitcpio.conf.d/nacre.conf");
        assert!(hooks.contains("udev keyboard") && hooks.contains("block nacre-recovery plymouth filesystems") && !hooks.contains("encrypt"), "{hooks}");
        for want in ["GRUB_TIMEOUT=0", "GRUB_TIMEOUT_STYLE=hidden", "quiet splash", "mkinitcpio -P", "ENABLED=yes", "systemctl enable NetworkManager systemd-timesyncd cups.socket bluetooth ufw apparmor", "lsm=landlock"] {
            assert!(text.contains(want), "{want}\n{text}");
        }
        let with = packages_for(&cfg("/dev/vda", Firmware::Uefi), &pk);
        assert!(["ufw", "apparmor", "arch-audit", "plymouth"].iter().all(|p| with.iter().any(|x| x == p)), "{with:?}");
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
        // the theme travels with the Nacre files and SDDM is enabled in the new system, after the account exists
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
    fn encryption_keeps_the_start_files_outside_and_the_passphrase_secret() {
        let mut c = cfg("/dev/vda", Firmware::Uefi);
        (c.encrypt, c.passphrase) = (true, "correct horse battery".into());
        assert!(c.validate().is_ok());
        let p = plan(&c, &["base".into()], "/mnt");
        let text = describe(&p);
        assert!(!text.contains("correct horse"), "the passphrase is never printed");
        let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s}\n{text}"));
        assert!(at("cryptsetup luksFormat --type luks2 --batch-mode --key-file=- /dev/vda2") < at("cryptsetup open --key-file=- /dev/vda2 nacre-root"));
        assert!(at("cryptsetup open") < at("mkfs.ext4 -F -L nacre-root /dev/mapper/nacre-root"));
        assert!(written(&p, "/etc/mkinitcpio.conf.d/nacre.conf").contains("block nacre-recovery plymouth encrypt filesystems"));
        at("cryptdevice=UUID=$(blkid -s UUID -o value /dev/vda2):nacre-root");
        at("cryptsetup close nacre-root");
        assert!(p.iter().flat_map(|s| &s.ops).filter(|o| matches!(o, Op::Run { stdin: Some(s), .. } if s == "correct horse battery")).count() == 2, "both get it on their input, exactly as typed");
        // BIOS: a boot partition of its own
        let mut b = Config { firmware: Firmware::Bios, ..c.clone() };
        let text = describe(&plan(&b, &[], "/mnt"));
        assert!(text.contains("-c2:nacre-boot") && text.contains("mkfs.ext4 -F -L nacre-boot /dev/vda2") && text.contains("cryptsetup open --key-file=- /dev/vda3") && text.contains("mount --mkdir /dev/vda2 /mnt/boot"), "{text}");
        b.passphrase = "short".into();
        assert!(b.validate().is_err());
        assert!(valid_passphrase("abcdef", "abcdef").is_ok() && valid_passphrase("abcdef", "abcdeg").is_err() && valid_passphrase("ab\ncdef", "ab\ncdef").is_err());
    }

    #[test]
    fn chosen_partitions_are_used_and_others_left_alone() {
        let mut c = cfg("/dev/nvme0n1", Firmware::Uefi);
        // beside another system: its EFI partition is kept, kernels stay on our own partition
        c.target = Target::Partitions { root: "/dev/nvme0n1p5".into(), efi: Some("/dev/nvme0n1p1".into()), boot: None, format_efi: false };
        assert!(c.validate().is_ok());
        let text = describe(&plan(&c, &[], "/mnt"));
        assert!(!text.contains("sgdisk") && !text.contains("wipefs") && !text.contains("mkfs.fat"), "nothing else is touched\n{text}");
        assert!(text.contains("mkfs.ext4 -F -L nacre-root /dev/nvme0n1p5") && text.contains("mount --mkdir /dev/nvme0n1p1 /mnt/efi") && text.contains("--efi-directory=/efi"), "{text}");
        assert!(text.contains("test -e /efi/EFI/BOOT/BOOTX64.EFI ||"), "another system's fallback loader is not replaced");
        // a separate boot partition, and a fresh EFI partition when asked
        c.target = Target::Partitions { root: "/dev/sda3".into(), efi: Some("/dev/sda1".into()), boot: Some("/dev/sda2".into()), format_efi: true };
        let text = describe(&plan(&c, &[], "/mnt"));
        assert!(text.contains("mkfs.fat -F32 -n ESP /dev/sda1") && text.contains("mkfs.ext4 -F -L nacre-boot /dev/sda2") && text.contains("mount --mkdir /dev/sda2 /mnt/boot") && text.contains("mount --mkdir /dev/sda1 /mnt/efi"), "{text}");
        // encrypted beside another system: the EFI partition holds the start files, unformatted
        c.target = Target::Partitions { root: "/dev/sda3".into(), efi: Some("/dev/sda1".into()), boot: None, format_efi: false };
        (c.encrypt, c.passphrase) = (true, "a passphrase".into());
        let text = describe(&plan(&c, &[], "/mnt"));
        assert!(!text.contains("mkfs.fat") && !text.contains("nacre-boot /dev/sda1") && text.contains("mount --mkdir /dev/sda1 /mnt/boot"), "{text}");
        // refusals
        for (t, fw, enc) in [
            (Target::Partitions { root: "/dev/sda1".into(), efi: Some("/dev/sda1".into()), boot: None, format_efi: false }, Firmware::Uefi, false),
            (Target::Partitions { root: "/dev/sda1".into(), efi: None, boot: None, format_efi: false }, Firmware::Uefi, false),
            (Target::Partitions { root: "/dev/sda1".into(), efi: None, boot: None, format_efi: false }, Firmware::Bios, true),
            (Target::Partitions { root: "sda1; rm -rf /".into(), efi: None, boot: None, format_efi: false }, Firmware::Bios, false),
        ] {
            let c = Config { target: t, firmware: fw, encrypt: enc, passphrase: "a passphrase".into(), ..cfg("/dev/sda", fw) };
            assert!(c.validate().is_err(), "{:?}", c.target);
        }
    }

    #[test]
    fn flashing_leaves_setup_for_the_first_start_and_media_work_offline() {
        let mut c = cfg("/dev/vda", Firmware::Uefi);
        c.setup_later = true;
        (c.username, c.password) = (String::new(), String::new());
        c.offline_config = Some("/usr/share/nacre/pacman-offline.conf".into());
        c.preset_dir = Some("/usr/share/nacre/preset".into());
        c.extra_packages = vec!["htop".into(), "-bad".into()];
        c.flatpaks = vec!["org.example.Paint".into()];
        assert!(c.validate().is_err(), "a bad package name is refused");
        c.extra_packages = vec!["htop".into()];
        assert!(c.validate().is_ok(), "{:?}", c.validate());
        let text = describe(&plan(&c, &["base".into()], "/mnt"));
        assert!(!text.contains("useradd") && !text.contains("chpasswd") && !text.contains("[Autologin]"), "{text}");
        for want in ["write /var/lib/nacre/first-boot", "systemctl enable nacre-setup", "systemctl enable sddm", "pacstrap -C /usr/share/nacre/pacman-offline.conf -K /mnt base", "htop", "preset/root/. /mnt/", "preset/skel/. /mnt/etc/skel/", "nacre-flatpaks"] {
            assert!(text.contains(want), "{want}\n{text}");
        }
        assert!(valid_flatpak("org.gimp.GIMP") && !valid_flatpak("gimp") && !valid_flatpak("a.b.c;d"));
        // preset folders with odd names are ignored rather than put into a shell
        c.preset_dir = Some("/tmp/$(id)".into());
        assert!(!describe(&plan(&c, &[], "/mnt")).contains("$(id)"));
        // without the firewall
        c.firewall = false;
        let text = describe(&plan(&c, &[], "/mnt"));
        assert!(!text.contains("ufw") && !text.contains("apparmor"));
    }

    #[test]
    fn setup_makes_the_account_and_hands_over_to_the_login_screen() {
        let s = Setup { hostname: "shore".into(), username: "ada".into(), password: "pearl123".into(), timezone: "Europe/London".into(), locale: "en_GB.UTF-8".into(), keyboard: "gb".into(), dark: true, autologin: false, gaming_group: false };
        assert!(s.validate().is_ok());
        let p = setup_plan(&s, "", false);
        // on an encrypted computer the keyboard that types the passphrase is not changed
        assert!(!describe(&setup_plan(&s, "", true)).contains("/etc/vconsole.conf"));
        assert!(encrypted("root=/dev/mapper/nacre-root cryptdevice=UUID=1:nacre-root") && !encrypted("root=UUID=1 rw"));
        let text = describe(&p);
        assert!(!text.contains("pearl123"), "{text}");
        let at = |x: &str| text.find(x).unwrap_or_else(|| panic!("{x}\n{text}"));
        assert!(at("useradd -m -G wheel,video,input,audio -s /bin/bash ada") < at("chpasswd"));
        assert!(at("chpasswd") < at("rm -f /var/lib/nacre/first-boot"), "only a finished setup ends the first start");
        at("systemctl disable nacre-setup");
        assert!(written(&p, "/etc/vconsole.conf").contains("KEYMAP=uk\nXKBLAYOUT=gb"));
        assert!(written(&p, "/home/ada/.config/glass-desktop/settings.json").contains("\"kb_layouts\":[\"gb\"]"));
        assert!(written(&p, "/etc/sddm.conf.d/10-glass.conf").contains("Current=glass") && !written(&p, "/etc/sddm.conf.d/10-glass.conf").contains("Autologin"));
        assert!(Setup { keyboard: "u s".into(), ..s.clone() }.validate().is_err() && Setup { username: "root".into(), ..s.clone() }.validate().is_err());
        // a preset file is read leniently
        let f = std::env::temp_dir().join(format!("nacre-preset-{}.json", std::process::id()));
        std::fs::write(&f, r#"{"timezone":"Asia/Tokyo","extra_packages":["htop"],"unknown":1}"#).unwrap();
        let pre = Preset::load(&f);
        assert_eq!((pre.timezone.as_deref(), pre.extra_packages.len(), pre.encrypt), (Some("Asia/Tokyo"), 1, None));
        std::fs::remove_file(f).unwrap();
        assert!(Preset::load(Path::new("/nonexistent")).hostname.is_none());
        let dir = std::env::temp_dir().join(format!("nacre-medium-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("preset/skel")).unwrap();
        std::fs::write(dir.join("pacman-install.conf"), "[options]\n").unwrap();
        let m = Preset::load(&dir.join("preset.json"));
        assert!(m.offline_config.unwrap().ends_with("pacman-install.conf") && m.preset_dir.unwrap().ends_with("preset"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_offline_medium_carries_every_choice() {
        let all = offline_packages(&package_list("base\nfirefox"));
        for want in ["base", "firefox", "nvidia-open", "broadcom-wl-dkms", "ufw", "cryptsetup", "qemu-guest-agent"] {
            assert!(all.iter().any(|p| p == want), "{want} missing from {all:?}");
        }
        assert!(all.windows(2).all(|w| w[0] < w[1]));
    }

    /// On a copy of this machine's real GRUB script (when there is one): the messages go and it still parses.
    #[test]
    fn silencing_grub_leaves_its_menu_script_whole() {
        let sample = "  message=x\n  sed \"s/^/$i/\" << EOF\n\techo\t'$(echo \"$message\" | grub_quote)'\n\tlinux\t/vmlinuz\nEOF\n      echo \"menuentry 'x' {\"\n  echo '}'\necho \"$title_correction_code\"\n".to_string();
        for text in [Some(sample), std::fs::read_to_string("/etc/grub.d/10_linux").ok()].into_iter().flatten() {
            let file = std::env::temp_dir().join(format!("nacre-10_linux-{}-{}", std::process::id(), text.len()));
            std::fs::write(&file, &text).unwrap();
            assert!(std::process::Command::new("sed").args(["-i", SILENCE_GRUB]).arg(&file).status().unwrap().success());
            let after = std::fs::read_to_string(&file).unwrap();
            let gone: Vec<&str> = text.lines().filter(|l| !after.lines().any(|a| a == *l)).collect();
            assert!(!gone.is_empty() && gone.iter().all(|l| l.contains("$message")), "{gone:?}");
            assert!(std::process::Command::new("sh").arg("-n").arg(&file).status().unwrap().success(), "still a shell script");
            std::fs::remove_file(file).unwrap();
        }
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
        assert!(text.contains("mkfs.ext4 -F -L nacre-root /dev/nvme0n1p2"));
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
