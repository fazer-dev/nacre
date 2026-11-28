//! Settings → Printers: the printers, which is the default, each one's own settings, the queue, adding and removing.
//! Changes that need an administrator open a terminal window; the rest (default printer, a printer's settings,
//! cancelling your job) are done directly.
use super::*;
use super::settings_ui::row_h;
use glass_pkg::{Change, System};
use glass_print::cups::{self, Choice, QueuedJob, Service};
use std::sync::mpsc::{Receiver, Sender, channel};

pub struct Snapshot {
    pub service: Service,
    pub jobs: Vec<QueuedJob>,
}
enum Msg {
    Snapshot(Snapshot),
    Options(String, Vec<Choice>),
    Found(Vec<(String, String)>),
    Changed(Result<(), String>),
}

pub struct PrintersState {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub seen: Option<Snapshot>,
    asking: bool,
    /// The printer whose settings are shown, and those settings.
    pub open: Option<(String, Vec<Choice>)>,
    pub found: Option<Vec<(String, String)>>,
    pub searching: bool,
    pub note: Option<String>,
}
impl Default for PrintersState {
    fn default() -> Self {
        let (tx, rx) = channel();
        PrintersState { tx, rx, seen: None, asking: false, open: None, found: None, searching: false, note: None }
    }
}

impl Desktop {
    fn printer_task(&self, f: impl FnOnce(&dyn System) -> Msg + Send + 'static) {
        let Some(system) = self.updates.system() else { return };
        let tx = self.printers.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f(system.as_ref()));
        });
    }
    /// Ask the print service again.
    pub fn refresh_printers(&mut self) {
        if self.printers.asking || self.updates.system().is_none() || self.indexing {
            return;
        }
        self.printers.asking = true;
        self.printer_task(|s| Msg::Snapshot(Snapshot { service: cups::service(s), jobs: cups::jobs(s) }));
    }
    pub fn printers_busy(&self) -> bool {
        self.printers.asking || self.printers.searching
    }
    pub(super) fn tick_printers(&mut self) {
        while let Ok(m) = self.printers.rx.try_recv() {
            match m {
                Msg::Snapshot(s) => {
                    self.printers.asking = false;
                    self.printers.seen = Some(s);
                }
                Msg::Options(name, choices) => {
                    if let Some(open) = self.printers.open.as_mut().filter(|o| o.0 == name) {
                        open.1 = choices;
                    }
                }
                Msg::Found(f) => {
                    self.printers.searching = false;
                    self.printers.found = Some(f);
                }
                Msg::Changed(r) => {
                    self.printers.note = r.err();
                    self.refresh_printers();
                    if let Some((name, _)) = self.printers.open.clone() {
                        self.printer_task(move |s| Msg::Options(name.clone(), cups::options(s, &name)));
                    }
                }
            }
        }
    }
    /// Make a change: in a terminal when it needs an administrator, otherwise here.
    fn printer_change(&mut self, change: Result<Change, String>) {
        let change = match change {
            Ok(c) => c,
            Err(e) => {
                self.printers.note = Some(e);
                return;
            }
        };
        if change.terminal {
            let Some(system) = self.updates.system() else { return };
            match glass_pkg::in_terminal(system.as_ref(), &change) {
                Ok(argv) => {
                    self.events.push(ShellEvent::Launch { argv });
                    self.printers.note = Some(format!("{} in a terminal window. Press Refresh when it has finished.", change.title));
                }
                Err(e) => self.printers.note = Some(e),
            }
        } else {
            self.printer_task(move |s| {
                let argv: Vec<&str> = change.argv.iter().map(String::as_str).collect();
                Msg::Changed(s.read(&argv).map(|_| ()))
            });
        }
    }
    /// A row with several buttons on the right; returns the one pressed.
    fn printer_row(&mut self, c: &mut Canvas, label: &str, sub: &str, buttons: &[&str], key: &str) -> Option<usize> {
        let t = self.tokens.clone();
        let room = self.sp.w - 40.0 - buttons.len() as f32 * 96.0;
        let label = c.ellipsize(label, 13.5, false, room.max(80.0));
        let sub = c.ellipsize(sub, 12.0, false, room.max(80.0));
        let r = self.row_begin(c, &label, &sub, row_h());
        let mut pressed = None;
        let mut x = r.right() - 12.0;
        for (k, label) in buttons.iter().enumerate().rev() {
            x -= 90.0;
            let b = Rect::new(x, r.y + (r.h - 30.0) / 2.0, 90.0, 30.0);
            x -= 6.0;
            let id = self.nid();
            self.reg(&format!("printer {label}:{key}"), b);
            if self.ui.button(c, &t, id, b, label, false) {
                pressed = Some(k);
            }
        }
        pressed
    }
    pub(super) fn page_printers(&mut self, c: &mut Canvas) {
        if self.printers.seen.is_none() {
            self.refresh_printers();
        }
        let t = self.tokens.clone();
        if self.updates.system().is_none() {
            self.card(c, row_h());
            self.row_info(c, "Printers", "Managed in the Nacre session");
            return;
        }
        if let Some(note) = self.printers.note.clone() {
            let note = c.ellipsize(&note, 12.0, false, self.sp.w - 24.0);
            c.text(self.sp.x + 8.0, self.sp.y + 14.0, &note, 12.0, false, t.accent);
            self.sp.y += 26.0;
        }
        let Some(seen) = &self.printers.seen else {
            self.card(c, row_h());
            self.row_info(c, "Printers", "Looking…");
            return;
        };
        let (service, jobs) = (seen.service.clone(), seen.jobs.clone());
        let printers = match service {
            Service::Missing | Service::Stopped => {
                let stopped = service == Service::Stopped;
                self.card(c, row_h() * 2.0);
                let (label, sub) = if stopped { ("The printing service is stopped", "Start it to see your printers") } else { ("Printing is not set up", "CUPS, the printing service, is not installed") };
                if self.row_button(c, label, sub, if stopped { "Start…" } else { "Set up…" }, true) {
                    self.printer_change(Ok(cups::set_up(stopped)));
                }
                if self.row_button(c, "Check again", "After the terminal window has finished", "Refresh", false) {
                    self.refresh_printers();
                }
                self.printer_tools(c);
                return;
            }
            Service::Running(p) => p,
        };
        self.caption(c, "Printers");
        if printers.is_empty() {
            self.card(c, row_h());
            self.row_info(c, "No printer yet", "Add one below");
        }
        let open = self.printers.open.clone();
        for p in &printers {
            let shown = open.as_ref().filter(|o| o.0 == p.name);
            self.card(c, row_h() * (2 + shown.map_or(0, |o| o.1.len().max(1))) as f32);
            let sub = format!("{}{}  ·  {}", if p.default { "Default  ·  " } else { "" }, p.state, p.device);
            match self.printer_row(c, &p.name, &sub, &[if shown.is_some() { "Hide" } else { "Settings" }, if p.default { "Test page" } else { "Default" }], &p.name) {
                Some(0) => {
                    if shown.is_some() {
                        self.printers.open = None;
                    } else {
                        self.printers.open = Some((p.name.clone(), vec![]));
                        let name = p.name.clone();
                        self.printer_task(move |s| Msg::Options(name.clone(), cups::options(s, &name)));
                    }
                }
                Some(_) if p.default => self.printer_change(cups::test_page(&p.name)),
                Some(_) => self.printer_change(cups::set_default(&p.name)),
                None => {}
            }
            let paused = p.state == "paused";
            let mut buttons = vec![if paused { "Resume…" } else { "Pause…" }, "Remove…"];
            if !p.default {
                buttons.insert(0, "Test page");
            }
            let first = usize::from(!p.default);
            match self.printer_row(c, "This printer", "Pausing and removing ask for an administrator", &buttons, &p.name) {
                Some(0) if first == 1 => self.printer_change(cups::test_page(&p.name)),
                Some(k) if k == first => self.printer_change(cups::pause(&p.name, paused)),
                Some(_) => self.printer_change(cups::remove(&p.name)),
                None => {}
            }
            if let Some((_, choices)) = shown {
                if choices.is_empty() {
                    self.row_info(c, "Settings", "This printer offers none (or they are still loading)");
                }
                for ch in choices {
                    let value = ch.choices[ch.current].clone();
                    if let Some(k) = self.printer_row(c, &ch.label, &format!("Now: {value}"), &["Previous", "Next"], &format!("{}:{}", p.name, ch.key)) {
                        let n = ch.choices.len();
                        let next = ch.choices[(ch.current + if k == 1 { 1 } else { n - 1 }) % n].clone();
                        self.printer_change(cups::set_option(&p.name, &ch.key, &next));
                    }
                }
            }
        }
        if !jobs.is_empty() {
            self.caption(c, &format!("Waiting to print ({})", jobs.len()));
            self.card(c, row_h() * jobs.len() as f32);
            for j in &jobs {
                if self.printer_row(c, &j.id, &format!("{}  ·  {} KB", j.printer, j.size.div_ceil(1024)), &["Cancel"], &j.id).is_some() {
                    self.printer_change(cups::cancel(&j.id));
                }
            }
        }
        self.caption(c, "Add a printer");
        let found = self.printers.found.clone();
        self.card(c, row_h() * (2 + found.as_ref().map_or(0, |f| f.len().max(1))) as f32);
        let searching = self.printers.searching;
        if self.row_button(c, "Search for printers", "On the network and on USB", if searching { "Searching…" } else { "Search" }, !searching) && !searching {
            self.printers.searching = true;
            self.printer_task(|s| Msg::Found(cups::find_printers(s).unwrap_or_default()));
        }
        if let Some(found) = found {
            if found.is_empty() {
                self.row_info(c, "None found", "Is the printer on, and on this network?");
            }
            for (uri, label) in found {
                if self.printer_row(c, &label, &uri, &["Add…"], &uri).is_some() {
                    self.printer_change(cups::add(&cups::name_for(&label), &uri));
                }
            }
        }
        if self.row_button(c, "Add by address", "Type the printer's network address", "Add…", false) {
            self.open_print(&["--add"]);
        }
        self.card(c, row_h());
        if self.row_button(c, "Refresh", "Ask the printing service again", "Refresh", false) {
            self.printers.note = None;
            self.refresh_printers();
        }
        self.printer_tools(c);
    }
    fn printer_tools(&mut self, c: &mut Canvas) {
        self.card(c, row_h());
        if self.row_button(c, "Print a file", "Preview it and choose paper, sides, colour and more, or save a PDF", "Open", false) {
            self.open_print(&[]);
        }
    }
    pub(super) fn open_print(&mut self, args: &[&str]) {
        // the desktop entry gives the installed program; its file placeholder is dropped
        let mut argv = match self.installed.iter().find(|a| a.id == "glass-print.desktop") {
            Some(app) => crate::apps::launch_argv(app),
            None => vec!["glass-print".into()],
        };
        argv.extend(args.iter().map(|a| a.to_string()));
        self.events.push(ShellEvent::Launch { argv });
    }
}
