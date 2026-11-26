//! What the computer is doing, for the Task Manager: processes, processor, memory, disks, network, graphics. Everything is
//! read from `/proc` and `/sys` (no root, no extra tools; `nvidia-smi` is asked about NVIDIA cards when it is there).
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub cmd: String,
    pub uid: u32,
    pub state: char,
    /// Share of the whole machine's processor time, percent.
    pub cpu: f32,
    /// Resident memory, bytes.
    pub mem: u64,
    /// Bytes read and written per second (None: another user's process, which the kernel does not report).
    pub disk: Option<f32>,
    /// A kernel thread (no program of its own).
    pub kernel: bool,
    /// Share of the graphics card (busiest engine), and its graphics memory. None: not known.
    pub gpu: Option<f32>,
    pub gpu_mem: Option<u64>,
}
#[derive(Clone, Debug, Default)]
pub struct Cpu {
    pub usage: f32,
    pub per_core: Vec<f32>,
    pub model: String,
    pub cores: usize,
    pub threads: usize,
    pub mhz: Option<f32>,
    pub max_mhz: Option<f32>,
    pub arch: String,
}
#[derive(Clone, Debug, Default)]
pub struct Mem {
    pub total: u64,
    pub available: u64,
    pub cached: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}
impl Mem {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
}
#[derive(Clone, Debug, Default)]
pub struct Disk {
    pub name: String,
    pub model: String,
    pub solid_state: bool,
    pub size: u64,
    pub read_bps: f32,
    pub write_bps: f32,
    /// Share of the time the disk was busy, percent.
    pub busy: f32,
}
#[derive(Clone, Debug, Default)]
pub struct Volume {
    pub mount: String,
    pub device: String,
    pub kind: String,
    pub total: u64,
    pub free: u64,
}
#[derive(Clone, Debug, Default)]
pub struct Net {
    pub name: String,
    pub up: bool,
    pub wireless: bool,
    pub rx_bps: f32,
    pub tx_bps: f32,
    pub link_mbps: Option<u32>,
    pub mac: String,
}
#[derive(Clone, Debug, Default)]
pub struct Gpu {
    pub name: String,
    pub driver: String,
    /// PCI address, e.g. 0000:01:00.0
    pub pdev: String,
    pub usage: Option<f32>,
    pub mem_used: Option<u64>,
    pub mem_total: Option<u64>,
    pub temperature: Option<f32>,
    /// Video encoder / decoder and memory controller, percent.
    pub encoder: Option<f32>,
    pub decoder: Option<f32>,
    pub mem_busy: Option<f32>,
    pub clock_mhz: Option<u32>,
    pub max_clock_mhz: Option<u32>,
    pub mem_clock_mhz: Option<u32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    /// Fan speed, percent.
    pub fan: Option<f32>,
    pub pstate: String,
    pub pcie: String,
    pub vbios: String,
}

const NVIDIA_QUERY: &str = "--query-gpu=pci.bus_id,name,utilization.gpu,memory.used,memory.total,temperature.gpu,driver_version,utilization.encoder,utilization.decoder,utilization.memory,clocks.current.graphics,clocks.current.memory,clocks.max.graphics,power.draw,power.limit,fan.speed,pstate,pcie.link.gen.current,pcie.link.width.current,vbios_version";
/// Fill `g` from the `nvidia-smi` line for the card at `pdev`. False when there is no such line.
fn apply_nvidia(g: &mut Gpu, pdev: &str, lines: &[String]) -> bool {
    // nvidia-smi writes an eight digit PCI domain, the kernel four
    let tail = |s: &str| s.to_ascii_lowercase().trim_start_matches('0').to_string();
    for l in lines {
        let f: Vec<&str> = l.split(',').map(str::trim).collect();
        if f.len() < 20 || tail(f[0]) != tail(pdev) {
            continue;
        }
        let n = |i: usize| f[i].parse::<f32>().ok();
        let u = |i: usize| f[i].parse::<u32>().ok();
        let t = |i: usize| if f[i].starts_with('[') { String::new() } else { f[i].to_string() };
        g.name = f[1].to_string();
        g.usage = n(2);
        g.mem_used = f[3].parse::<u64>().ok().map(|m| m << 20);
        g.mem_total = f[4].parse::<u64>().ok().map(|m| m << 20);
        g.temperature = n(5);
        g.driver = format!("{} {}", g.driver, f[6]).trim().to_string();
        (g.encoder, g.decoder, g.mem_busy) = (n(7), n(8), n(9));
        (g.clock_mhz, g.mem_clock_mhz, g.max_clock_mhz) = (u(10), u(11), u(12));
        (g.power_w, g.power_limit_w, g.fan) = (n(13), n(14), n(15));
        g.pstate = t(16);
        if let (Some(gen_), Some(width)) = (u(17), u(18)) {
            g.pcie = format!("Gen {gen_} x{width}");
        }
        g.vbios = t(19);
        return true;
    }
    false
}
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub procs: Vec<Proc>,
    pub cpu: Cpu,
    pub mem: Mem,
    pub disks: Vec<Disk>,
    pub volumes: Vec<Volume>,
    pub nets: Vec<Net>,
    pub gpus: Vec<Gpu>,
    pub uptime_s: u64,
    pub threads: u32,
    pub os: String,
    pub kernel: String,
    pub host: String,
    pub my_uid: u32,
}


#[derive(Default)]
struct Prev {
    at: Option<Instant>,
    cpu: Vec<(u64, u64)>,
    procs: HashMap<u32, (u64, Option<u64>)>,
    disks: HashMap<String, (u64, u64, u64)>,
    nets: HashMap<String, (u64, u64)>,
}

pub struct Sampler {
    root: PathBuf,
    prev: Prev,
    /// Facts that do not change while running.
    model: Option<(String, usize, usize)>,
    nvidia_smi: bool,
    drm: crate::gpustat::DrmUsage,
}

fn read(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok()
}
fn num(p: &Path) -> Option<u64> {
    read(p)?.trim().parse().ok()
}

impl Sampler {
    /// `root` is "/" on a real system (tests point it at a made-up one).
    pub fn new(root: impl Into<PathBuf>) -> Sampler {
        let root = root.into();
        let nvidia_smi = root == Path::new("/") && crate::apps::in_path("nvidia-smi");
        Sampler { root, prev: Prev::default(), model: None, nvidia_smi, drm: Default::default() }
    }
    fn path(&self, p: &str) -> PathBuf {
        self.root.join(p.trim_start_matches('/'))
    }
    pub fn sample(&mut self) -> Snapshot {
        let now = Instant::now();
        let dt = self.prev.at.map(|t| now.duration_since(t).as_secs_f32()).unwrap_or(0.0);
        self.prev.at = Some(now);
        let mut s = Snapshot { my_uid: unsafe { libc::getuid() }, ..Default::default() };
        // ---- processor
        let stat = read(&self.path("/proc/stat")).unwrap_or_default();
        let mut cpu_now = vec![];
        for l in stat.lines().filter(|l| l.starts_with("cpu")) {
            let v: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
            if v.len() >= 5 {
                let total: u64 = v.iter().take(8).sum();
                cpu_now.push((total, v[3] + v[4]));
            }
        }
        let share = |a: (u64, u64), b: (u64, u64)| {
            let (dt, di) = (b.0.saturating_sub(a.0), b.1.saturating_sub(a.1));
            if dt == 0 { 0.0 } else { (dt.saturating_sub(di)) as f32 / dt as f32 * 100.0 }
        };
        let usage: Vec<f32> = cpu_now.iter().enumerate().map(|(i, &c)| self.prev.cpu.get(i).map(|&p| share(p, c)).unwrap_or(0.0)).collect();
        let total_ticks = match (self.prev.cpu.first(), cpu_now.first()) {
            (Some(a), Some(b)) => b.0.saturating_sub(a.0),
            _ => 0,
        };
        self.prev.cpu = cpu_now;
        if self.model.is_none() {
            let info = read(&self.path("/proc/cpuinfo")).unwrap_or_default();
            let field = |l: &str| l.split_once(':').map(|(_, v)| v.trim().to_string()).unwrap_or_default();
            let model = info.lines().find(|l| l.starts_with("model name") || l.starts_with("Model") || l.starts_with("Hardware")).map(field).unwrap_or_else(|| "Processor".into());
            let threads = info.lines().filter(|l| l.starts_with("processor")).count().max(1);
            let mut cores: std::collections::HashSet<(String, String)> = Default::default();
            let mut phys = String::new();
            for l in info.lines() {
                if l.starts_with("physical id") {
                    phys = field(l);
                } else if l.starts_with("core id") {
                    cores.insert((phys.clone(), field(l)));
                }
            }
            self.model = Some((model, if cores.is_empty() { threads } else { cores.len() }, threads));
        }
        let (model, cores, threads) = self.model.clone().unwrap();
        let freqs: Vec<f32> = (0..threads).filter_map(|i| num(&self.path(&format!("/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq")))).map(|k| k as f32 / 1000.0).collect();
        s.cpu = Cpu {
            usage: usage.first().copied().unwrap_or(0.0),
            per_core: usage.iter().skip(1).copied().collect(),
            model,
            cores,
            threads,
            mhz: (!freqs.is_empty()).then(|| freqs.iter().sum::<f32>() / freqs.len() as f32),
            max_mhz: num(&self.path("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq")).map(|k| k as f32 / 1000.0),
            arch: std::env::consts::ARCH.into(),
        };
        // ---- memory
        let mi = read(&self.path("/proc/meminfo")).unwrap_or_default();
        let kb = |k: &str| mi.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).map(|v| v * 1024).unwrap_or(0);
        s.mem = Mem { total: kb("MemTotal:"), available: kb("MemAvailable:"), cached: kb("Cached:"), swap_total: kb("SwapTotal:"), swap_free: kb("SwapFree:") };
        // ---- processes
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
        let mut seen = HashMap::new();
        if let Ok(rd) = std::fs::read_dir(self.path("/proc")) {
            for e in rd.flatten() {
                let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
                let dir = e.path();
                let Some(st) = read(&dir.join("stat")) else { continue };
                // "pid (name) state ppid ..." — the name may contain spaces and brackets
                let (Some(open), Some(close)) = (st.find('('), st.rfind(')')) else { continue };
                let comm = st[open + 1..close].to_string();
                let f: Vec<&str> = st[close + 1..].split_whitespace().collect();
                if f.len() < 22 {
                    continue;
                }
                let state = f[0].chars().next().unwrap_or('?');
                let ppid = f[1].parse().unwrap_or(0);
                let ticks = f[11].parse::<u64>().unwrap_or(0) + f[12].parse::<u64>().unwrap_or(0);
                s.threads += f[17].parse::<u32>().unwrap_or(1);
                let rss = f[21].parse::<u64>().unwrap_or(0) * page;
                let status = read(&dir.join("status")).unwrap_or_default();
                let uid = status.lines().find(|l| l.starts_with("Uid:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse().ok()).unwrap_or(0);
                let raw = std::fs::read(dir.join("cmdline")).unwrap_or_default();
                let args: Vec<String> = raw.split(|&b| b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
                let kernel = args.is_empty() && (ppid == 2 || pid == 2);
                // the program's file name reads better than the 15-letter kernel name
                let name = args.first().map(|a| a.split_whitespace().next().unwrap_or(a)).and_then(|a| Path::new(a).file_name()).map(|n| n.to_string_lossy().into_owned()).filter(|n| n.starts_with(&comm) || comm.len() >= 15).unwrap_or(comm);
                let io = read(&dir.join("io")).map(|t| t.lines().filter(|l| l.starts_with("read_bytes:") || l.starts_with("write_bytes:")).filter_map(|l| l.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok())).sum::<u64>());
                let before = self.prev.procs.get(&pid);
                let cpu = match before {
                    Some(&(t, _)) if total_ticks > 0 => ticks.saturating_sub(t) as f32 / total_ticks as f32 * 100.0,
                    _ => 0.0,
                };
                let disk = io.map(|now_io| match before {
                    Some(&(_, Some(p))) if dt > 0.0 => now_io.saturating_sub(p) as f32 / dt,
                    _ => 0.0,
                });
                seen.insert(pid, (ticks, io));
                s.procs.push(Proc { pid, ppid, name, cmd: args.join(" "), uid, state, cpu, mem: rss, disk, kernel, gpu: None, gpu_mem: None });
            }
        }
        self.prev.procs = seen;
        // ---- disks
        for l in read(&self.path("/proc/diskstats")).unwrap_or_default().lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 13 {
                continue;
            }
            let name = f[2].to_string();
            let sys = self.path(&format!("/sys/block/{name}"));
            if !sys.exists() || ["loop", "ram", "zram", "dm-", "sr", "md"].iter().any(|p| name.starts_with(p)) {
                continue;
            }
            let v = |i: usize| f[i].parse::<u64>().unwrap_or(0);
            let (r, w, busy) = (v(5) * 512, v(9) * 512, v(12));
            let p = self.prev.disks.insert(name.clone(), (r, w, busy));
            let rate = |a: u64, b: u64| if dt > 0.0 { b.saturating_sub(a) as f32 / dt } else { 0.0 };
            s.disks.push(Disk {
                model: read(&sys.join("device/model")).map(|m| m.trim().to_string()).unwrap_or_default(),
                solid_state: num(&sys.join("queue/rotational")) == Some(0),
                size: num(&sys.join("size")).unwrap_or(0) * 512,
                read_bps: p.map(|p| rate(p.0, r)).unwrap_or(0.0),
                write_bps: p.map(|p| rate(p.1, w)).unwrap_or(0.0),
                busy: p.map(|p| (rate(p.2, busy) / 10.0).min(100.0)).unwrap_or(0.0),
                name,
            });
        }
        // ---- volumes (real file systems, one entry per device)
        let mut devs = std::collections::HashSet::new();
        for l in read(&self.path("/proc/mounts")).unwrap_or_default().lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 3 || !f[0].starts_with("/dev/") || f[0].starts_with("/dev/loop") || !devs.insert(f[0].to_string()) {
                continue;
            }
            let mount = f[1].replace("\\040", " ");
            let Ok(c) = std::ffi::CString::new(self.path(&mount).as_os_str().as_encoded_bytes()) else { continue };
            let mut v: libc::statvfs = unsafe { std::mem::zeroed() };
            // SAFETY: `c` is a valid C string and `v` a writable statvfs
            if unsafe { libc::statvfs(c.as_ptr(), &mut v) } == 0 && v.f_blocks > 0 {
                s.volumes.push(Volume { mount, device: f[0].to_string(), kind: f[2].to_string(), total: v.f_blocks as u64 * v.f_frsize as u64, free: v.f_bavail as u64 * v.f_frsize as u64 });
            }
        }
        // ---- network
        for l in read(&self.path("/proc/net/dev")).unwrap_or_default().lines().skip(2) {
            let Some((name, rest)) = l.split_once(':') else { continue };
            let name = name.trim().to_string();
            if name == "lo" {
                continue;
            }
            let v: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if v.len() < 9 {
                continue;
            }
            let sys = self.path(&format!("/sys/class/net/{name}"));
            let p = self.prev.nets.insert(name.clone(), (v[0], v[8]));
            let rate = |a: u64, b: u64| if dt > 0.0 { b.saturating_sub(a) as f32 / dt } else { 0.0 };
            s.nets.push(Net {
                up: read(&sys.join("operstate")).is_some_and(|o| o.trim() == "up"),
                wireless: sys.join("wireless").exists(),
                rx_bps: p.map(|p| rate(p.0, v[0])).unwrap_or(0.0),
                tx_bps: p.map(|p| rate(p.1, v[8])).unwrap_or(0.0),
                link_mbps: read(&sys.join("speed")).and_then(|x| x.trim().parse::<i64>().ok()).filter(|&x| x > 0).map(|x| x as u32),
                mac: read(&sys.join("address")).map(|a| a.trim().to_string()).unwrap_or_default(),
                name,
            });
        }
        s.nets.sort_by_key(|n| (!n.up, n.name.clone()));
        // ---- graphics
        s.gpus = self.gpus();
        self.process_gpu(&mut s);
        // ---- the system
        s.uptime_s = read(&self.path("/proc/uptime")).and_then(|u| u.split_whitespace().next().and_then(|v| v.parse::<f64>().ok())).unwrap_or(0.0) as u64;
        s.os = read(&self.path("/etc/os-release")).and_then(|t| t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string()))).unwrap_or_else(|| "Linux".into());
        s.kernel = read(&self.path("/proc/sys/kernel/osrelease")).map(|k| k.trim().to_string()).unwrap_or_default();
        s.host = read(&self.path("/proc/sys/kernel/hostname")).map(|k| k.trim().to_string()).unwrap_or_default();
        s
    }
    /// Which processes use the graphics card. NVIDIA reports every process; the kernel's counters only your own.
    fn process_gpu(&mut self, s: &mut Snapshot) {
        let nvidia_awake = self.nvidia_smi && s.gpus.iter().any(|g| !g.pstate.is_empty());
        let mut seen: HashMap<u32, crate::gpustat::ProcGpu> = HashMap::new();
        if nvidia_awake {
            if let Ok(o) = std::process::Command::new("nvidia-smi").args(["pmon", "-c", "1", "-s", "um"]).output() {
                seen = crate::gpustat::parse_pmon(&String::from_utf8_lossy(&o.stdout));
            }
        }
        let open_drivers = s.gpus.iter().any(|g| g.driver.split(' ').next() != Some("nvidia"));
        let mut own = false;
        if open_drivers {
            let mine: Vec<u32> = s.procs.iter().filter(|p| p.uid == s.my_uid).map(|p| p.pid).collect();
            let (procs, devices) = self.drm.sample(&self.root, &mine);
            own = true;
            for (pid, p) in procs {
                let e = seen.entry(pid).or_default();
                e.usage = e.usage.max(p.usage);
                e.mem = e.mem.max(p.mem);
            }
            // drivers that do not report how busy the card is (Intel): what your programs use
            for g in s.gpus.iter_mut().filter(|g| g.usage.is_none()) {
                g.usage = devices.get(&g.pdev).copied();
            }
        }
        if !nvidia_awake && !own {
            return;
        }
        let me = s.my_uid;
        for p in s.procs.iter_mut() {
            match seen.get(&p.pid) {
                Some(g) => (p.gpu, p.gpu_mem) = (Some(g.usage), Some(g.mem)),
                None if nvidia_awake || p.uid == me => (p.gpu, p.gpu_mem) = (Some(0.0), Some(0)),
                None => {}
            }
        }
    }
    /// The graphics adapters alone (cheap enough to ask often).
    pub fn gpus(&self) -> Vec<Gpu> {
        let mut out = vec![];
        let Ok(rd) = std::fs::read_dir(self.path("/sys/class/drm")) else { return out };
        let mut cards: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("card") && n[4..].chars().all(|c| c.is_ascii_digit()))).collect();
        cards.sort();
        // a sleeping card (laptops with two) is left asleep: reading it would wake it and cost battery
        let asleep = |card: &Path| read(&card.join("device/power/runtime_status")).is_some_and(|s| s.trim() == "suspended");
        let nvidia_awake = cards.iter().any(|c| read(&c.join("device/vendor")).is_some_and(|v| v.trim() == "0x10de") && !asleep(c));
        // NVIDIA tells us about its cards only through its tool
        let mut smi: Vec<String> = vec![];
        if self.nvidia_smi && nvidia_awake {
            if let Ok(o) = std::process::Command::new("nvidia-smi").args([NVIDIA_QUERY, "--format=csv,noheader,nounits"]).output() {
                smi = String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect();
            }
        }
        for card in cards {
            let dev = card.join("device");
            let Some(vendor) = read(&dev.join("vendor")).map(|v| v.trim().to_string()) else { continue };
            let driver = std::fs::read_link(dev.join("driver")).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
            let pdev = std::fs::read_link(&dev).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
            let mut g = Gpu { driver, pdev: pdev.clone(), ..Default::default() };
            let vname = match vendor.as_str() {
                "0x10de" => "NVIDIA",
                "0x1002" => "AMD",
                "0x8086" => "Intel",
                "0x1af4" => "Virtual (virtio)",
                "0x1234" => "Virtual (QEMU)",
                "0x15ad" => "VMware",
                _ => "Graphics",
            };
            g.name = format!("{vname} adapter {}", read(&dev.join("device")).map(|v| v.trim().to_string()).unwrap_or_default());
            if let Some(n) = read(&dev.join("product_name")) {
                g.name = n.trim().to_string();
            }
            if asleep(&card) {
                g.usage = Some(0.0);
            } else if vendor == "0x10de" && apply_nvidia(&mut g, &pdev, &smi) {
            } else {
                let pct = |f: &str| num(&dev.join(f)).map(|v| v as f32);
                g.usage = pct("gpu_busy_percent");
                g.mem_busy = pct("mem_busy_percent");
                g.decoder = pct("vcn_busy_percent");
                g.mem_used = num(&dev.join("mem_info_vram_used"));
                g.mem_total = num(&dev.join("mem_info_vram_total"));
                // sensors
                let hwmon = std::fs::read_dir(dev.join("hwmon")).ok().and_then(|d| d.flatten().map(|e| e.path()).next());
                if let Some(h) = hwmon {
                    g.temperature = num(&h.join("temp1_input")).map(|v| v as f32 / 1000.0);
                    g.power_w = num(&h.join("power1_average")).or_else(|| num(&h.join("power1_input"))).map(|v| v as f32 / 1e6);
                    g.power_limit_w = num(&h.join("power1_cap")).map(|v| v as f32 / 1e6);
                    g.fan = num(&h.join("pwm1")).map(|v| v as f32 / 255.0 * 100.0);
                }
                // clocks: AMD marks the current level with a star
                let levels = |f: &str| {
                    let t = read(&dev.join(f))?;
                    let mhz = |l: &str| l.split_whitespace().nth(1).and_then(|v| v.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<u32>().ok());
                    Some((t.lines().find(|l| l.trim_end().ends_with('*')).and_then(mhz), t.lines().filter_map(mhz).max()))
                };
                if let Some((cur, max)) = levels("pp_dpm_sclk") {
                    (g.clock_mhz, g.max_clock_mhz) = (cur, max);
                }
                if let Some((cur, _)) = levels("pp_dpm_mclk") {
                    g.mem_clock_mhz = cur;
                }
                // Intel
                g.clock_mhz = g.clock_mhz.or_else(|| num(&card.join("gt_cur_freq_mhz")).map(|v| v as u32));
                g.max_clock_mhz = g.max_clock_mhz.or_else(|| num(&card.join("gt_max_freq_mhz")).map(|v| v as u32));
            }
            out.push(g);
        }
        out
    }
}

/// Samples in the background once a second while someone is looking (it stops when dropped).
pub struct Monitor {
    shared: Arc<Mutex<(u64, Option<Arc<Snapshot>>)>>,
    stop: Arc<AtomicBool>,
}
impl Monitor {
    pub fn start() -> Monitor {
        let shared: Arc<Mutex<(u64, Option<Arc<Snapshot>>)>> = Default::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (s, st) = (shared.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut sampler = Sampler::new("/");
            let mut n = 0;
            while !st.load(Ordering::Relaxed) {
                let snap = sampler.sample();
                n += 1;
                *s.lock().unwrap() = (n, Some(Arc::new(snap)));
                // the second sample comes quickly, so rates show up at once
                let wait = if n == 1 { 300 } else { 1000 };
                for _ in 0..wait / 50 {
                    if st.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        });
        Monitor { shared, stop }
    }
    /// (sample number, newest sample).
    pub fn latest(&self) -> (u64, Option<Arc<Snapshot>>) {
        self.shared.lock().unwrap().clone()
    }
}
impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Ask a process to end (`force`: end it now). Only works on your own processes.
pub fn end_process(pid: u32, force: bool) -> Result<(), String> {
    if pid <= 1 || pid == std::process::id() {
        return Err("That process keeps the session running and cannot be ended here".into());
    }
    // SAFETY: plain kill(2) with a positive pid
    if unsafe { libc::kill(pid as libc::pid_t, if force { libc::SIGKILL } else { libc::SIGTERM }) } == 0 {
        Ok(())
    } else {
        Err(match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EPERM) => "Permission denied: it belongs to another user".into(),
            Some(libc::ESRCH) => "It has already ended".into(),
            _ => std::io::Error::last_os_error().to_string(),
        })
    }
}

/// 1536 -> "1.5 KB"
pub fn bytes(v: f64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = v.max(0.0);
    let mut u = 0;
    while v >= 1024.0 && u < units.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 || v >= 100.0 { format!("{v:.0} {}", units[u]) } else { format!("{v:.1} {}", units[u]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(root: &Path, p: &str, text: &str) {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, text).unwrap();
    }
    fn stat(pid: u32, name: &str, ticks: u64, rss_pages: u64) -> String {
        format!("{pid} ({name}) S 1 1 1 0 -1 0 0 0 0 0 {ticks} 0 0 0 20 0 3 0 100 1000000 {rss_pages} 0 0 0")
    }
    #[test]
    fn shares_and_rates_come_from_the_difference_between_samples() {
        let d = std::env::temp_dir().join(format!("glass-sysmon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let cpu = |busy: u64, idle: u64| format!("cpu  {busy} 0 0 {idle} 0 0 0 0\ncpu0 {busy} 0 0 {idle} 0 0 0 0\n");
        put(&d, "proc/stat", &cpu(100, 900));
        put(&d, "proc/cpuinfo", "processor\t: 0\nmodel name\t: Test CPU @ 3GHz\nphysical id\t: 0\ncore id\t: 0\n");
        put(&d, "proc/meminfo", "MemTotal: 1000 kB\nMemAvailable: 400 kB\nCached: 100 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n");
        put(&d, "proc/42/stat", &stat(42, "busy (thing)", 10, 5));
        put(&d, "proc/42/status", "Name:\tbusy\nUid:\t1000\t1000\t1000\t1000\n");
        put(&d, "proc/42/cmdline", "/usr/bin/busy\0--hard\0");
        put(&d, "proc/42/io", "read_bytes: 1000\nwrite_bytes: 0\n");
        put(&d, "proc/net/dev", "h\nh\n  eth0: 100 0 0 0 0 0 0 0 200 0 0 0 0 0 0 0\n    lo: 9 0 0 0 0 0 0 0 9 0 0 0 0 0 0 0\n");
        put(&d, "proc/uptime", "3600.5 1.0\n");
        let mut s = Sampler::new(&d);
        let a = s.sample();
        assert_eq!((a.cpu.model.as_str(), a.cpu.cores, a.cpu.threads), ("Test CPU @ 3GHz", 1, 1));
        assert_eq!((a.mem.total, a.mem.used()), (1000 * 1024, 600 * 1024));
        assert_eq!(a.procs.len(), 1);
        assert_eq!((a.procs[0].cpu, a.uptime_s, a.nets.len()), (0.0, 3600, 1), "no rates from one sample");
        std::thread::sleep(std::time::Duration::from_millis(100));
        put(&d, "proc/stat", &cpu(200, 1000)); // 200 ticks passed, 100 of them busy
        put(&d, "proc/42/stat", &stat(42, "busy (thing)", 60, 8));
        put(&d, "proc/42/io", "read_bytes: 3000\nwrite_bytes: 1000\n");
        let b = s.sample();
        assert!((b.cpu.usage - 50.0).abs() < 0.1, "{}", b.cpu.usage);
        let p = &b.procs[0];
        assert!((p.cpu - 25.0).abs() < 0.1, "50 of 200 ticks: {}", p.cpu);
        assert_eq!((p.uid, p.cmd.as_str()), (1000, "/usr/bin/busy --hard"));
        assert!(p.disk.is_some_and(|r| r > 5000.0), "3000 bytes in ~0.1 s: {:?}", p.disk);
        assert!(p.mem >= 8 * 4096);
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn adapters_are_read_from_sysfs_and_sleeping_ones_left_alone() {
        let d = std::env::temp_dir().join(format!("glass-gpu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let dev = "sys/class/drm/card0/device";
        for (f, v) in [("vendor", "0x1002\n"), ("device", "0x73bf\n"), ("power/runtime_status", "active\n"), ("gpu_busy_percent", "63\n"), ("mem_busy_percent", "12\n"), ("mem_info_vram_used", "1048576\n"), ("mem_info_vram_total", "8388608\n"), ("hwmon/hwmon3/temp1_input", "51000\n"), ("hwmon/hwmon3/power1_average", "42500000\n"), ("hwmon/hwmon3/power1_cap", "200000000\n"), ("hwmon/hwmon3/pwm1", "128\n"), ("pp_dpm_sclk", "0: 500Mhz\n1: 1800Mhz *\n2: 2400Mhz\n"), ("pp_dpm_mclk", "0: 96Mhz *\n1: 1000Mhz\n")] {
            put(&d, &format!("{dev}/{f}"), v);
        }
        let s = Sampler::new(&d);
        let g = &s.gpus()[0];
        assert_eq!((g.usage, g.mem_busy, g.mem_used, g.mem_total, g.temperature), (Some(63.0), Some(12.0), Some(1 << 20), Some(8 << 20), Some(51.0)));
        assert_eq!((g.power_w, g.power_limit_w, g.fan.map(|f| f.round()), g.clock_mhz, g.max_clock_mhz, g.mem_clock_mhz), (Some(42.5), Some(200.0), Some(50.0), Some(1800), Some(2400), Some(96)));
        put(&d, &format!("{dev}/power/runtime_status"), "suspended\n");
        let g = &s.gpus()[0];
        assert_eq!((g.usage, g.temperature), (Some(0.0), None), "a sleeping adapter is not read");
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn nvidia_answers_are_matched_to_their_card() {
        let line = "00000000:01:00.0, NVIDIA GeForce RTX 3060, 31, 764, 12288, 38, 620.73.04, 5, 7, 22, 480, 810, 2100, 20.05, 170.00, 35, P5, 2, 16, 94.06.14.40.C0";
        let mut g = Gpu::default();
        assert!(!apply_nvidia(&mut g, "0000:02:00.0", &[line.to_string()]));
        assert!(apply_nvidia(&mut g, "0000:01:00.0", &[line.to_string()]));
        assert_eq!((g.name.as_str(), g.usage, g.mem_used, g.encoder, g.decoder, g.clock_mhz, g.power_w, g.pstate.as_str(), g.pcie.as_str()), ("NVIDIA GeForce RTX 3060", Some(31.0), Some(764 << 20), Some(5.0), Some(7.0), Some(480), Some(20.05), "P5", "Gen 2 x16"));
        let mut g = Gpu::default();
        assert!(apply_nvidia(&mut g, "0000:01:00.0", &[line.replace("35, P5", "[N/A], P5")]));
        assert_eq!(g.fan, None);
    }
    #[test]
    fn this_machine_can_be_sampled_and_sizes_read_well() {
        let mut s = Sampler::new("/");
        let a = s.sample();
        assert!(a.cpu.threads >= 1 && a.mem.total > 1 << 28 && a.procs.iter().any(|p| p.pid == std::process::id()), "{} procs", a.procs.len());
        assert_eq!(bytes(1536.0), "1.5 KB");
        assert_eq!(bytes(3.0 * 1024.0 * 1024.0 * 1024.0), "3.0 GB");
        assert!(end_process(1, false).is_err() && end_process(std::process::id(), true).is_err());
    }
}
