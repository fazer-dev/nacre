//! The Task Manager: Processes (what is using the machine, and ending it), Performance (graphs and the hardware) and Startup
//! (what starts when you sign in). Data comes from `sysmon` (sampled in the background while the window is open) and `startup`.
use super::*;
use crate::startup::{self, Entry};
use crate::sysmon::{self, bytes, Monitor, Proc, Snapshot};
use std::collections::HashMap;
use std::sync::Arc;

pub const TABS: [&str; 3] = ["Processes", "Performance", "Startup"];
const HISTORY: usize = 60;
const ROW: f32 = 26.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Sort {
    Name,
    Pid,
    #[default]
    Cpu,
    Memory,
    Disk,
    Gpu,
    GpuMem,
}

#[derive(Default)]
pub struct TaskState {
    pub tab: usize,
    pub sort: Sort,
    pub ascending: bool,
    pub selected: Option<u32>,
    pub query: String,
    scroll: f32,
    /// Which text field has the keyboard: 1 search, 2 name, 3 command.
    focus: u8,
    pub force_armed: Option<u32>,
    pub message: Option<String>,
    monitor: Option<Monitor>,
    pub snap: Option<Arc<Snapshot>>,
    seq: u64,
    /// Graph values (0..=100, or bytes per second) by series key, oldest first.
    pub history: HashMap<String, Vec<f32>>,
    pub perf: usize,
    pub entries: Vec<Entry>,
    entries_at: f32,
    pub new_name: String,
    pub new_command: String,
    pub remove_armed: Option<String>,
    /// Set by tests: show this instead of sampling the machine.
    pub fixed: bool,
}

impl TaskState {
    /// Take a sample into the view and the graphs.
    pub fn feed(&mut self, s: Arc<Snapshot>) {
        let push = |h: &mut HashMap<String, Vec<f32>>, k: String, v: f32| {
            let list = h.entry(k).or_default();
            list.push(v);
            if list.len() > HISTORY {
                list.remove(0);
            }
        };
        push(&mut self.history, "cpu".into(), s.cpu.usage);
        push(&mut self.history, "mem".into(), s.mem.used() as f32 / s.mem.total.max(1) as f32 * 100.0);
        for d in &s.disks {
            push(&mut self.history, format!("disk:{}", d.name), d.read_bps + d.write_bps);
        }
        for n in &s.nets {
            push(&mut self.history, format!("net:{}", n.name), n.rx_bps + n.tx_bps);
        }
        for (i, g) in s.gpus.iter().enumerate() {
            push(&mut self.history, format!("gpu:{i}"), g.usage.unwrap_or(0.0));
            if let (Some(u), Some(t)) = (g.mem_used, g.mem_total) {
                push(&mut self.history, format!("gpumem:{i}"), u as f32 / t.max(1) as f32 * 100.0);
            }
        }
        self.snap = Some(s);
    }
}

fn uptime(s: u64) -> String {
    let (d, h, m) = (s / 86400, (s / 3600) % 24, (s / 60) % 60);
    if d > 0 { format!("{d} d {h} h {m} min") } else if h > 0 { format!("{h} h {m} min") } else { format!("{m} min") }
}

impl Desktop {
    pub fn open_task_manager(&mut self, tab: usize) {
        self.tasks.tab = tab.min(TABS.len() - 1);
        match self.windows.iter().position(|w| w.app == AppKind::Tasks && !w.closing) {
            Some(_) => {
                let id = self.windows.iter().find(|w| w.app == AppKind::Tasks && !w.closing).unwrap().id;
                self.raise_window(id);
            }
            None => self.open_app(AppKind::Tasks),
        }
        self.launcher_open = false;
        self.qs_open = false;
        self.power_open = false;
    }
    /// Sample while a Task Manager is open, and stop when it closes. Returns true when something new arrived.
    pub(super) fn poll_tasks(&mut self) -> bool {
        let open = self.windows.iter().any(|w| w.app == AppKind::Tasks && !w.closing && !w.minimized);
        if !open || self.tasks.fixed {
            self.tasks.monitor = None;
            return false;
        }
        let m = self.tasks.monitor.get_or_insert_with(Monitor::start);
        let (seq, snap) = m.latest();
        if seq != self.tasks.seq {
            self.tasks.seq = seq;
            if let Some(s) = snap {
                self.tasks.feed(s);
                return true;
            }
        }
        false
    }
    /// The window (title) a process owns, if it is an app with a window.
    fn app_of_pid(&self, pid: u32) -> Option<usize> {
        self.windows.iter().position(|w| !w.closing && matches!(w.app, AppKind::External(id) if self.externals.get(&id).is_some_and(|e| e.pid == Some(pid))))
    }
    /// The processes as listed: filtered, sorted, apps first. (group, process, shown name)
    pub fn task_rows(&self) -> Vec<(&'static str, Proc, String)> {
        let Some(s) = &self.tasks.snap else { return vec![] };
        let q = self.tasks.query.to_lowercase();
        let mut rows: Vec<(u8, Proc, String)> = s
            .procs
            .iter()
            .filter(|p| !p.kernel)
            .map(|p| {
                let own = p.pid == std::process::id();
                match self.app_of_pid(p.pid) {
                    Some(w) => (0, p.clone(), self.window_title(w)),
                    None if own => (0, p.clone(), "Nacre Desktop".to_string()),
                    None if p.uid == s.my_uid => (1, p.clone(), p.name.clone()),
                    None => (2, p.clone(), p.name.clone()),
                }
            })
            .filter(|(_, p, n)| q.is_empty() || n.to_lowercase().contains(&q) || p.cmd.to_lowercase().contains(&q) || p.pid.to_string() == q)
            .collect();
        let (key, asc) = (self.tasks.sort, self.tasks.ascending);
        rows.sort_by(|a, b| {
            let o = match key {
                Sort::Name => a.2.to_lowercase().cmp(&b.2.to_lowercase()),
                Sort::Pid => a.1.pid.cmp(&b.1.pid),
                Sort::Cpu => a.1.cpu.total_cmp(&b.1.cpu).then(a.1.mem.cmp(&b.1.mem)),
                Sort::Memory => a.1.mem.cmp(&b.1.mem),
                Sort::Disk => a.1.disk.unwrap_or(-1.0).total_cmp(&b.1.disk.unwrap_or(-1.0)),
                Sort::Gpu => a.1.gpu.unwrap_or(-1.0).total_cmp(&b.1.gpu.unwrap_or(-1.0)).then(a.1.gpu_mem.cmp(&b.1.gpu_mem)),
                Sort::GpuMem => a.1.gpu_mem.cmp(&b.1.gpu_mem),
            };
            a.0.cmp(&b.0).then(if asc { o } else { o.reverse() }).then(a.1.pid.cmp(&b.1.pid))
        });
        rows.into_iter().map(|(g, p, n)| (["Apps", "Your background processes", "System processes"][g as usize], p, n)).collect()
    }
    pub fn end_task(&mut self, pid: u32, force: bool) {
        self.tasks.message = match sysmon::end_process(pid, force) {
            Ok(()) => Some(format!("Asked process {pid} to {}", if force { "stop now" } else { "end" })),
            Err(e) => Some(e),
        };
        self.tasks.selected = None;
        self.tasks.force_armed = None;
    }
    pub fn refresh_startup(&mut self) {
        self.tasks.entries = startup::list(&crate::apps::autostart_dirs());
        self.tasks.entries_at = self.clock_ms;
    }
    pub(super) fn tasks_wheel(&mut self, lines: f32) -> bool {
        let (mx, my) = (self.ui.mx, self.ui.my);
        if self.topmost_at(mx, my).is_some_and(|i| self.windows[i].app == AppKind::Tasks) {
            self.tasks.scroll = (self.tasks.scroll + lines * ROW * 2.0).max(0.0);
            return true;
        }
        false
    }

    // ------------------------------------------------------------------ drawing
    pub(super) fn draw_tasks(&mut self, c: &mut Canvas, i: usize, content: Rect, base: u32, is_top: bool) {
        let t = self.tokens.clone();
        // ---- tabs
        let mut x = content.x + 14.0;
        for (k, name) in TABS.iter().enumerate() {
            let w = c.text_width(name, 13.5, true) + 30.0;
            let r = Rect::new(x, content.y + 10.0, w, 30.0);
            self.reg_crop(&format!("task tab:{name}"), r);
            if self.ui.button(c, &t, base + k as u32, r, name, self.tasks.tab == k) {
                self.tasks.tab = k;
                self.tasks.scroll = 0.0;
                self.tasks.message = None;
                self.tasks.focus = 0;
                self.tasks.entries_at = -1.0e9;
            }
            x += w + 6.0;
        }
        let body = Rect::new(content.x + 14.0, content.y + 50.0, content.w - 28.0, content.h - 60.0);
        // typing goes to the focused field of the front window
        if is_top && self.tasks.focus != 0 {
            let typed: String = std::mem::take(&mut self.ui.typed).chars().filter(|c| !c.is_control()).collect();
            let back = std::mem::take(&mut self.ui.backspace);
            let field = match self.tasks.focus {
                1 => &mut self.tasks.query,
                2 => &mut self.tasks.new_name,
                _ => &mut self.tasks.new_command,
            };
            field.push_str(&typed);
            if back {
                field.pop();
            }
        }
        if self.ui.clicked && content.contains(self.ui.mx, self.ui.my) {
            self.tasks.focus = 0; // a field clicked below takes it back
        }
        match self.tasks.tab {
            0 => self.draw_processes(c, content, body, base),
            1 => self.draw_performance(c, body, base),
            _ => self.draw_startup(c, body, base),
        }
        let _ = i;
    }
    fn field(&mut self, c: &mut Canvas, r: Rect, which: u8, placeholder: &str, label: &str) {
        let t = self.tokens.clone();
        self.reg_crop(label, r);
        if self.ui.clicked && r.contains(self.ui.mx, self.ui.my) {
            self.tasks.focus = which;
        }
        let focused = self.tasks.focus == which;
        c.fill_rrect(r, 9.0, if t.opaque { t.opaque_field } else { t.wash(if focused { 26 } else { 16 }) });
        c.stroke_rrect(r.inset(0.5), 9.0, if focused { 2.0 } else { 1.0 }, if focused { t.accent } else { t.wash(34) });
        let text = match which {
            1 => self.tasks.query.clone(),
            2 => self.tasks.new_name.clone(),
            _ => self.tasks.new_command.clone(),
        };
        if text.is_empty() {
            let p = c.ellipsize(placeholder, 13.0, false, r.w - 20.0);
            c.text(r.x + 10.0, r.y + r.h / 2.0 + 4.5, &p, 13.0, false, t.text_dim);
        } else {
            // show the end of a long value, where typing happens
            let mut shown = text.clone();
            while c.text_width(&shown, 13.0, false) > r.w - 24.0 {
                shown.remove(0);
            }
            let w = c.text(r.x + 10.0, r.y + r.h / 2.0 + 4.5, &shown, 13.0, false, t.text);
            if focused && (self.clock_ms / 530.0) as u32 % 2 == 0 {
                c.fill_rrect(Rect::new(r.x + 11.0 + w, r.y + 7.0, 1.6, r.h - 14.0), 0.8, t.text);
            }
        }
        if focused {
            self.settings_busy = true;
        }
    }

    fn draw_processes(&mut self, c: &mut Canvas, content: Rect, body: Rect, base: u32) {
        let t = self.tokens.clone();
        self.field(c, Rect::new(content.right() - 14.0 - 220.0, content.y + 10.0, 220.0, 30.0), 1, "Search name, command or PID", "task search");
        let Some(s) = self.tasks.snap.clone() else {
            c.text(body.x + 4.0, body.y + 40.0, "Reading the system…", 14.0, false, t.text_dim);
            return;
        };
        // column widths from the right
        // the busiest graphics card, and how full its memory is
        let gpu_total = s.gpus.iter().filter_map(|g| g.usage).reduce(f32::max).map(|u| format!("{u:.0}%")).unwrap_or_else(|| "—".into());
        let (vu, vt) = s.gpus.iter().filter_map(|g| g.mem_used.zip(g.mem_total)).fold((0u64, 0u64), |a, b| (a.0 + b.0, a.1 + b.1));
        let vram_total = if vt > 0 { format!("{:.0}%", vu as f64 / vt as f64 * 100.0) } else { "—".into() };
        let narrow = body.w < 700.0;
        let cols: [(Sort, &str, f32, String); 6] = [
            (Sort::Pid, "PID", if narrow { 56.0 } else { 66.0 }, String::new()),
            (Sort::Cpu, "CPU", if narrow { 60.0 } else { 70.0 }, format!("{:.0}%", s.cpu.usage)),
            (Sort::Memory, "Memory", if narrow { 76.0 } else { 90.0 }, format!("{:.0}%", s.mem.used() as f32 / s.mem.total.max(1) as f32 * 100.0)),
            (Sort::Disk, "Disk", if narrow { 76.0 } else { 90.0 }, format!("{}/s", bytes(s.disks.iter().map(|d| (d.read_bps + d.write_bps) as f64).sum()))),
            (Sort::Gpu, "GPU", if narrow { 56.0 } else { 70.0 }, gpu_total),
            (Sort::GpuMem, "GPU memory", if narrow { 82.0 } else { 96.0 }, vram_total),
        ];
        let name_w = (body.w - cols.iter().map(|c| c.2).sum::<f32>()).max(140.0);
        // header: totals above the column names, click to sort
        let head = Rect::new(body.x, body.y, body.w, 44.0);
        let mut x = head.x;
        let all = std::iter::once((Sort::Name, "Name", name_w, String::new())).chain(cols.iter().cloned());
        for (key, label, w, total) in all {
            let r = Rect::new(x, head.y, w, head.h);
            self.reg_crop(&format!("task sort:{label}"), r);
            let hov = r.contains(self.ui.mx, self.ui.my);
            if hov {
                c.fill_rrect(r.inset(1.0), 7.0, t.wash(18));
            }
            let right = key != Sort::Name;
            let tx = |c: &mut Canvas, s: &str, size: f32, bold: bool| if right { r.right() - 8.0 - c.text_width(s, size, bold) } else { r.x + 8.0 };
            if !total.is_empty() {
                let at = tx(c, &total, 15.0, true);
                c.text(at, r.y + 19.0, &total, 15.0, true, t.text);
            }
            let l = if self.tasks.sort == key { format!("{label} {}", if self.tasks.ascending { "↑" } else { "↓" }) } else { label.to_string() };
            let at = tx(c, &l, 12.0, false);
            c.text(at, r.y + 36.0, &l, 12.0, self.tasks.sort == key, if self.tasks.sort == key { t.accent } else { t.text_dim });
            if hov && self.ui.clicked {
                if self.tasks.sort == key {
                    self.tasks.ascending = !self.tasks.ascending;
                } else {
                    self.tasks.sort = key;
                    self.tasks.ascending = matches!(key, Sort::Name | Sort::Pid);
                }
            }
            x += w;
        }
        c.fill_rrect(Rect::new(head.x, head.bottom(), head.w, 1.0), 0.0, t.wash(40));
        // rows (only the visible ones are drawn)
        let list = Rect::new(body.x, head.bottom() + 2.0, body.w, body.h - head.h - 48.0);
        let rows = self.task_rows();
        let mut items: Vec<Option<usize>> = vec![]; // None = a group heading
        let mut headings: Vec<(&str, usize)> = vec![];
        let mut last = "";
        for (k, row) in rows.iter().enumerate() {
            if row.0 != last {
                last = row.0;
                headings.push((row.0, rows.iter().filter(|r| r.0 == row.0).count()));
                items.push(None);
            }
            items.push(Some(k));
        }
        let max = (items.len() as f32 * ROW - list.h).max(0.0);
        self.tasks.scroll = self.tasks.scroll.min(max);
        let first = (self.tasks.scroll / ROW).floor() as usize;
        c.push_clip(list);
        let mut heading_i = items.iter().take(first).filter(|x| x.is_none()).count();
        for (n, item) in items.iter().enumerate().skip(first) {
            let y = list.y + n as f32 * ROW - self.tasks.scroll;
            if y > list.bottom() {
                break;
            }
            let r = Rect::new(list.x, y, list.w, ROW);
            let Some(k) = item else {
                let (name, count) = headings[heading_i];
                heading_i += 1;
                c.text(r.x + 8.0, r.y + 18.0, &format!("{name} ({count})"), 12.0, true, t.accent);
                continue;
            };
            let (_, p, shown) = &rows[*k];
            let sel = self.tasks.selected == Some(p.pid);
            let hov = r.contains(self.ui.mx, self.ui.my) && list.contains(self.ui.mx, self.ui.my);
            if sel {
                c.fill_rrect(r.inset(1.0), 6.0, [t.accent[0], t.accent[1], t.accent[2], 110]);
            } else if hov {
                c.fill_rrect(r.inset(1.0), 6.0, t.wash(18));
            }
            self.reg_crop(&format!("task row:{}", p.pid), r);
            if hov && self.ui.clicked {
                self.tasks.selected = Some(p.pid);
                self.tasks.force_armed = None;
                self.tasks.message = None;
            }
            let n = c.ellipsize(shown, 13.0, false, name_w - 20.0);
            c.text(r.x + 18.0, r.y + 18.0, &n, 13.0, false, t.text);
            // heat-mapped usage cells
            let cells = [
                (p.pid.to_string(), 0.0),
                (format!("{:.1}%", p.cpu), p.cpu / 25.0),
                (bytes(p.mem as f64), p.mem as f32 / (s.mem.total.max(1) as f32 * 0.12)),
                (p.disk.map(|d| format!("{}/s", bytes(d as f64))).unwrap_or_else(|| "—".into()), p.disk.unwrap_or(0.0) / 20.0e6),
                (p.gpu.map(|g| format!("{g:.0}%")).unwrap_or_else(|| "—".into()), p.gpu.unwrap_or(0.0) / 50.0),
                (p.gpu_mem.map(|m| bytes(m as f64)).unwrap_or_else(|| "—".into()), p.gpu_mem.unwrap_or(0) as f32 / (s.gpus.iter().filter_map(|g| g.mem_total).max().unwrap_or(8 << 30) as f32 * 0.25)),
            ];
            let mut x = r.x + name_w;
            for (j, (text, heat)) in cells.iter().enumerate() {
                let w = cols[j].2;
                if *heat > 0.01 {
                    c.fill_rrect(Rect::new(x + 2.0, r.y + 2.0, w - 4.0, ROW - 4.0), 4.0, [255, 170, 60, (20.0 + 110.0 * heat.min(1.0)) as u8]);
                }
                let tw = c.text_width(text, 12.5, false);
                c.text(x + w - 8.0 - tw, r.y + 18.0, text, 12.5, false, if j == 0 { t.text_dim } else { t.text });
                x += w;
            }
        }
        c.pop_clip();
        if max > 0.0 {
            let kh = (list.h * list.h / (items.len() as f32 * ROW)).max(24.0);
            c.fill_rrect(Rect::new(list.right() + 3.0, list.y + (list.h - kh) * self.tasks.scroll / max, 3.0, kh), 1.5, t.wash(90));
        }
        // footer: what is selected and what can be done with it
        let fy = body.bottom() - 36.0;
        let chosen = self.tasks.selected.and_then(|pid| s.procs.iter().find(|p| p.pid == pid));
        let info = match (&self.tasks.message, chosen) {
            (Some(m), _) => m.clone(),
            (None, Some(p)) => if p.cmd.is_empty() { p.name.clone() } else { p.cmd.clone() },
            (None, None) => format!("{} processes · {} threads · up {}", s.procs.iter().filter(|p| !p.kernel).count(), s.threads, uptime(s.uptime_s)),
        };
        let info = c.ellipsize(&info, 12.0, false, body.w - 250.0);
        c.text(body.x + 4.0, fy + 21.0, &info, 12.0, false, t.text_dim);
        if let Some(p) = chosen {
            let pid = p.pid;
            let armed = self.tasks.force_armed == Some(pid);
            let end = Rect::new(body.right() - 110.0, fy + 2.0, 110.0, 30.0);
            let force = Rect::new(end.x - 124.0, end.y, 116.0, 30.0);
            self.reg_crop("task end", end);
            self.reg_crop("task force", force);
            if self.ui.button(c, &t, base + 10, force, if armed { "Sure? Force" } else { "Force end" }, armed) {
                if armed {
                    self.end_task(pid, true);
                } else {
                    self.tasks.force_armed = Some(pid);
                }
            }
            if self.ui.button(c, &t, base + 11, end, "End task", true) {
                self.end_task(pid, false);
            }
        }
    }

    fn graph(&self, c: &mut Canvas, r: Rect, values: &[f32], max: f32, col: [u8; 4], grid: bool) {
        let t = &self.tokens;
        c.fill_rrect(r, 8.0, t.wash(12));
        c.stroke_rrect(r.inset(0.5), 8.0, 1.0, [col[0], col[1], col[2], 120]);
        if grid {
            for k in 1..4 {
                c.fill_rrect(Rect::new(r.x, r.y + r.h * k as f32 / 4.0, r.w, 1.0), 0.0, t.wash(22));
            }
            for k in 1..6 {
                c.fill_rrect(Rect::new(r.x + r.w * k as f32 / 6.0, r.y, 1.0, r.h), 0.0, t.wash(14));
            }
        }
        if values.len() < 2 || max <= 0.0 {
            return;
        }
        let step = r.w / (HISTORY - 1) as f32;
        let at = |k: usize, v: f32| (r.right() - (values.len() - 1 - k) as f32 * step, r.bottom() - 1.0 - (v / max).clamp(0.0, 1.0) * (r.h - 3.0));
        let line: Vec<(f32, f32)> = values.iter().enumerate().map(|(k, &v)| at(k, v)).collect();
        let mut area = line.clone();
        area.push((line[line.len() - 1].0, r.bottom() - 1.0));
        area.push((line[0].0, r.bottom() - 1.0));
        c.fill_poly(&area, [col[0], col[1], col[2], 56]);
        c.polyline(&line, 1.6, col);
    }

    fn draw_performance(&mut self, c: &mut Canvas, body: Rect, base: u32) {
        let t = self.tokens.clone();
        let Some(s) = self.tasks.snap.clone() else {
            c.text(body.x + 4.0, body.y + 40.0, "Reading the system…", 14.0, false, t.text_dim);
            return;
        };
        let _ = base;
        // the list of resources
        struct Item {
            name: String,
            value: String,
            key: String,
            percent: bool,
            col: [u8; 4],
            graph_title: String,
            device: String,
            facts: Vec<(&'static str, String)>,
            /// A second graph: (history series, its title).
            second: Option<(String, String)>,
        }
        let mem_pct = s.mem.used() as f32 / s.mem.total.max(1) as f32 * 100.0;
        let ghz = |m: Option<f32>| m.map(|m| format!("{:.2} GHz", m / 1000.0)).unwrap_or_else(|| "—".into());
        let procs = s.procs.iter().filter(|p| !p.kernel).count();
        let mut items = vec![
            Item { name: "CPU".into(), value: format!("{:.0}%  {}", s.cpu.usage, s.cpu.mhz.map(|m| format!("{:.1} GHz", m / 1000.0)).unwrap_or_default()), key: "cpu".into(), percent: true, col: [70, 170, 255, 255], graph_title: "% utilization".into(), device: s.cpu.model.clone(), facts: vec![
                ("Utilization", format!("{:.0}%", s.cpu.usage)), ("Speed", ghz(s.cpu.mhz)), ("Maximum speed", ghz(s.cpu.max_mhz)), ("Cores", s.cpu.cores.to_string()), ("Logical processors", s.cpu.threads.to_string()), ("Architecture", s.cpu.arch.clone()), ("Processes", procs.to_string()), ("Threads", s.threads.to_string()), ("Up time", uptime(s.uptime_s)), ("System", s.os.clone()), ("Kernel", s.kernel.clone()), ("Computer", s.host.clone())], second: None },
            Item { name: "Memory".into(), value: format!("{} / {} ({mem_pct:.0}%)", bytes(s.mem.used() as f64), bytes(s.mem.total as f64)), key: "mem".into(), percent: true, col: [170, 120, 255, 255], graph_title: "Memory in use".into(), device: format!("{} installed", bytes(s.mem.total as f64)), facts: vec![
                ("In use", bytes(s.mem.used() as f64)), ("Available", bytes(s.mem.available as f64)), ("Cached", bytes(s.mem.cached as f64)), ("Swap in use", bytes(s.mem.swap_total.saturating_sub(s.mem.swap_free) as f64)), ("Swap size", bytes(s.mem.swap_total as f64))], second: None },
        ];
        for (k, g) in s.gpus.iter().enumerate() {
            let pct = |v: Option<f32>| v.map(|v| format!("{v:.0}%"));
            let mhz = |v: Option<u32>| v.map(|v| format!("{v} MHz"));
            let mem = match (g.mem_used, g.mem_total) {
                (Some(u), Some(tot)) => Some(format!("{} / {}", bytes(u as f64), bytes(tot as f64))),
                _ => None,
            };
            // only what this adapter's driver actually reports
            let facts: Vec<(&'static str, String)> = [
                ("Utilization", Some(pct(g.usage).unwrap_or_else(|| "Not reported".into()))),
                ("Dedicated memory", mem.clone()),
                ("Temperature", g.temperature.map(|v| format!("{v:.0} °C"))),
                ("Video encode", pct(g.encoder)),
                ("Video decode", pct(g.decoder)),
                ("Memory controller", pct(g.mem_busy)),
                ("GPU clock", mhz(g.clock_mhz)),
                ("Memory clock", mhz(g.mem_clock_mhz)),
                ("Maximum clock", mhz(g.max_clock_mhz)),
                ("Power", g.power_w.map(|w| match g.power_limit_w { Some(l) => format!("{w:.0} / {l:.0} W"), None => format!("{w:.0} W") })),
                ("Fan", pct(g.fan)),
                ("Performance state", Some(g.pstate.clone()).filter(|v| !v.is_empty())),
                ("Bus", Some(g.pcie.clone()).filter(|v| !v.is_empty())),
                ("Address", Some(g.pdev.clone()).filter(|v| !v.is_empty())),
                ("Driver", Some(g.driver.clone()).filter(|v| !v.is_empty())),
                ("Video BIOS", Some(g.vbios.clone()).filter(|v| !v.is_empty())),
            ].into_iter().filter_map(|(k, v)| v.map(|v| (k, v))).collect();
            let value = match (g.usage, g.temperature) {
                (Some(u), Some(t)) => format!("{u:.0}%  {t:.0} °C"),
                (Some(u), None) => format!("{u:.0}%"),
                _ => "usage not reported".into(),
            };
            items.push(Item { name: format!("GPU {k}"), value, key: format!("gpu:{k}"), percent: true, col: [255, 100, 130, 255], graph_title: "% utilization".into(), device: g.name.clone(), facts, second: g.mem_total.map(|tot| (format!("gpumem:{k}"), format!("Dedicated memory ({})", bytes(tot as f64)))) });
        }
        for d in &s.disks {
            let mut facts = vec![("Read speed", format!("{}/s", bytes(d.read_bps as f64))), ("Write speed", format!("{}/s", bytes(d.write_bps as f64))), ("Active time", format!("{:.0}%", d.busy)), ("Capacity", bytes(d.size as f64)), ("Type", if d.solid_state { "Solid state".into() } else { "Hard disk".into() })];
            for v in s.volumes.iter().filter(|v| v.device.contains(&d.name)).take(4) {
                facts.push(("Volume", format!("{}  {} free of {} ({})", v.mount, bytes(v.free as f64), bytes(v.total as f64), v.kind)));
            }
            // volumes on mapped devices (encryption, LVM) are listed under the first disk
            if s.disks.first().is_some_and(|f| f.name == d.name) {
                for v in s.volumes.iter().filter(|v| !s.disks.iter().any(|d| v.device.contains(&d.name))).take(4) {
                    facts.push(("Volume", format!("{}  {} free of {} ({})", v.mount, bytes(v.free as f64), bytes(v.total as f64), v.kind)));
                }
            }
            items.push(Item { name: format!("Disk ({})", d.name), value: format!("{}/s", bytes((d.read_bps + d.write_bps) as f64)), key: format!("disk:{}", d.name), percent: false, col: [80, 200, 120, 255], graph_title: "Transfer rate".into(), device: if d.model.is_empty() { d.name.clone() } else { d.model.clone() }, facts, second: None });
        }
        for n in &s.nets {
            items.push(Item { name: format!("{} ({})", if n.wireless { "Wi-Fi" } else { "Network" }, n.name), value: if n.up { format!("↓ {}/s  ↑ {}/s", bytes(n.rx_bps as f64), bytes(n.tx_bps as f64)) } else { "Not connected".into() }, key: format!("net:{}", n.name), percent: false, col: [255, 170, 60, 255], graph_title: "Throughput".into(), device: n.name.clone(), facts: vec![
                ("Receiving", format!("{}/s", bytes(n.rx_bps as f64))), ("Sending", format!("{}/s", bytes(n.tx_bps as f64))), ("State", if n.up { "Connected".into() } else { "Not connected".into() }), ("Link speed", n.link_mbps.map(|m| format!("{m} Mbit/s")).unwrap_or_else(|| "—".into())), ("Hardware address", n.mac.clone())], second: None });
        }
        self.tasks.perf = self.tasks.perf.min(items.len() - 1);
        let side = Rect::new(body.x, body.y, 214.0, body.h);
        let h = ((side.h - 4.0) / items.len() as f32).clamp(44.0, 64.0);
        let max_scroll = (items.len() as f32 * h - side.h).max(0.0);
        self.tasks.scroll = self.tasks.scroll.min(max_scroll);
        c.push_clip(side);
        for (k, it) in items.iter().enumerate() {
            let r = Rect::new(side.x, side.y + k as f32 * h - self.tasks.scroll, side.w - 8.0, h - 4.0);
            let sel = self.tasks.perf == k;
            let hov = r.contains(self.ui.mx, self.ui.my) && side.contains(self.ui.mx, self.ui.my);
            if sel || hov {
                c.fill_rrect(r, 10.0, t.wash(if sel { 34 } else { 18 }));
            }
            self.reg_crop(&format!("perf:{}", it.name), r);
            if hov && self.ui.clicked {
                self.tasks.perf = k;
            }
            let hist = self.tasks.history.get(&it.key).cloned().unwrap_or_default();
            let top = if it.percent { 100.0 } else { hist.iter().copied().fold(64.0 * 1024.0, f32::max) };
            self.graph(c, Rect::new(r.x + 6.0, r.y + 7.0, 54.0, r.h - 14.0), &hist, top, it.col, false);
            let n = c.ellipsize(&it.name, 13.0, true, r.w - 74.0);
            c.text(r.x + 68.0, r.y + r.h / 2.0 - 3.0, &n, 13.0, true, t.text);
            let v = c.ellipsize(&it.value, 11.0, false, r.w - 74.0);
            c.text(r.x + 68.0, r.y + r.h / 2.0 + 14.0, &v, 11.0, false, t.text_dim);
        }
        c.pop_clip();
        // the chosen resource: title, graph, facts
        let it = &items[self.tasks.perf];
        let main = Rect::new(side.right() + 10.0, body.y, body.w - side.w - 10.0, body.h);
        c.text(main.x, main.y + 22.0, &it.name, 22.0, true, t.text);
        let title_w = c.text_width(&it.name, 22.0, true);
        let dev = c.ellipsize(&it.device, 13.0, false, main.w - title_w - 20.0);
        let dw = c.text_width(&dev, 13.0, false);
        c.text(main.right() - dw, main.y + 20.0, &dev, 13.0, false, t.text_dim);
        let hist = self.tasks.history.get(&it.key).cloned().unwrap_or_default();
        let top = if it.percent { 100.0 } else { hist.iter().copied().fold(64.0 * 1024.0, f32::max) * 1.15 };
        let columns = if main.w >= 480.0 { 3 } else { 2 };
        // the graphs take what the facts leave
        let fact_rows = it.facts.len().div_ceil(columns) as f32;
        let graphs = if it.second.is_some() { 2.0 } else { 1.0 };
        let room = main.h - 48.0 - fact_rows * 36.0 - graphs * 40.0;
        let gh = (room / graphs).clamp(54.0, main.h * 0.5);
        let g = Rect::new(main.x, main.y + 48.0, main.w, gh);
        c.text(main.x, g.y - 6.0, &it.graph_title, 11.0, false, t.text_dim);
        let scale = if it.percent { "100%".to_string() } else { format!("{}/s", bytes(top as f64)) };
        let sw = c.text_width(&scale, 11.0, false);
        c.text(main.right() - sw, g.y - 6.0, &scale, 11.0, false, t.text_dim);
        self.graph(c, g, &hist, top, it.col, true);
        c.text(main.x, g.bottom() + 15.0, "60 seconds", 11.0, false, t.text_dim);
        let zero_w = c.text_width("now", 11.0, false);
        c.text(main.right() - zero_w, g.bottom() + 15.0, "now", 11.0, false, t.text_dim);
        let mut below = g.bottom() + 24.0;
        if let Some((key, title)) = &it.second {
            let g2 = Rect::new(main.x, below + 16.0, main.w, gh);
            c.text(main.x, g2.y - 6.0, title, 11.0, false, t.text_dim);
            let hist = self.tasks.history.get(key).cloned().unwrap_or_default();
            self.graph(c, g2, &hist, 100.0, [170, 120, 255, 255], true);
            below = g2.bottom() + 8.0;
        }
        // facts in columns; long ones (volumes) take a full line
        let mut y = below + 14.0;
        let mut col = 0;
        for (label, value) in &it.facts {
            let wide = *label == "Volume" || *label == "System";
            if wide && col > 0 {
                col = 0;
                y += 36.0;
            }
            if y + 18.0 > main.bottom() {
                break;
            }
            let w = if wide { main.w } else { main.w / columns as f32 };
            let x = main.x + col as f32 * main.w / columns as f32;
            c.text(x, y, label, 11.0, false, t.text_dim);
            let v = c.ellipsize(value, 14.0, true, w - 12.0);
            c.text(x, y + 17.0, &v, 14.0, true, t.text);
            if wide || col + 1 == columns {
                col = 0;
                y += 36.0;
            } else {
                col += 1;
            }
        }
    }

    fn draw_startup(&mut self, c: &mut Canvas, body: Rect, base: u32) {
        let t = self.tokens.clone();
        if self.clock_ms - self.tasks.entries_at > 3000.0 || self.tasks.entries_at < 0.0 {
            self.refresh_startup();
        }
        let dirs = crate::apps::autostart_dirs();
        c.text(body.x + 4.0, body.y + 14.0, "These start when you sign in. Changes apply from the next sign-in.", 12.5, false, t.text_dim);
        // ---- add: an installed app, or your own command or script
        let add = Rect::new(body.x, body.bottom() - 92.0, body.w, 92.0);
        let list = Rect::new(body.x, body.y + 26.0, body.w, add.y - body.y - 34.0);
        let entries = self.tasks.entries.clone();
        let row_h = 46.0;
        let max = (entries.len() as f32 * row_h - list.h).max(0.0);
        self.tasks.scroll = self.tasks.scroll.min(max);
        c.push_clip(list);
        let mut act: Option<(String, u8)> = None;
        if entries.is_empty() {
            c.text(list.x + 8.0, list.y + 30.0, "Nothing starts automatically yet.", 14.0, false, t.text);
        }
        for (k, e) in entries.iter().enumerate() {
            let r = Rect::new(list.x, list.y + k as f32 * row_h - self.tasks.scroll, list.w - 8.0, row_h - 4.0);
            if r.bottom() < list.y || r.y > list.bottom() {
                continue;
            }
            let inside = list.contains(self.ui.mx, self.ui.my);
            c.fill_rrect(r, 10.0, t.wash(14));
            let n = c.ellipsize(&e.name, 14.0, true, r.w - 310.0);
            c.text(r.x + 12.0, r.y + 18.0, &n, 14.0, true, if e.enabled { t.text } else { t.text_dim });
            let source = if e.custom { "Added by you" } else if e.system { "System" } else { "Yours" };
            let detail = format!("{source}{}  ·  {}", if e.other_desktop { " · other desktops only" } else { "" }, e.command);
            let d = c.ellipsize(&detail, 11.5, false, r.w - 310.0);
            c.text(r.x + 12.0, r.y + 34.0, &d, 11.5, false, t.text_dim);
            let tg = Rect::new(r.right() - 56.0, r.y + 8.0, 44.0, 26.0);
            let state = if e.other_desktop { "Not in Nacre" } else if e.enabled { "Enabled" } else { "Disabled" };
            let sw = c.text_width(state, 12.0, false);
            c.text(tg.x - 10.0 - sw, r.y + 26.0, state, 12.0, false, t.text_dim);
            let (hx, hy, hc) = (self.ui.mx, self.ui.my, self.ui.clicked);
            if !inside {
                (self.ui.mx, self.ui.my, self.ui.clicked) = (-1000.0, -1000.0, false);
            }
            let id = base + 100 + k as u32 * 3;
            self.reg_crop(&format!("startup toggle:{}", e.file), tg);
            if self.ui.toggle(c, &t, id, tg, e.enabled) != e.enabled {
                act = Some((e.file.clone(), if e.enabled { 0 } else { 1 }));
            }
            let run = Rect::new(tg.x - 168.0, r.y + 7.0, 58.0, 28.0);
            self.reg_crop(&format!("startup run:{}", e.file), run);
            if self.ui.button(c, &t, id + 1, run, "Run", false) {
                act = Some((e.file.clone(), 3));
            }
            if !e.system {
                let armed = self.tasks.remove_armed.as_deref() == Some(&e.file);
                let rm = Rect::new(run.x - 82.0, run.y, 76.0, 28.0);
                self.reg_crop(&format!("startup remove:{}", e.file), rm);
                if self.ui.button(c, &t, id + 2, rm, if armed { "Sure?" } else { "Remove" }, armed) {
                    act = Some((e.file.clone(), 2));
                }
            }
            (self.ui.mx, self.ui.my, self.ui.clicked) = (hx, hy, hc);
        }
        c.pop_clip();
        let mut result: Option<Result<(), String>> = None;
        if let Some((file, what)) = act {
            match what {
                0 | 1 => result = Some(startup::set_enabled(&dirs, &file, what == 1)),
                2 => {
                    if self.tasks.remove_armed.as_deref() == Some(file.as_str()) {
                        result = Some(startup::remove(&dirs, &file));
                        self.tasks.remove_armed = None;
                    } else {
                        self.tasks.remove_armed = Some(file);
                    }
                }
                _ => {
                    if let Some(e) = entries.iter().find(|e| e.file == file) {
                        let argv = crate::apps::split_exec(&e.command);
                        if !argv.is_empty() {
                            self.events.push(ShellEvent::Launch { argv });
                            self.tasks.message = Some(format!("Started {}", e.name));
                        }
                    }
                }
            }
        }
        // ---- the add form
        c.fill_rrect(add, 12.0, t.wash(16));
        c.text(add.x + 12.0, add.y + 20.0, "Add", 12.0, true, t.accent);
        self.field(c, Rect::new(add.x + 12.0, add.y + 28.0, 170.0, 30.0), 2, "Name", "startup name");
        self.field(c, Rect::new(add.x + 190.0, add.y + 28.0, add.w - 190.0 - 12.0 - 96.0, 30.0), 3, "Command, or the path of a script (~/startup.sh)", "startup command");
        let go = Rect::new(add.right() - 96.0, add.y + 28.0, 84.0, 30.0);
        self.reg_crop("startup add", go);
        let submit = self.ui.button(c, &t, base + 20, go, "Add", true) || (self.tasks.focus == 3 && self.ui.activate);
        if submit {
            let argv = if self.tasks.new_command.trim().is_empty() { vec![] } else { startup::argv_for_command(&self.tasks.new_command) };
            let r = startup::add(&dirs, &self.tasks.new_name, &argv);
            if r.is_ok() {
                self.tasks.new_name.clear();
                self.tasks.new_command.clear();
                self.tasks.focus = 0;
            }
            result = Some(r.map(|_| ()));
        }
        // installed applications, one click
        let apps = Rect::new(add.x + 12.0, add.y + 62.0, 230.0, 24.0);
        self.reg_crop("startup app", apps);
        let hov = apps.contains(self.ui.mx, self.ui.my);
        glass_ui::dropdown::button(c, &t, apps, "Add an installed app…", hov, false);
        if let Some((key, _)) = &self.dropdown {
            if key == "startup apps" {
                self.dropdown_seen = true;
            }
        } else if hov && self.ui.clicked && !self.installed.is_empty() {
            let names = self.installed.iter().map(|a| a.name.clone()).collect();
            self.dropdown = Some(("startup apps".into(), glass_ui::dropdown::Dropdown::new(names, 0, apps)));
            self.dropdown_seen = true;
            self.ui.clicked = false;
        }
        if self.dropdown_pick.as_ref().is_some_and(|(k, _)| k == "startup apps") {
            if let Some((_, k)) = self.dropdown_pick.take() {
                if let Some(a) = self.installed.get(k) {
                    result = Some(startup::add(&dirs, &a.name, &crate::apps::launch_argv(a)).map(|_| ()));
                }
            }
        }
        if let Some(r) = result {
            self.tasks.message = r.err();
            self.refresh_startup();
        }
        if let Some(m) = &self.tasks.message {
            let m = c.ellipsize(m, 12.0, false, add.w - 280.0);
            c.text(apps.right() + 14.0, apps.y + 16.0, &m, 12.0, false, t.text_dim);
        }
    }
}
