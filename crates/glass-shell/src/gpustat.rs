//! How much of the graphics card each process uses. NVIDIA: `nvidia-smi pmon`. Open drivers (AMD, Intel, nouveau):
//! the kernel's per-client counters in `/proc/<pid>/fdinfo` (only your own processes can be read).
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProcGpu {
    /// The busiest engine, percent.
    pub usage: f32,
    /// Dedicated (or resident) graphics memory, bytes.
    pub mem: u64,
}

/// `nvidia-smi pmon -c 1 -s um`: columns are found from the header, `-` means nothing.
pub fn parse_pmon(text: &str) -> HashMap<u32, ProcGpu> {
    let mut cols: HashMap<String, usize> = HashMap::new();
    let mut out: HashMap<u32, ProcGpu> = HashMap::new();
    for line in text.lines() {
        if let Some(h) = line.strip_prefix('#') {
            if cols.is_empty() && h.contains("pid") {
                cols = h.split_whitespace().enumerate().map(|(i, n)| (n.to_string(), i)).collect();
            }
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let at = |n: &str| cols.get(n).and_then(|&i| f.get(i)).and_then(|v| v.parse::<f64>().ok());
        let Some(pid) = at("pid") else { continue };
        let usage = ["sm", "enc", "dec", "jpg", "ofa"].iter().filter_map(|k| at(k)).fold(0.0, f64::max) as f32;
        let e = out.entry(pid as u32).or_default();
        e.usage = e.usage.max(usage);
        e.mem += (at("fb").unwrap_or(0.0) as u64) << 20;
    }
    out
}

/// One DRM client as its fdinfo describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrmClient {
    pub pdev: String,
    pub id: u64,
    /// Busy time per engine, nanoseconds since the client opened the device.
    pub engines: Vec<(String, u64)>,
    pub mem: u64,
}
pub fn parse_fdinfo(text: &str) -> Option<DrmClient> {
    let mut c = DrmClient::default();
    let mut drm = false;
    let (mut vram, mut resident) = (None, 0u64);
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim();
        let bytes = || {
            let mut it = v.split_whitespace();
            let n: u64 = it.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            match it.next() {
                Some("KiB") => n << 10,
                Some("MiB") => n << 20,
                Some("GiB") => n << 30,
                _ => n,
            }
        };
        match k {
            "drm-driver" => drm = true,
            "drm-pdev" => c.pdev = v.to_string(),
            "drm-client-id" => c.id = v.parse().unwrap_or(0),
            "drm-resident-vram" | "drm-resident-vram0" => vram = Some(bytes()),
            "drm-memory-vram" => vram = vram.or_else(|| Some(bytes())),
            _ if k.starts_with("drm-resident-") => resident += bytes(),
            _ if k.starts_with("drm-engine-") && !k.starts_with("drm-engine-capacity-") => {
                let ns = v.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0);
                c.engines.push((k["drm-engine-".len()..].to_string(), ns));
            }
            _ => {}
        }
    }
    c.mem = vram.unwrap_or(resident);
    drm.then_some(c)
}

/// Follows the counters between samples.
#[derive(Default)]
pub struct DrmUsage {
    at: Option<Instant>,
    /// (device, client, engine) -> busy ns last time
    before: HashMap<(String, u64, String), u64>,
}
impl DrmUsage {
    /// Per process usage, and per device (`pdev`) the busiest engine summed over the processes.
    pub fn sample(&mut self, root: &Path, pids: &[u32]) -> (HashMap<u32, ProcGpu>, HashMap<String, f32>) {
        let mut clients = vec![];
        for &pid in pids {
            let dir = root.join(format!("proc/{pid}"));
            let Ok(fds) = std::fs::read_dir(dir.join("fd")) else { continue };
            for fd in fds.flatten() {
                // only files that are a graphics device are worth reading
                if !std::fs::read_link(fd.path()).is_ok_and(|t| t.to_string_lossy().starts_with("/dev/dri/")) {
                    continue;
                }
                if let Some(c) = std::fs::read_to_string(dir.join("fdinfo").join(fd.file_name())).ok().and_then(|t| parse_fdinfo(&t)) {
                    clients.push((pid, c));
                }
            }
        }
        let now = Instant::now();
        let dt = self.at.map(|t| now.duration_since(t).as_nanos() as f64).unwrap_or(0.0);
        self.at = Some(now);
        self.account(clients, dt)
    }
    /// `dt`: nanoseconds since the last call.
    pub fn account(&mut self, clients: Vec<(u32, DrmClient)>, dt: f64) -> (HashMap<u32, ProcGpu>, HashMap<String, f32>) {
        let mut now = HashMap::new();
        let mut procs: HashMap<u32, ProcGpu> = HashMap::new();
        let mut proc_engine: HashMap<(u32, String), f64> = HashMap::new();
        let mut dev_engine: HashMap<(String, String), f64> = HashMap::new();
        for (pid, c) in clients {
            let entry = procs.entry(pid).or_default();
            // several descriptors (or processes) can share one client: count it once
            if c.engines.iter().any(|(e, _)| now.contains_key(&(c.pdev.clone(), c.id, e.clone()))) {
                continue;
            }
            entry.mem += c.mem;
            for (engine, ns) in c.engines {
                let key = (c.pdev.clone(), c.id, engine.clone());
                if let Some(&was) = self.before.get(&key) {
                    if dt > 0.0 {
                        let share = ns.saturating_sub(was) as f64 / dt * 100.0;
                        *proc_engine.entry((pid, engine.clone())).or_default() += share;
                        *dev_engine.entry((c.pdev.clone(), engine)).or_default() += share;
                    }
                }
                now.insert(key, ns);
            }
        }
        self.before = now;
        for ((pid, _), share) in proc_engine {
            let p = procs.entry(pid).or_default();
            p.usage = p.usage.max(share.min(100.0) as f32);
        }
        let mut devices: HashMap<String, f32> = HashMap::new();
        for ((dev, _), share) in dev_engine {
            let d = devices.entry(dev).or_default();
            *d = d.max(share.min(100.0) as f32);
        }
        (procs, devices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pmon_columns_are_read_by_name() {
        let t = "# gpu         pid   type     sm    mem    enc    dec    jpg    ofa     fb   ccpm    command \n# Idx           #    C/G      %      %      %      %      %      %     MB     MB    name \n    0       2062     G      -      -      -      -      -      -     47      0    Xorg\n    0       4631     G     15     10      -     40      -      -    282      0    firefox\n    1       4631     G     55     10      -      -      -      -     18      0    firefox\n";
        let m = parse_pmon(t);
        assert_eq!(m[&2062], ProcGpu { usage: 0.0, mem: 47 << 20 });
        assert_eq!(m[&4631], ProcGpu { usage: 55.0, mem: 300 << 20 });
        assert!(parse_pmon("No running processes found\n").is_empty());
    }
    #[test]
    fn fdinfo_engines_become_percentages_and_shared_clients_count_once() {
        let info = |ns: u64| format!("pos:\t0\ndrm-driver:\tamdgpu\ndrm-pdev:\t0000:03:00.0\ndrm-client-id:\t7\ndrm-engine-gfx:\t{ns} ns\ndrm-engine-capacity-gfx:\t1\ndrm-engine-enc:\t0 ns\ndrm-total-vram:\t9999 KiB\ndrm-resident-vram:\t2048 KiB\ndrm-resident-gtt:\t4 MiB\n");
        let a = parse_fdinfo(&info(1000)).unwrap();
        assert_eq!((a.pdev.as_str(), a.id, a.mem, a.engines.len()), ("0000:03:00.0", 7, 2048 << 10, 2));
        assert_eq!(parse_fdinfo("pos: 0\nflags: 2\n"), None);
        let mut u = DrmUsage::default();
        let (p, d) = u.account(vec![(10, a.clone()), (10, a.clone())], 0.0);
        assert_eq!((p[&10].usage, p[&10].mem, d.len()), (0.0, 2048 << 10, 0), "one sample has no rate");
        let b = parse_fdinfo(&info(1000 + 250_000_000)).unwrap();
        let (p, d) = u.account(vec![(10, b.clone()), (11, b)], 1_000_000_000.0);
        assert!((p[&10].usage - 25.0).abs() < 0.01 && p[&11].usage == 0.0, "{p:?}");
        assert!((d["0000:03:00.0"] - 25.0).abs() < 0.01);
    }
}
