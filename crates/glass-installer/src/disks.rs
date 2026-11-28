//! Disks and partitions: what is there, changes queued up and shown before anything happens (as GParted does), and the
//! commands that carry them out.
use crate::{Op, Step, partition, run, valid_partition};
use std::process::Command;

pub const MIB: u64 = 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub path: String,
    pub number: u32,
    /// Bytes from the start of the disk, and length.
    pub start: u64,
    pub size: u64,
    pub fs: String,
    pub label: String,
    pub kind: String,
    pub mounts: Vec<String>,
    /// Added or formatted by a queued change.
    pub pending: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub path: String,
    pub size: u64,
    pub model: String,
    pub removable: bool,
    pub table: String,
    pub parts: Vec<Part>,
    /// A file system put straight on the disk, with no partitions, and where it is in use.
    pub whole: String,
    pub whole_mounts: Vec<String>,
}
impl Device {
    /// The installation medium itself: never changed.
    pub fn is_live_medium(&self) -> bool {
        self.parts.iter().flat_map(|p| &p.mounts).chain(&self.whole_mounts).any(|m| m.starts_with("/run/archiso") || m.contains("bootmnt"))
    }
}

pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e12 { format!("{:.2} TB", b / 1e12) } else if b >= 1e9 { format!("{:.1} GB", b / 1e9) } else { format!("{:.0} MB", b / 1e6) }
}

/// Parse `lsblk -J -b -o NAME,PATH,SIZE,MODEL,TYPE,RM,RO,MOUNTPOINTS,FSTYPE,LABEL,PARTTYPENAME,PARTN,START,PTTYPE`.
pub fn parse(json: &str) -> Vec<Device> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    let text = |n: &serde_json::Value, k: &str| n.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let number = |n: &serde_json::Value, k: &str| n.get(k).and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
    let flag = |n: &serde_json::Value, k: &str| n.get(k).map(|x| x.as_bool().unwrap_or_else(|| x.as_str() == Some("1") || x.as_u64() == Some(1))).unwrap_or(false);
    let mounts = |n: &serde_json::Value| -> Vec<String> {
        let mut m: Vec<String> = n.get("mountpoints").and_then(|m| m.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        // what is opened inside it (encrypted volumes) counts too
        for c in n.get("children").and_then(|c| c.as_array()).into_iter().flatten() {
            m.extend(c.get("mountpoints").and_then(|m| m.as_array()).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)));
        }
        m
    };
    let mut out = vec![];
    for n in v.get("blockdevices").and_then(|b| b.as_array()).into_iter().flatten() {
        let path = text(n, "path");
        if text(n, "type") != "disk" || flag(n, "ro") || !valid_partition(&path) || path.contains("/dev/loop") || path.contains("/dev/zram") || number(n, "size") < 128 * MIB {
            continue;
        }
        let mut parts: Vec<Part> = n
            .get("children")
            .and_then(|c| c.as_array())
            .into_iter()
            .flatten()
            .filter(|c| text(c, "type") == "part")
            .map(|c| Part { path: text(c, "path"), number: number(c, "partn") as u32, start: number(c, "start") * 512, size: number(c, "size"), fs: text(c, "fstype"), label: text(c, "label"), kind: text(c, "parttypename"), mounts: mounts(c), pending: false })
            .filter(|p| valid_partition(&p.path))
            .collect();
        parts.sort_by_key(|p| p.start);
        let whole = if parts.is_empty() { text(n, "fstype") } else { String::new() };
        let whole_mounts = if parts.is_empty() { mounts(n) } else { vec![] };
        out.push(Device { path, size: number(n, "size"), model: text(n, "model"), removable: flag(n, "rm"), table: text(n, "pttype"), parts, whole, whole_mounts });
    }
    out
}
pub fn list() -> Vec<Device> {
    Command::new("lsblk").args(["-J", "-b", "-o", "NAME,PATH,SIZE,MODEL,TYPE,RM,RO,MOUNTPOINTS,FSTYPE,LABEL,PARTTYPENAME,PARTN,START,PTTYPE"]).output().map(|o| parse(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

/// Unused stretches of a disk: (start, size), whole MiB, ignoring slivers.
pub fn free(d: &Device) -> Vec<(u64, u64)> {
    if !d.whole.is_empty() {
        return vec![];
    }
    // the table needs the first MiB and a little at the end
    let (first, last) = (MIB, (d.size.saturating_sub(MIB) / MIB) * MIB);
    let mut out = vec![];
    let mut at = first;
    for p in &d.parts {
        if p.start > at && p.start - at >= 8 * MIB {
            out.push((at, p.start - at));
        }
        at = at.max((p.start + p.size).div_ceil(MIB) * MIB);
    }
    if last > at && last - at >= 8 * MIB {
        out.push((at, last - at));
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fs {
    Ext4,
    Efi,
    Fat32,
    Exfat,
    Ntfs,
    Btrfs,
    Swap,
}
impl Fs {
    pub const ALL: [Fs; 7] = [Fs::Ext4, Fs::Efi, Fs::Fat32, Fs::Exfat, Fs::Ntfs, Fs::Btrfs, Fs::Swap];
    pub fn label(self) -> &'static str {
        match self {
            Fs::Ext4 => "ext4 (Linux)",
            Fs::Efi => "EFI system",
            Fs::Fat32 => "FAT32",
            Fs::Exfat => "exFAT",
            Fs::Ntfs => "NTFS (Windows)",
            Fs::Btrfs => "Btrfs",
            Fs::Swap => "Swap",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Fs::Ext4 => "ext4",
            Fs::Efi | Fs::Fat32 => "vfat",
            Fs::Exfat => "exfat",
            Fs::Ntfs => "ntfs",
            Fs::Btrfs => "btrfs",
            Fs::Swap => "swap",
        }
    }
    /// The partition type code `sgdisk` knows.
    fn code(self) -> &'static str {
        match self {
            Fs::Efi => "ef00",
            Fs::Swap => "8200",
            Fs::Exfat | Fs::Ntfs | Fs::Fat32 => "0700",
            _ => "8300",
        }
    }
    fn make(self, path: &str) -> Op {
        match self {
            Fs::Ext4 => run("mkfs.ext4", &["-F", path]),
            Fs::Efi | Fs::Fat32 => run("mkfs.fat", &["-F32", path]),
            Fs::Exfat => run("mkfs.exfat", &[path]),
            Fs::Ntfs => run("mkfs.ntfs", &["-f", path]),
            Fs::Btrfs => run("mkfs.btrfs", &["-f", path]),
            Fs::Swap => run("mkswap", &[path]),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// A fresh, empty partition table (everything on the disk is lost).
    NewTable(String),
    Delete { disk: String, number: u32 },
    Create { disk: String, number: u32, start: u64, size: u64, fs: Fs },
    Format { path: String, fs: Fs },
}
impl Change {
    pub fn text(&self) -> String {
        match self {
            Change::NewTable(d) => format!("Erase {d} and make an empty partition table"),
            Change::Delete { disk, number } => format!("Delete {}", partition(disk, *number)),
            Change::Create { disk, number, size, fs, .. } => format!("Create {} ({}, {})", partition(disk, *number), size_text(*size), fs.label()),
            Change::Format { path, fs } => format!("Format {path} as {}", fs.label()),
        }
    }
    /// The commands that carry it out.
    pub fn ops(&self) -> Vec<Op> {
        let settle = |disk: &str| vec![run("partprobe", &[disk]), run("udevadm", &["settle"])];
        match self {
            Change::NewTable(d) => [vec![run("wipefs", &["--all", d]), run("sgdisk", &["--zap-all", d]), run("sgdisk", &["--clear", d])], settle(d)].concat(),
            Change::Delete { disk, number } => [vec![run("wipefs", &["--all", &partition(disk, *number)]), run("sgdisk", &[&format!("--delete={number}"), disk])], settle(disk)].concat(),
            Change::Create { disk, number, start, size, fs } => {
                let (first, last) = (start / 512, (start + size) / 512 - 1);
                let mut ops = vec![run("sgdisk", &[&format!("--new={number}:{first}:{last}"), &format!("--typecode={number}:{}", fs.code()), disk])];
                ops.extend(settle(disk));
                let path = partition(disk, *number);
                ops.push(run("wipefs", &["--all", &path]));
                ops.push(fs.make(&path));
                ops
            }
            Change::Format { path, fs } => vec![run("wipefs", &["--all", path]), fs.make(path)],
        }
    }
}

/// The disks as they will be once the queued changes are made.
pub fn preview(devices: &[Device], changes: &[Change]) -> Vec<Device> {
    let mut v = devices.to_vec();
    for c in changes {
        match c {
            Change::NewTable(disk) => {
                if let Some(d) = v.iter_mut().find(|d| &d.path == disk) {
                    d.parts.clear();
                    d.table = "gpt".into();
                    d.whole.clear();
                    d.whole_mounts.clear();
                }
            }
            Change::Delete { disk, number } => {
                if let Some(d) = v.iter_mut().find(|d| &d.path == disk) {
                    d.parts.retain(|p| p.number != *number);
                }
            }
            Change::Create { disk, number, start, size, fs } => {
                if let Some(d) = v.iter_mut().find(|d| &d.path == disk) {
                    d.parts.push(Part { path: partition(disk, *number), number: *number, start: *start, size: *size, fs: fs.name().into(), kind: if *fs == Fs::Efi { "EFI System".into() } else { String::new() }, pending: true, ..Default::default() });
                    d.parts.sort_by_key(|p| p.start);
                }
            }
            Change::Format { path, fs } => {
                if let Some(p) = v.iter_mut().flat_map(|d| d.parts.iter_mut()).find(|p| &p.path == path) {
                    (p.fs, p.label, p.pending) = (fs.name().into(), String::new(), true);
                    if *fs == Fs::Efi {
                        p.kind = "EFI System".into();
                    }
                }
            }
        }
    }
    v
}
/// Why a change cannot be queued, if it cannot.
pub fn refused(devices: &[Device], c: &Change) -> Option<String> {
    let disk = match c {
        Change::NewTable(d) | Change::Delete { disk: d, .. } | Change::Create { disk: d, .. } => devices.iter().find(|x| &x.path == d),
        Change::Format { path, .. } => devices.iter().find(|x| x.parts.iter().any(|p| &p.path == path)),
    };
    let Some(d) = disk else { return Some("That disk is no longer there".into()) };
    if d.is_live_medium() {
        return Some("This is the medium Nacre is running from; it is left alone".into());
    }
    let busy = |p: &Part| (!p.mounts.is_empty()).then(|| format!("{} is in use ({}): unmount it first", p.path, p.mounts.join(", ")));
    match c {
        Change::NewTable(_) => d.parts.iter().find_map(busy).or_else(|| (!d.whole_mounts.is_empty()).then(|| format!("{} is in use ({}): unmount it first", d.path, d.whole_mounts.join(", ")))),
        Change::Delete { number, .. } => d.parts.iter().find(|p| p.number == *number).map_or_else(|| Some("There is no such partition".into()), busy),
        Change::Create { start, size, number, .. } => {
            if d.table != "gpt" {
                return Some("The disk needs a new (GPT) partition table first".into());
            }
            if d.parts.iter().any(|p| p.number == *number) || !free(d).iter().any(|f| *start >= f.0 && start + size <= f.0 + f.1) || *size < 8 * MIB {
                return Some("There is no room for that".into());
            }
            None
        }
        Change::Format { path, .. } => d.parts.iter().find(|p| &p.path == path).and_then(busy),
    }
}
/// The smallest unused partition number.
pub fn next_number(d: &Device) -> u32 {
    (1..).find(|n| !d.parts.iter().any(|p| p.number == *n)).unwrap_or(1)
}
/// The queued changes as steps for the installer's runner.
pub fn steps(changes: &[Change]) -> Vec<Step> {
    changes.iter().map(|c| Step { title: c.text(), ops: c.ops() }).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn sample() -> Vec<Device> {
        parse(r#"{"blockdevices":[
          {"name":"nvme0n1","path":"/dev/nvme0n1","size":256060514304,"model":"Fast SSD","type":"disk","rm":false,"ro":false,"mountpoints":[null],"pttype":"gpt","children":[
            {"name":"p1","path":"/dev/nvme0n1p1","size":104857600,"type":"part","fstype":"vfat","label":"SYSTEM","parttypename":"EFI System","partn":1,"start":2048,"mountpoints":[null]},
            {"name":"p3","path":"/dev/nvme0n1p3","size":128849018880,"type":"part","fstype":"ntfs","label":"Windows","parttypename":"Microsoft basic data","partn":3,"start":239616,"mountpoints":[null]}]},
          {"name":"sda","path":"/dev/sda","size":32000000000,"model":"Stick","type":"disk","rm":true,"ro":false,"mountpoints":[null],"pttype":"dos","children":[
            {"name":"sda1","path":"/dev/sda1","size":900000000,"type":"part","fstype":"iso9660","partn":1,"start":64,"mountpoints":["/run/archiso/bootmnt"]}]},
          {"name":"loop0","path":"/dev/loop0","size":900000000,"type":"loop","ro":true}]}"#)
    }
    #[test]
    fn disks_are_read_and_free_space_found() {
        let d = sample();
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].parts.len(), d[0].parts[0].start, d[0].parts[1].fs.as_str()), (2, MIB, "ntfs"));
        assert!(d[1].is_live_medium() && !d[0].is_live_medium());
        let f = free(&d[0]);
        // a gap between the two, and the rest of the disk
        assert_eq!(f.len(), 2, "{f:?}");
        assert!(f[0].1 >= 8 * MIB && f[1].1 > 100_000_000_000 && f[1].0 + f[1].1 <= d[0].size);
        assert_eq!(next_number(&d[0]), 2);
    }
    #[test]
    fn a_disk_without_partitions_is_not_called_free() {
        let d = parse(r#"{"blockdevices":[{"path":"/dev/sdb","size":8000000000,"type":"disk","fstype":"ext4","mountpoints":["/mnt/stick"]},{"path":"/dev/sdc","size":8000000000,"type":"disk"}]}"#);
        assert_eq!((d[0].whole.as_str(), free(&d[0]).len(), free(&d[1]).len()), ("ext4", 0, 1));
        assert!(refused(&d, &Change::NewTable("/dev/sdb".into())).unwrap().contains("unmount it first"));
        assert!(preview(&d, &[Change::NewTable("/dev/sdb".into())])[0].whole.is_empty());
    }

    #[test]
    fn changes_are_previewed_checked_and_turned_into_commands() {
        let d = sample();
        let gap = free(&d[0])[1];
        let make = Change::Create { disk: "/dev/nvme0n1".into(), number: 2, start: gap.0, size: 60_000 * MIB, fs: Fs::Ext4 };
        assert_eq!(refused(&d, &make), None);
        let after = preview(&d, &[make.clone()]);
        assert_eq!(after[0].parts.len(), 3);
        assert!(after[0].parts[2].pending && after[0].parts[2].path == "/dev/nvme0n1p2");
        assert!(free(&after[0])[1].1 < gap.1);
        // not twice into the same place
        assert!(refused(&after, &make).is_some());
        assert!(refused(&d, &Change::NewTable("/dev/sda".into())).unwrap().contains("running from"));
        assert!(refused(&d, &Change::Create { disk: "/dev/nvme0n1".into(), number: 2, start: MIB, size: 50 * MIB, fs: Fs::Ext4 }).is_some(), "occupied");
        let text = crate::describe(&steps(&[make, Change::Delete { disk: "/dev/nvme0n1".into(), number: 3 }, Change::Format { path: "/dev/nvme0n1p1".into(), fs: Fs::Efi }]));
        assert!(text.contains(&format!("sgdisk --new=2:{}:{} --typecode=2:8300 /dev/nvme0n1", gap.0 / 512, (gap.0 + 60_000 * MIB) / 512 - 1)), "{text}");
        assert!(text.contains("mkfs.ext4 -F /dev/nvme0n1p2") && text.contains("sgdisk --delete=3 /dev/nvme0n1") && text.contains("mkfs.fat -F32 /dev/nvme0n1p1"));
        assert_eq!(preview(&d, &[Change::NewTable("/dev/nvme0n1".into())])[0].parts.len(), 0);
    }
}
