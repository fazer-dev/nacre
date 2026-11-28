//! What is in this computer, and the packages and services it needs beyond the usual ones.
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hardware {
    /// (vendor, device, class) of every PCI device.
    pub pci: Vec<(u16, u16, u8)>,
    /// The maker and model the firmware reports.
    pub vendor: String,
    pub product: String,
    /// SMBIOS chassis type (laptops: 8, 9, 10, 14, 31, 32).
    pub chassis: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Machine {
    Qemu,
    VirtualBox,
    Vmware,
    HyperV,
    Real,
}

impl Hardware {
    pub fn detect(sys: &Path) -> Hardware {
        let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default().trim().to_string();
        let hex = |s: String| u32::from_str_radix(s.trim_start_matches("0x"), 16).unwrap_or(0);
        let mut pci: Vec<(u16, u16, u8)> = std::fs::read_dir(sys.join("bus/pci/devices"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|d| (hex(read(d.path().join("vendor"))) as u16, hex(read(d.path().join("device"))) as u16, (hex(read(d.path().join("class"))) >> 16) as u8))
            .filter(|d| d.0 != 0)
            .collect();
        pci.sort_unstable();
        Hardware { pci, vendor: read(sys.join("class/dmi/id/sys_vendor")), product: read(sys.join("class/dmi/id/product_name")), chassis: read(sys.join("class/dmi/id/chassis_type")).parse().unwrap_or(0) }
    }
    pub fn laptop(&self) -> bool {
        matches!(self.chassis, 8 | 9 | 10 | 14 | 30 | 31 | 32)
    }
    pub fn machine(&self) -> Machine {
        let (v, p) = (self.vendor.to_lowercase(), self.product.to_lowercase());
        if v.contains("qemu") || p.contains("kvm") || p.contains("standard pc") {
            Machine::Qemu
        } else if v.contains("innotek") || p.contains("virtualbox") {
            Machine::VirtualBox
        } else if v.contains("vmware") {
            Machine::Vmware
        } else if v.contains("microsoft") && p.contains("virtual") {
            Machine::HyperV
        } else {
            Machine::Real
        }
    }
    /// Network chips whose driver is not part of the kernel: Broadcom wireless.
    fn broadcom_wireless(&self) -> bool {
        self.pci.iter().any(|d| d.0 == 0x14e4 && d.2 == 0x02 && matches!(d.1, 0x4311..=0x4365 | 0x43a0..=0x43b1))
    }
    /// Extra packages for what was found, with the reason (shown to the user).
    pub fn packages(&self) -> Vec<(&'static str, &'static str)> {
        let mut v: Vec<(&str, &str)> = vec![];
        match self.machine() {
            Machine::Qemu => v.extend([("qemu-guest-agent", "QEMU virtual machine"), ("spice-vdagent", "QEMU clipboard and screen size")]),
            Machine::VirtualBox => v.push(("virtualbox-guest-utils", "VirtualBox guest")),
            Machine::Vmware => v.push(("open-vm-tools", "VMware guest")),
            Machine::HyperV => v.push(("hyperv", "Hyper-V guest")),
            Machine::Real => {
                v.extend([("sof-firmware", "Sound on newer Intel and AMD computers"), ("alsa-firmware", "Sound card firmware"), ("fwupd", "Firmware updates")]);
            }
        }
        if self.broadcom_wireless() {
            // the driver is built on the computer, against the kernel it runs
            v.extend([("broadcom-wl-dkms", "Broadcom wireless"), ("linux-headers", "Broadcom wireless")]);
        }
        if self.laptop() {
            v.extend([("power-profiles-daemon", "Laptop power modes"), ("upower", "Battery information"), ("iio-sensor-proxy", "Screen rotation and light sensors")]);
        }
        // Thunderbolt / USB4 controllers (Intel device class: system peripheral)
        if self.pci.iter().any(|d| d.0 == 0x8086 && matches!(d.1, 0x15d2 | 0x15d9 | 0x15e8 | 0x15eb | 0x9a1b | 0x9a1d | 0xa73e | 0xa76d)) {
            v.push(("bolt", "Thunderbolt devices"));
        }
        v
    }
    /// Services those packages bring.
    pub fn services(&self) -> Vec<&'static str> {
        let has = |p: &str| self.packages().iter().any(|x| x.0 == p);
        let mut v = vec![];
        for (package, service) in [("qemu-guest-agent", "qemu-guest-agent"), ("virtualbox-guest-utils", "vboxservice"), ("open-vm-tools", "vmtoolsd"), ("hyperv", "hv_kvp_daemon"), ("power-profiles-daemon", "power-profiles-daemon")] {
            // the QEMU agent is started by its device, not enabled
            if has(package) && service != "qemu-guest-agent" {
                v.push(service);
            }
        }
        v
    }
}

/// Every package any computer could get, for an installation medium that works without a network.
pub const ALL_PACKAGES: [&str; 14] = ["bolt", "qemu-guest-agent", "spice-vdagent", "virtualbox-guest-utils", "open-vm-tools", "hyperv", "sof-firmware", "alsa-firmware", "fwupd", "broadcom-wl-dkms", "linux-headers", "power-profiles-daemon", "upower", "iio-sensor-proxy"];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn computers_get_what_they_need() {
        let laptop = Hardware { pci: vec![(0x14e4, 0x43a0, 2), (0x8086, 0x9a1b, 8)], vendor: "Dell Inc.".into(), product: "XPS 13".into(), chassis: 10 };
        let names: Vec<&str> = laptop.packages().iter().map(|p| p.0).collect();
        for want in ["broadcom-wl-dkms", "linux-headers", "sof-firmware", "power-profiles-daemon", "bolt"] {
            assert!(names.contains(&want), "{want} in {names:?}");
        }
        assert!(laptop.services().contains(&"power-profiles-daemon") && laptop.laptop() && laptop.machine() == Machine::Real);
        let vm = Hardware { vendor: "QEMU".into(), product: "Standard PC (Q35 + ICH9, 2009)".into(), chassis: 1, ..Default::default() };
        let names: Vec<&str> = vm.packages().iter().map(|p| p.0).collect();
        assert_eq!(names, ["qemu-guest-agent", "spice-vdagent"]);
        assert!(vm.services().is_empty());
        let desktop = Hardware { vendor: "ASUS".into(), chassis: 3, ..Default::default() };
        assert!(!desktop.packages().iter().any(|p| p.0 == "power-profiles-daemon" || p.0 == "broadcom-wl-dkms"));
        for p in laptop.packages().iter().chain(vm.packages().iter()) {
            assert!(ALL_PACKAGES.contains(&p.0) || p.0 == "bolt", "{} must be on offline media", p.0);
        }
        // an empty /sys is nothing special
        assert_eq!(Hardware::detect(Path::new("/nonexistent")), Hardware::default());
    }
}
