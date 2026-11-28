//! The partition editor: a disk drawn as a bar, its partitions listed below, changes queued and applied together.
//! Used by the installer (to choose where Nacre goes) and by Recovery.
use crate::disks::{self, Change, Device, Fs, Part, free, next_number, size_text};
use crate::{Event, execute};
use glass_ui::{Canvas, Rect, Tokens};
use std::sync::mpsc::{Receiver, channel};

#[derive(Clone, Debug, PartialEq)]
pub enum Selected {
    Nothing,
    Part(String),
    /// A free stretch by its start.
    Free(u64),
}
/// What a partition is chosen for (by the installer).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roles {
    pub system: Option<String>,
    pub boot: Option<String>,
    pub efi: Option<String>,
}

pub struct Editor {
    pub devices: Vec<Device>,
    pub disk: usize,
    pub selected: Selected,
    pub changes: Vec<Change>,
    pub roles: Roles,
    /// Show the "use for" buttons.
    pub choosing: bool,
    /// Size of the partition about to be made, in percent of the free stretch.
    pub new_size: u32,
    pub new_fs: usize,
    pub message: Option<(String, bool)>,
    /// Apply asks once more before doing anything.
    pub armed: bool,
    running: Option<Receiver<Event>>,
    pub progress: String,
    /// Where disks are read from (tests give their own).
    pub reader: fn() -> Vec<Device>,
}

const COLORS: [(&str, [u8; 4]); 8] = [("ext4", [90, 140, 240, 255]), ("vfat", [90, 190, 120, 255]), ("ntfs", [70, 190, 200, 255]), ("exfat", [150, 190, 90, 255]), ("btrfs", [240, 150, 70, 255]), ("swap", [220, 100, 100, 255]), ("crypto_LUKS", [170, 110, 220, 255]), ("", [130, 136, 150, 255])];
fn color(fs: &str) -> [u8; 4] {
    COLORS.iter().find(|c| c.0 == fs).map_or([180, 150, 110, 255], |c| c.1)
}

impl Editor {
    pub fn new(reader: fn() -> Vec<Device>) -> Editor {
        let devices = reader();
        let disk = devices.iter().position(|d| !d.is_live_medium()).unwrap_or(0);
        Editor { devices, disk, selected: Selected::Nothing, changes: vec![], roles: Roles::default(), choosing: false, new_size: 100, new_fs: 0, message: None, armed: false, running: None, progress: String::new(), reader }
    }
    /// The disks with the queued changes applied to the picture.
    pub fn shown(&self) -> Vec<Device> {
        disks::preview(&self.devices, &self.changes)
    }
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }
    fn queue(&mut self, c: Change) {
        match disks::refused(&self.shown(), &c) {
            Some(why) => self.message = Some((why, false)),
            None => {
                self.changes.push(c);
                self.message = None;
                self.armed = false;
                self.forget_missing();
            }
        }
    }
    /// Roles and selections pointing at partitions that are gone are dropped.
    fn forget_missing(&mut self) {
        let have: Vec<String> = self.shown().iter().flat_map(|d| d.parts.iter().map(|p| p.path.clone())).collect();
        for r in [&mut self.roles.system, &mut self.roles.boot, &mut self.roles.efi] {
            if r.as_ref().is_some_and(|p| !have.contains(p)) {
                *r = None;
            }
        }
        if matches!(&self.selected, Selected::Part(p) if !have.contains(p)) {
            self.selected = Selected::Nothing;
        }
    }
    /// A control was clicked.
    pub fn press(&mut self, name: &str) {
        if self.busy() {
            return;
        }
        let shown = self.shown();
        let Some(d) = shown.get(self.disk.min(shown.len().saturating_sub(1))).cloned() else {
            if name == "reread" {
                self.devices = (self.reader)();
            }
            return;
        };
        let (kind, rest) = name.split_once(':').unwrap_or((name, ""));
        match kind {
            "disk" => {
                self.disk = rest.parse().unwrap_or(0);
                self.selected = Selected::Nothing;
                self.armed = false;
            }
            "part" => self.selected = Selected::Part(rest.to_string()),
            "free" => {
                self.selected = Selected::Free(rest.parse().unwrap_or(0));
                self.new_size = 100;
            }
            "table" => self.queue(Change::NewTable(d.path.clone())),
            "delete" => {
                if let Selected::Part(p) = &self.selected {
                    if let Some(part) = d.parts.iter().find(|x| &x.path == p) {
                        self.queue(Change::Delete { disk: d.path.clone(), number: part.number });
                    }
                }
            }
            "fs" => self.new_fs = (self.new_fs + if rest == "-" { Fs::ALL.len() - 1 } else { 1 }) % Fs::ALL.len(),
            "size" => self.new_size = if rest == "-" { self.new_size.saturating_sub(10).max(5) } else { (self.new_size + 10).min(100) },
            "create" => {
                if let Selected::Free(start) = self.selected {
                    if let Some((_, room)) = free(&d).into_iter().find(|f| f.0 == start) {
                        let size = if self.new_size >= 100 { room } else { (room / 100 * u64::from(self.new_size) / disks::MIB) * disks::MIB };
                        let number = next_number(&d);
                        self.queue(Change::Create { disk: d.path.clone(), number, start, size, fs: Fs::ALL[self.new_fs] });
                        self.selected = Selected::Part(crate::partition(&d.path, number));
                    }
                }
            }
            "format" => {
                if let Selected::Part(p) = self.selected.clone() {
                    self.queue(Change::Format { path: p, fs: Fs::ALL[self.new_fs] });
                }
            }
            "role" => {
                if let Selected::Part(p) = self.selected.clone() {
                    let set = |r: &mut Option<String>| *r = if r.as_deref() == Some(p.as_str()) { None } else { Some(p.clone()) };
                    // one job per partition
                    for r in [&mut self.roles.system, &mut self.roles.boot, &mut self.roles.efi] {
                        if r.as_deref() == Some(p.as_str()) {
                            *r = None;
                        }
                    }
                    match rest {
                        "system" => set(&mut self.roles.system),
                        "boot" => set(&mut self.roles.boot),
                        _ => set(&mut self.roles.efi),
                    }
                }
            }
            "undo" => {
                self.changes.pop();
                self.armed = false;
                self.forget_missing();
            }
            "reread" => {
                self.devices = (self.reader)();
                self.changes.clear();
                self.message = None;
                self.forget_missing();
            }
            "apply" => {
                if self.changes.is_empty() {
                } else if !self.armed {
                    self.armed = true;
                } else {
                    self.apply();
                }
            }
            _ => {}
        }
    }
    fn apply(&mut self) {
        self.armed = false;
        let steps = disks::steps(&self.changes);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = execute(&steps, "/mnt", |e| {
                let _ = tx.send(e);
            });
        });
        self.running = Some(rx);
        self.message = None;
    }
    /// Take in progress from applying changes. True if the picture changed.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.running else { return false };
        let mut changed = false;
        let mut done = None;
        while let Ok(e) = rx.try_recv() {
            changed = true;
            match e {
                Event::Step { index, total, title } => self.progress = format!("{index} of {total}: {title}"),
                Event::Failed(m) => done = Some((format!("Stopped: {m}"), false)),
                Event::Finished => done = Some(("All changes were made.".into(), true)),
                Event::Line(_) => {}
            }
        }
        if let Some(m) = done {
            self.running = None;
            self.devices = (self.reader)();
            self.changes.clear();
            self.message = Some(m);
            self.forget_missing();
        }
        changed
    }
    /// Draw into `area`; returns the controls' places for clicking.
    pub fn draw(&self, c: &mut Canvas, area: Rect, t: &Tokens, mouse: (f32, f32)) -> Vec<(String, Rect)> {
        let mut hits: Vec<(String, Rect)> = vec![];
        let shown = self.shown();
        let button = |c: &mut Canvas, hits: &mut Vec<(String, Rect)>, name: &str, r: Rect, label: &str, primary: bool| {
            let hover = r.contains(mouse.0, mouse.1);
            c.fill_rrect(r, 8.0, if primary { t.accent } else if hover { t.control_hover } else { t.control_fill });
            let label = c.ellipsize(label, 12.5, true, r.w - 8.0);
            let w = c.text_width(&label, 12.5, true);
            c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 12.5, true, if primary { [255, 255, 255, 255] } else { t.text });
            hits.push((name.to_string(), r));
        };
        // the disks
        let mut x = area.x;
        for (i, d) in shown.iter().enumerate() {
            let label = format!("{}  {}", d.path.trim_start_matches("/dev/"), size_text(d.size));
            let w = c.text_width(&label, 12.5, true) + 24.0;
            if x + w > area.right() - 90.0 {
                break;
            }
            button(c, &mut hits, &format!("disk:{i}"), Rect::new(x, area.y, w, 28.0), &label, i == self.disk);
            x += w + 6.0;
        }
        button(c, &mut hits, "reread", Rect::new(area.right() - 82.0, area.y, 82.0, 28.0), "Re-read", false);
        let Some(d) = shown.get(self.disk.min(shown.len().saturating_sub(1))) else {
            c.text(area.x, area.y + 70.0, "No disk was found.", 14.0, false, t.text);
            return hits;
        };
        let about = format!("{}{}{}", if d.model.is_empty() { "Disk" } else { &d.model }, if d.removable { "  ·  removable" } else { "" }, if d.is_live_medium() { "  ·  Nacre is running from this one" } else { "" });
        let about = c.ellipsize(&about, 12.0, false, area.w);
        c.text(area.x, area.y + 46.0, &about, 12.0, false, t.text_dim);
        // the bar: partitions and free space in proportion (but never invisibly thin)
        let bar = Rect::new(area.x, area.y + 54.0, area.w, 44.0);
        c.fill_rrect(bar, 8.0, t.wash(24));
        let mut pieces: Vec<(u64, u64, Option<&Part>)> = d.parts.iter().map(|p| (p.start, p.size, Some(p))).chain(free(d).into_iter().map(|f| (f.0, f.1, None))).collect();
        pieces.sort_by_key(|p| p.0);
        let total: f32 = pieces.iter().map(|p| (p.1 as f32 / d.size.max(1) as f32).max(0.03)).sum();
        let mut bx = bar.x;
        for (start, size, part) in &pieces {
            let w = (*size as f32 / d.size.max(1) as f32).max(0.03) / total.max(0.001) * bar.w;
            let r = Rect::new(bx + 1.0, bar.y + 2.0, (w - 2.0).max(2.0), bar.h - 4.0);
            bx += w;
            let (name, on) = match part {
                Some(p) => {
                    c.fill_rrect(r, 6.0, color(&p.fs));
                    (format!("part:{}", p.path), self.selected == Selected::Part(p.path.clone()))
                }
                None => {
                    c.fill_rrect(r, 6.0, t.wash(14));
                    c.stroke_rrect(r.inset(0.5), 6.0, 1.0, t.wash(60));
                    (format!("free:{start}"), self.selected == Selected::Free(*start))
                }
            };
            if on {
                c.stroke_rrect(r.inset(1.0), 5.0, 2.5, [255, 255, 255, 255]);
            }
            let label = part.map_or_else(|| "free".to_string(), |p| p.path.rsplit('/').next().unwrap_or("").to_string());
            if r.w > 36.0 {
                let label = c.ellipsize(&label, 11.0, true, r.w - 6.0);
                let lw = c.text_width(&label, 11.0, true);
                c.text(r.x + (r.w - lw) / 2.0, r.y + r.h / 2.0 + 4.0, &label, 11.0, true, if part.is_some() { [255, 255, 255, 255] } else { t.text_dim });
            }
            hits.push((name, r));
        }
        // the list
        let list = Rect::new(area.x, bar.bottom() + 8.0, area.w, (area.h - (bar.bottom() - area.y) - 8.0 - 96.0).max(60.0));
        let row_h = (list.h / (pieces.len().max(1) as f32)).clamp(20.0, 30.0);
        c.push_clip(list);
        if !d.whole.is_empty() {
            for (k, line) in [format!("This disk holds a {} file system without partitions.", d.whole), "A new partition table erases it.".to_string()].iter().enumerate() {
                let line = c.ellipsize(line, 13.0, false, list.w - 16.0);
                c.text(list.x + 8.0, list.y + 20.0 + k as f32 * 22.0, &line, 13.0, false, if k == 0 { t.text } else { t.text_dim });
            }
        }
        for (i, (start, size, part)) in pieces.iter().enumerate() {
            let r = Rect::new(list.x, list.y + i as f32 * row_h, list.w, row_h - 2.0);
            if r.y > list.bottom() {
                break;
            }
            let (name, on) = match part {
                Some(p) => (format!("part:{}", p.path), self.selected == Selected::Part(p.path.clone())),
                None => (format!("free:{start}"), self.selected == Selected::Free(*start)),
            };
            if on {
                c.fill_rrect(r, 6.0, [t.accent[0], t.accent[1], t.accent[2], 70]);
            }
            let ty = r.y + r.h / 2.0 + 4.5;
            match part {
                Some(p) => {
                    c.fill_rrect(Rect::new(r.x + 6.0, r.y + r.h / 2.0 - 5.0, 10.0, 10.0), 3.0, color(&p.fs));
                    c.text(r.x + 24.0, ty, p.path.rsplit('/').next().unwrap_or(""), 12.5, true, t.text);
                    let fs = if p.fs.is_empty() { "unformatted" } else { &p.fs };
                    c.text(r.x + r.w * 0.22, ty, fs, 12.5, false, t.text);
                    let about = [p.label.clone(), p.kind.clone(), p.mounts.first().map(|m| format!("in use at {m}")).unwrap_or_default(), if p.pending { "(not yet made)".into() } else { String::new() }].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                    let about = c.ellipsize(&about, 11.5, false, r.w * 0.34);
                    c.text(r.x + r.w * 0.36, ty, &about, 11.5, false, t.text_dim);
                    for (role, label) in [(&self.roles.system, "System"), (&self.roles.boot, "Boot"), (&self.roles.efi, "EFI")] {
                        if role.as_deref() == Some(p.path.as_str()) {
                            let tag = Rect::new(r.x + r.w * 0.72, r.y + 2.0, 62.0, r.h - 4.0);
                            c.fill_rrect(tag, 6.0, t.accent);
                            let lw = c.text_width(label, 11.0, true);
                            c.text(tag.x + (tag.w - lw) / 2.0, tag.y + tag.h / 2.0 + 4.0, label, 11.0, true, [255, 255, 255, 255]);
                        }
                    }
                }
                None => {
                    c.text(r.x + 24.0, ty, "Free space", 12.5, false, t.text_dim);
                }
            }
            let s = size_text(*size);
            let sw = c.text_width(&s, 12.5, false);
            c.text(r.right() - sw - 8.0, ty, &s, 12.5, false, t.text);
            if r.bottom() <= list.bottom() + 1.0 {
                hits.push((name, r));
            }
        }
        c.pop_clip();
        // actions for the selection, then the queue
        let ay = list.bottom() + 8.0;
        if let Some((m, good)) = &self.message {
            let m = c.ellipsize(m, 12.0, false, area.w);
            c.text(area.x, ay + 52.0, &m, 12.0, false, if *good { t.accent } else { t.danger });
        } else if self.busy() {
            let p = c.ellipsize(&self.progress, 12.0, false, area.w);
            c.text(area.x, ay + 52.0, &p, 12.0, false, t.text);
        }
        let mut x = area.x;
        let mut act = |c: &mut Canvas, hits: &mut Vec<(String, Rect)>, name: &str, label: &str, w: f32, primary: bool| {
            button(c, hits, name, Rect::new(x, ay, w, 30.0), label, primary);
            x += w + 6.0;
        };
        let fs = Fs::ALL[self.new_fs].label();
        match &self.selected {
            Selected::Free(_) => {
                act(c, &mut hits, "size:-", "−", 30.0, false);
                act(c, &mut hits, "create", &format!("New partition, {}%", self.new_size), 170.0, true);
                act(c, &mut hits, "size:+", "+", 30.0, false);
                act(c, &mut hits, "fs:+", fs, 130.0, false);
            }
            Selected::Part(_) => {
                act(c, &mut hits, "delete", "Delete", 70.0, false);
                act(c, &mut hits, "fs:+", fs, 120.0, false);
                act(c, &mut hits, "format", "Format", 70.0, false);
                if self.choosing {
                    act(c, &mut hits, "role:system", "Use for Nacre", 112.0, true);
                    act(c, &mut hits, "role:efi", "EFI", 44.0, false);
                    act(c, &mut hits, "role:boot", "Boot", 50.0, false);
                }
            }
            Selected::Nothing => {
                act(c, &mut hits, "table", "New partition table…", 160.0, false);
            }
        }
        let qy = area.bottom() - 30.0;
        let queued = match self.changes.last() {
            None => "No changes queued.".to_string(),
            Some(last) => format!("{} change{} queued · last: {}", self.changes.len(), if self.changes.len() == 1 { "" } else { "s" }, last.text()),
        };
        let queued = c.ellipsize(&queued, 12.0, false, area.w - 260.0);
        c.text(area.x, qy + 20.0, &queued, 12.0, false, t.text_dim);
        if !self.changes.is_empty() && !self.busy() {
            button(c, &mut hits, "undo", Rect::new(area.right() - 244.0, qy, 70.0, 30.0), "Undo", false);
            button(c, &mut hits, "apply", Rect::new(area.right() - 168.0, qy, 168.0, 30.0), if self.armed { "Yes, change the disk" } else { "Apply changes…" }, true);
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn click(e: &mut Editor, c: &mut Canvas, name: &str) {
        let hits = e.draw(c, Rect::new(10.0, 10.0, 580.0, 420.0), &Tokens::from_settings(&glass_ui::Settings::default()), (-1.0, -1.0));
        assert!(hits.iter().any(|h| h.0 == name), "no control {name}: {:?}", hits.iter().map(|h| h.0.clone()).collect::<Vec<_>>());
        e.press(name);
    }
    #[test]
    fn partitions_are_made_chosen_and_taken_back() {
        let mut e = Editor::new(crate::disks::tests::sample);
        e.choosing = true;
        let mut c = Canvas::new(600, 450);
        let start = free(&e.devices[0])[1].0;
        click(&mut e, &mut c, &format!("free:{start}"));
        click(&mut e, &mut c, "size:-");
        click(&mut e, &mut c, "size:-");
        click(&mut e, &mut c, "create");
        assert_eq!(e.changes.len(), 1);
        assert_eq!(e.selected, Selected::Part("/dev/nvme0n1p2".into()));
        click(&mut e, &mut c, "role:system");
        click(&mut e, &mut c, "part:/dev/nvme0n1p1");
        click(&mut e, &mut c, "role:efi");
        assert_eq!((e.roles.system.as_deref(), e.roles.efi.as_deref()), (Some("/dev/nvme0n1p2"), Some("/dev/nvme0n1p1")));
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            c.clear();
            e.draw(&mut c, Rect::new(10.0, 10.0, 580.0, 420.0), &Tokens::from_settings(&glass_ui::Settings::default()), (-1.0, -1.0));
            std::fs::create_dir_all(&dir).unwrap();
            c.save_png(&std::path::Path::new(&dir).join("partition-editor.png")).unwrap();
        }
        // apply asks twice
        click(&mut e, &mut c, "apply");
        assert!(e.armed && !e.busy());
        click(&mut e, &mut c, "undo");
        assert!(e.changes.is_empty() && e.roles.system.is_none() && e.roles.efi.is_some(), "what was undone is forgotten");
        // the medium itself is refused
        click(&mut e, &mut c, "disk:1");
        click(&mut e, &mut c, "table");
        assert!(e.changes.is_empty() && e.message.as_ref().is_some_and(|m| !m.1));
    }
}
