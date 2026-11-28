//! Disks and removable media: listed with `lsblk`, mounted, unmounted and ejected with `udisksctl` (the system asks
//! for permission where needed).
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    /// "/dev/sdb1"
    pub device: String,
    /// The whole disk it is on, e.g. "/dev/sdb" (for powering off).
    pub disk: String,
    pub label: String,
    pub size: u64,
    pub fstype: String,
    pub mounted: Option<PathBuf>,
    /// A stick, card or disc that can be taken out.
    pub removable: bool,
    /// The file system's identifier, which stays the same wherever it is plugged in.
    pub uuid: String,
}
impl Drive {
    /// What a choice about this drive is remembered under.
    pub fn id(&self) -> String {
        if self.uuid.is_empty() { format!("{}|{}|{}", self.label, self.fstype, self.size) } else { self.uuid.clone() }
    }
}

/// "32.0 GB"
pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e12 { format!("{:.2} TB", b / 1e12) } else if b >= 1e9 { format!("{:.1} GB", b / 1e9) } else { format!("{:.0} MB", b / 1e6) }
}

/// File systems worth showing, from `lsblk -J -b -o NAME,PATH,LABEL,FSTYPE,SIZE,MOUNTPOINT,RM,TRAN,TYPE,MODEL,UUID`.
/// Removable means removable media or a USB or memory-card connection. (An internal SATA disk that merely allows hot
/// plugging is not offered for ejecting.)
pub fn parse(json: &str) -> Vec<Drive> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    let mut out = vec![];
    fn walk(v: &serde_json::Value, disk: &str, removable: bool, model: &str, out: &mut Vec<Drive>) {
        let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let flag = |k: &str| v.get(k).is_some_and(|x| x.as_bool() == Some(true) || x.as_str() == Some("1"));
        let path = text("path");
        let disk = if disk.is_empty() { path.clone() } else { disk.to_string() };
        let removable = removable || flag("rm") || matches!(text("tran").as_str(), "usb" | "mmc");
        let model = if text("model").is_empty() { model.to_string() } else { text("model").trim().to_string() };
        let fstype = text("fstype");
        let mounted = Some(text("mountpoint")).filter(|m| m.starts_with('/'));
        let size = v.get("size").and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
        // the system's own parts are not drives to browse
        let system = mounted.as_deref().is_some_and(|m| m == "/" || ["/boot", "/efi", "/home", "/var", "/nix", "/run/archiso"].iter().any(|p| m == *p || m.starts_with(&format!("{p}/"))));
        let usable = !fstype.is_empty() && !["swap", "crypto_LUKS", "LVM2_member", "linux_raid_member", "squashfs"].contains(&fstype.as_str());
        // small unmounted FAT partitions are firmware partitions
        let firmware = !removable && mounted.is_none() && fstype == "vfat" && size < 2 << 30;
        if usable && !system && !firmware && text("type") != "loop" {
            let label = Some(text("label")).filter(|l| !l.is_empty()).unwrap_or_else(|| if model.is_empty() { format!("{} disk", size_text(size)) } else { model.clone() });
            out.push(Drive { device: path.clone(), disk: disk.clone(), label, size, fstype, mounted: mounted.map(PathBuf::from), removable, uuid: text("uuid") });
        }
        for c in v.get("children").and_then(|c| c.as_array()).into_iter().flatten() {
            walk(c, &disk, removable, &model, out);
        }
    }
    for d in v.get("blockdevices").and_then(|d| d.as_array()).into_iter().flatten() {
        walk(d, "", false, "", &mut out);
    }
    out
}

pub fn list() -> Vec<Drive> {
    let o = Command::new("lsblk").args(["-J", "-b", "-o", "NAME,PATH,LABEL,FSTYPE,SIZE,MOUNTPOINT,RM,TRAN,TYPE,MODEL,UUID"]).stdin(Stdio::null()).output();
    o.ok().filter(|o| o.status.success()).map(|o| parse(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

fn udisks(args: &[&str]) -> Result<String, String> {
    let o = Command::new("udisksctl").args(args).arg("--no-user-interaction").stdin(Stdio::null()).output().map_err(|e| format!("udisksctl: {e}"))?;
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).into_owned());
    }
    // ask again, letting the session's authentication dialog appear
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    if err.contains("NotAuthorized") {
        let o = Command::new("udisksctl").args(args).stdin(Stdio::null()).output().map_err(|e| format!("udisksctl: {e}"))?;
        if o.status.success() {
            return Ok(String::from_utf8_lossy(&o.stdout).into_owned());
        }
        return Err(friendly(&String::from_utf8_lossy(&o.stderr)));
    }
    Err(friendly(&err))
}
fn friendly(e: &str) -> String {
    if e.contains("DeviceBusy") || e.contains("target is busy") {
        "The drive is in use: close the files open on it first".into()
    } else if e.contains("NotAuthorized") {
        "You are not allowed to do that".into()
    } else {
        e.lines().last().unwrap_or("it failed").rsplit("Error.").next().unwrap_or("it failed").trim().chars().take(160).collect()
    }
}
/// The folder `udisksctl mount` reports ("Mounted /dev/sdb1 at /run/media/me/STICK").
pub fn mounted_at(output: &str) -> Option<PathBuf> {
    output.lines().find_map(|l| l.split_once(" at ").map(|(_, p)| PathBuf::from(p.trim().trim_end_matches('.'))))
}
pub fn mount(d: &Drive) -> Result<PathBuf, String> {
    let out = udisks(&["mount", "-b", &d.device])?;
    mounted_at(&out).ok_or_else(|| "Mounted, but the folder is unknown".into())
}
pub fn unmount(d: &Drive) -> Result<(), String> {
    udisks(&["unmount", "-b", &d.device]).map(|_| ())
}
/// Unmount, then power the disk down so it can be pulled out.
pub fn eject(d: &Drive) -> Result<(), String> {
    if d.mounted.is_some() {
        unmount(d)?;
    }
    udisks(&["power-off", "-b", &d.disk]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lsblk_shows_data_disks_and_sticks_but_not_the_system() {
        let json = r#"{"blockdevices":[
          {"name":"nvme0n1","path":"/dev/nvme0n1","label":null,"fstype":null,"size":500107862016,"mountpoint":null,"rm":false,"hotplug":false,"type":"disk","model":"SSD 500","children":[
            {"name":"p1","path":"/dev/nvme0n1p1","label":null,"fstype":"vfat","size":1073741824,"mountpoint":"/boot","rm":false,"hotplug":false,"type":"part","model":null},
            {"name":"p2","path":"/dev/nvme0n1p2","label":"root","fstype":"ext4","size":400000000000,"mountpoint":"/","rm":false,"hotplug":false,"type":"part","model":null},
            {"name":"p3","path":"/dev/nvme0n1p3","label":"Games","fstype":"ntfs","size":90000000000,"mountpoint":null,"rm":false,"hotplug":false,"type":"part","model":null},
            {"name":"p4","path":"/dev/nvme0n1p4","label":null,"fstype":"swap","size":8000000000,"mountpoint":"[SWAP]","rm":false,"hotplug":false,"type":"part","model":null}]},
          {"name":"sda","path":"/dev/sda","label":null,"fstype":null,"size":2000398934016,"mountpoint":null,"rm":false,"hotplug":true,"tran":"sata","type":"disk","model":"ST2000 ","children":[
            {"name":"sda1","path":"/dev/sda1","label":null,"fstype":"ext4","size":2000397795328,"mountpoint":"/mnt/drive","rm":false,"hotplug":false,"type":"part","model":null}]},
          {"name":"sdb","path":"/dev/sdb","label":null,"fstype":null,"size":32000000000,"mountpoint":null,"rm":false,"hotplug":true,"tran":"usb","type":"disk","model":"Stick","children":[
            {"name":"sdb1","path":"/dev/sdb1","label":"PHOTOS","uuid":"1A2B-3C4D","fstype":"vfat","size":31000000000,"mountpoint":null,"rm":false,"hotplug":true,"type":"part","model":null}]}]}"#;
        let d = parse(json);
        assert_eq!(d.iter().map(|d| d.label.as_str()).collect::<Vec<_>>(), ["Games", "ST2000", "PHOTOS"]);
        assert_eq!((d[1].mounted.as_deref(), d[1].removable), (Some(std::path::Path::new("/mnt/drive")), false));
        assert_eq!((d[2].disk.as_str(), d[2].removable, d[2].mounted.is_none()), ("/dev/sdb", true, true));
        assert_eq!(mounted_at("Mounted /dev/sdb1 at /run/media/me/PHOTOS\n"), Some("/run/media/me/PHOTOS".into()));
        assert_eq!((d[2].id(), d[0].id()), ("1A2B-3C4D".to_string(), "Games|ntfs|90000000000".to_string()));
        assert!(parse("not json").is_empty());
    }
}
