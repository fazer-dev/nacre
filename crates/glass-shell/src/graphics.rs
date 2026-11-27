//! What the graphics hardware and its drivers are, and whether this computer is ready for games. Everything is read
//! from files (nothing is run or changed), under a root folder that tests replace.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub name: String,
    pub vendor: u16,
    pub driver: String,
    /// PCI address, e.g. 0000:01:00.0
    pub address: String,
}
pub const NVIDIA: u16 = 0x10de;
pub const AMD: u16 = 0x1002;
pub const INTEL: u16 = 0x8086;

/// A readiness check: `ok` is None when it is only information.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub label: &'static str,
    pub ok: Option<bool>,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub cards: Vec<Card>,
    pub driver: Vec<Check>,
    pub games: Vec<Check>,
    pub nvidia_settings: bool,
}

pub struct Roots {
    pub system: PathBuf,
    pub home: PathBuf,
}
impl Default for Roots {
    fn default() -> Roots {
        Roots { system: "/".into(), home: std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into()) }
    }
}
impl Roots {
    fn at(&self, p: &str) -> PathBuf {
        self.system.join(p)
    }
    fn read(&self, p: &str) -> Option<String> {
        std::fs::read_to_string(self.at(p)).ok().map(|s| s.trim().to_string())
    }
    fn has(&self, p: &str) -> bool {
        self.at(p).exists()
    }
}

/// The marketing name from the PCI id list ("GA106 [GeForce RTX 3060]" becomes "GeForce RTX 3060").
fn device_name(ids: &str, vendor: u16, device: u16) -> Option<String> {
    let mut inside = false;
    for line in ids.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            inside = line.starts_with(&format!("{vendor:04x} "));
        } else if inside && !line.starts_with("\t\t") {
            if let Some(name) = line[1..].strip_prefix(&format!("{device:04x} ")) {
                let name = name.trim();
                let short = name.rsplit_once('[').and_then(|(_, n)| n.strip_suffix(']')).unwrap_or(name);
                return Some(short.to_string());
            }
        }
    }
    None
}

/// The graphics cards, in card order.
pub fn cards(r: &Roots) -> Vec<Card> {
    let Ok(dir) = std::fs::read_dir(r.at("sys/class/drm")) else { return vec![] };
    let mut names: Vec<String> = dir.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.strip_prefix("card").is_some_and(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()))).collect();
    names.sort_by_key(|n| n[4..].parse::<u32>().unwrap_or(0));
    let ids = ["usr/share/hwdata/pci.ids", "usr/share/misc/pci.ids"].iter().find_map(|p| r.read(p)).unwrap_or_default();
    let mut out = vec![];
    for n in names {
        let dev = r.at(&format!("sys/class/drm/{n}/device"));
        let hex = |f: &str| std::fs::read_to_string(dev.join(f)).ok().and_then(|s| u16::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok());
        let (Some(vendor), Some(device)) = (hex("vendor"), hex("device")) else { continue };
        let driver = std::fs::read_link(dev.join("driver")).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
        let address = std::fs::canonicalize(&dev).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
        let maker = match vendor {
            NVIDIA => "NVIDIA",
            AMD => "AMD",
            INTEL => "Intel",
            0x1af4 => "Virtual machine",
            _ => "Graphics card",
        };
        let name = device_name(&ids, vendor, device).map_or_else(|| format!("{maker} ({vendor:04x}:{device:04x})"), |d| format!("{maker} {d}"));
        out.push(Card { name, vendor, driver, address });
    }
    out
}

fn check(label: &'static str, ok: bool, good: impl Into<String>, bad: impl Into<String>) -> Check {
    Check { label, ok: Some(ok), detail: if ok { good.into() } else { bad.into() } }
}

fn driver_checks(r: &Roots, cards: &[Card]) -> Vec<Check> {
    let mut out = vec![];
    if cards.is_empty() {
        return vec![check("Graphics card", false, "", "None was found")];
    }
    let vendors: Vec<u16> = {
        let mut v: Vec<u16> = cards.iter().map(|c| c.vendor).collect();
        v.sort();
        v.dedup();
        v
    };
    let nvidia = cards.iter().find(|c| c.vendor == NVIDIA);
    if let Some(card) = nvidia {
        if card.driver == "nvidia" {
            let loaded = r.read("sys/module/nvidia/version").unwrap_or_default();
            // after a driver update the old module stays loaded until a restart, and programs cannot use the card
            let matching = loaded.is_empty() || r.has(&format!("usr/lib/libGLX_nvidia.so.{loaded}"));
            out.push(check("NVIDIA driver", matching, format!("Version {loaded}"), format!("The loaded driver ({loaded}) is not the installed one: restart the computer")));
            let modeset = r.read("sys/module/nvidia_drm/parameters/modeset").is_some_and(|v| v == "Y");
            out.push(check("Kernel mode setting", modeset, "On", "Off: add nvidia_drm.modeset=1 to the kernel options"));
        } else {
            out.push(Check { label: "NVIDIA driver", ok: Some(false), detail: format!("Using \"{}\": games need NVIDIA's driver (package nvidia-open)", if card.driver.is_empty() { "no driver" } else { &card.driver }) });
        }
    }
    let icds: Vec<String> = ["usr/share/vulkan/icd.d", "etc/vulkan/icd.d"].iter().filter_map(|d| std::fs::read_dir(r.at(d)).ok()).flatten().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().to_ascii_lowercase()).collect();
    let (mut vulkan_missing, mut lib32_missing) = (vec![], vec![]);
    for v in &vendors {
        let (maker, icd, lib32, package) = match *v {
            NVIDIA => ("NVIDIA", "nvidia", "usr/lib32/libGLX_nvidia.so.0", "lib32-nvidia-utils"),
            AMD => ("AMD", "radeon", "usr/lib32/libvulkan_radeon.so", "lib32-vulkan-radeon"),
            INTEL => ("Intel", "intel", "usr/lib32/libvulkan_intel.so", "lib32-vulkan-intel"),
            _ => continue,
        };
        if !icds.iter().any(|f| f.starts_with(icd)) {
            vulkan_missing.push(maker.to_string());
        }
        if !r.has(lib32) || !r.has("usr/lib32/libvulkan.so.1") {
            lib32_missing.push(package);
        }
    }
    out.push(check("Vulkan", vulkan_missing.is_empty(), "Installed", format!("Missing for {}", vulkan_missing.join(" and "))));
    let multilib = r.read("etc/pacman.conf").is_none_or(|t| t.lines().any(|l| l.trim() == "[multilib]"));
    let detail = if multilib { format!("Missing: install {}", lib32_missing.join(", ")) } else { "Off: enable [multilib] in /etc/pacman.conf first".into() };
    out.push(check("32-bit graphics libraries", lib32_missing.is_empty(), "Installed", detail));
    out
}

/// Steam's library folders.
fn libraries(r: &Roots) -> Vec<PathBuf> {
    let roots = [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"];
    let mut out: Vec<PathBuf> = vec![];
    for root in roots.iter().map(|p| r.home.join(p)) {
        let apps = root.join("steamapps");
        if !apps.is_dir() {
            continue;
        }
        let mut add = |p: PathBuf| {
            let real = std::fs::canonicalize(&p).unwrap_or(p);
            if !out.contains(&real) {
                out.push(real);
            }
        };
        add(apps.clone());
        if let Ok(t) = std::fs::read_to_string(apps.join("libraryfolders.vdf")) {
            for line in t.lines() {
                let mut q = line.split('"');
                if let (Some(_), Some("path"), Some(_), Some(path)) = (q.next(), q.next(), q.next(), q.next()) {
                    add(Path::new(&path.replace("\\\\", "\\")).join("steamapps"));
                }
            }
        }
    }
    out
}
/// Is a Steam game of this name installed in any library?
fn installed_game(libraries: &[PathBuf], name: &str) -> bool {
    libraries.iter().filter_map(|l| std::fs::read_dir(l).ok()).flatten().filter_map(Result::ok).any(|e| {
        let file = e.file_name().to_string_lossy().into_owned();
        file.starts_with("appmanifest_") && file.ends_with(".acf") && std::fs::read_to_string(e.path()).is_ok_and(|t| t.lines().any(|l| l.split('"').nth(1) == Some("name") && l.split('"').nth(3).is_some_and(|n| n.eq_ignore_ascii_case(name))))
    })
}

fn game_checks(r: &Roots) -> Vec<Check> {
    let libs = libraries(r);
    let steam = r.has("usr/bin/steam") || !libs.is_empty();
    let mut protons: Vec<String> = libs
        .iter()
        .map(|l| l.join("common"))
        .chain([".local/share/Steam/compatibilitytools.d", ".steam/steam/compatibilitytools.d"].iter().map(|p| r.home.join(p)))
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("Proton"))
        .collect();
    protons.sort();
    protons.dedup();
    let experimental = protons.iter().any(|p| p.contains("Experimental"));
    let finals = installed_game(&libs, "THE FINALS");
    let maps = r.read("proc/sys/vm/max_map_count").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    vec![
        check("Steam", steam, "Installed", "Not installed (package steam)"),
        check("Proton", !protons.is_empty(), protons.join(", "), "None yet: Steam installs it for the first Windows game"),
        Check {
            label: "THE FINALS",
            ok: finals.then_some(experimental),
            // as reported in November 2026; the studio does not officially support Linux
            detail: match (finals, experimental) {
                (false, _) => "Not installed. Reported to run through Proton Experimental".into(),
                (true, true) => "Installed. Select Proton Experimental in its Steam properties".into(),
                (true, false) => "Installed. It needs Proton Experimental: choose it in Steam".into(),
            },
        },
        check("Fast thread sync (ntsync)", r.has("dev/ntsync"), "Available", "Not loaded (kernel module ntsync)"),
        check("Memory map limit", maps >= 1_048_576, format!("{maps}"), format!("{maps}: some games need vm.max_map_count of 1048576")),
        check("GameMode", r.has("usr/bin/gamemoderun"), "Installed (launch option: gamemoderun %command%)", "Not installed (packages gamemode, lib32-gamemode)"),
    ]
}

pub fn report(r: &Roots) -> Report {
    let cards = cards(r);
    Report { driver: driver_checks(r, &cards), games: game_checks(r), nvidia_settings: r.has("usr/bin/nvidia-settings") && cards.iter().any(|c| c.vendor == NVIDIA), cards }
}

/// A program line that starts `argv` on the second graphics card (NVIDIA beside Intel or AMD, or two of one make).
pub fn on_other_card(argv: &[String]) -> Vec<String> {
    let mut out: Vec<String> = ["env", "DRI_PRIME=1", "__NV_PRIME_RENDER_OFFLOAD=1", "__GLX_VENDOR_LIBRARY_NAME=nvidia", "__VK_LAYER_NV_optimus=NVIDIA_only"].iter().map(|s| s.to_string()).collect();
    out.extend(argv.iter().cloned());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(PathBuf);
    impl Fake {
        fn new(tag: &str) -> Fake {
            let d = std::env::temp_dir().join(format!("glass-graphics-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Fake(d)
        }
        fn put(&self, p: &str, text: &str) {
            let p = self.0.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        fn card(&self, n: u32, vendor: &str, device: &str, driver: &str) {
            let dev = self.0.join(format!("sys/devices/pci/0000:0{n}:00.0"));
            std::fs::create_dir_all(&dev).unwrap();
            std::fs::write(dev.join("vendor"), vendor).unwrap();
            std::fs::write(dev.join("device"), device).unwrap();
            std::os::unix::fs::symlink(format!("/drivers/{driver}"), dev.join("driver")).unwrap();
            let card = self.0.join(format!("sys/class/drm/card{n}"));
            std::fs::create_dir_all(&card).unwrap();
            std::os::unix::fs::symlink(&dev, card.join("device")).unwrap();
            std::fs::create_dir_all(self.0.join(format!("sys/class/drm/card{n}-HDMI-A-1"))).unwrap();
        }
        fn roots(&self) -> Roots {
            Roots { system: self.0.clone(), home: self.0.join("home") }
        }
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn find<'a>(v: &'a [Check], label: &str) -> &'a Check {
        v.iter().find(|c| c.label == label).unwrap_or_else(|| panic!("no check {label}: {v:?}"))
    }

    #[test]
    fn a_ready_nvidia_gaming_computer() {
        let f = Fake::new("ready");
        f.card(1, "0x10de\n", "0x2504\n", "nvidia");
        f.put("usr/share/hwdata/pci.ids", "# list\n10de  NVIDIA Corporation\n\t2504  GA106 [GeForce RTX 3060]\n\t\t103c 8903  Subsystem [Wrong]\n1002  AMD\n\t2504  Other\n");
        f.put("sys/module/nvidia/version", "620.73.04\n");
        f.put("sys/module/nvidia_drm/parameters/modeset", "Y\n");
        for p in ["usr/lib/libGLX_nvidia.so.620.73.04", "usr/lib32/libGLX_nvidia.so.0", "usr/lib32/libvulkan.so.1", "usr/share/vulkan/icd.d/nvidia_icd.json", "usr/bin/steam", "usr/bin/gamemoderun", "usr/bin/nvidia-settings", "dev/ntsync"] {
            f.put(p, "");
        }
        f.put("etc/pacman.conf", "[core]\n[multilib]\nInclude = x\n");
        f.put("proc/sys/vm/max_map_count", "1048576\n");
        let apps = "home/.local/share/Steam/steamapps";
        let other = f.0.join("games");
        f.put(&format!("{apps}/libraryfolders.vdf"), &format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n", other.display()));
        f.put("games/steamapps/appmanifest_1.acf", "\"AppState\"\n{\n\t\"appid\"\t\t\"1\"\n\t\"name\"\t\t\"THE FINALS\"\n}\n");
        std::fs::create_dir_all(f.0.join(apps).join("common/Proton - Experimental")).unwrap();
        let r = report(&f.roots());
        assert_eq!(r.cards, [Card { name: "NVIDIA GeForce RTX 3060".into(), vendor: NVIDIA, driver: "nvidia".into(), address: "0000:01:00.0".into() }]);
        assert!(r.driver.iter().chain(&r.games).all(|c| c.ok == Some(true)), "{r:#?}");
        assert!(r.nvidia_settings);
        assert!(find(&r.games, "THE FINALS").detail.contains("Proton Experimental"));
    }

    /// What this computer reports (reads only). `cargo test -p glass-shell --lib -- --ignored live_graphics --nocapture`
    #[test]
    #[ignore = "reads this computer"]
    fn live_graphics_report() {
        let r = report(&Roots::default());
        for c in &r.cards {
            println!("card: {} ({})", c.name, c.driver);
        }
        for c in r.driver.iter().chain(&r.games) {
            println!("{:?} {}: {}", c.ok, c.label, c.detail);
        }
        assert!(!r.driver.is_empty() && !r.games.is_empty());
    }

    #[test]
    fn what_is_missing_is_said() {
        let f = Fake::new("missing");
        f.card(0, "0x8086", "0x1234", "i915");
        f.card(1, "0x10de", "0x2504", "nvidia");
        f.put("sys/module/nvidia/version", "615.1");
        f.put("usr/lib/libGLX_nvidia.so.620.73", "");
        f.put("sys/module/nvidia_drm/parameters/modeset", "N");
        f.put("etc/pacman.conf", "#[multilib]\n");
        f.put("proc/sys/vm/max_map_count", "65530");
        let r = report(&f.roots());
        assert_eq!(r.cards.len(), 2);
        assert!(r.cards[0].name.starts_with("Intel (8086:1234)"));
        assert!(find(&r.driver, "NVIDIA driver").detail.contains("restart"));
        assert_eq!(find(&r.driver, "Kernel mode setting").ok, Some(false));
        assert!(find(&r.driver, "Vulkan").detail.contains("NVIDIA and Intel") || find(&r.driver, "Vulkan").detail.contains("Intel and NVIDIA"));
        assert!(find(&r.driver, "32-bit graphics libraries").detail.contains("multilib"));
        assert!(r.games.iter().filter(|c| c.label != "THE FINALS").all(|c| c.ok == Some(false)), "{r:#?}");
        assert_eq!(find(&r.games, "THE FINALS").ok, None);
        // nouveau is not enough for games
        let g = Fake::new("nouveau");
        g.card(0, "0x10de", "0x2504", "nouveau");
        assert!(find(&report(&g.roots()).driver, "NVIDIA driver").detail.contains("nouveau"));
        assert!(report(&Fake::new("none").roots()).driver[0].detail.contains("None"));
        assert_eq!(on_other_card(&["steam".into()]).last().unwrap(), "steam");
    }
}
