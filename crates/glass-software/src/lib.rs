//! The Software application. All reading happens on other threads; every change shows what will happen first.
pub mod media;

use glass_app::{Button, Program, Request};
use glass_pkg::flathub::{App as Listing, Catalog};
use std::collections::HashMap;
use tiny_skia::Pixmap;
use glass_pkg::{self as pkg, Change, Package, Source, System, Updates};
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::field::{wrap, Field};
use glass_ui::{Canvas, Face, Rect, Settings, Tokens};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Installed,
    Repositories,
    Aur,
    Flatpak,
    Updates,
}
const TABS: [(Tab, &str); 5] = [(Tab::Installed, "Installed"), (Tab::Repositories, "Repositories"), (Tab::Aur, "AUR"), (Tab::Flatpak, "Flatpak"), (Tab::Updates, "Updates")];

/// A line of a running change, or its end.
pub enum Progress {
    Line(String),
    Done(Result<(), String>),
}
/// Runs a change, reporting back on the channel (tests use a stand-in).
pub type Runner = Box<dyn Fn(&Change, Sender<Progress>)>;

/// Run the change's command on a thread, sending its output line by line.
pub fn run_change(change: &Change, tx: Sender<Progress>) {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let argv = change.argv.clone();
    std::thread::spawn(move || {
        let done = (|| {
            let (program, args) = argv.split_first().ok_or("nothing to run")?;
            let mut child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{program}: {e}"))?;
            let readers: Vec<_> = [child.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|o| Box::new(o) as _)]
                .into_iter()
                .flatten()
                .map(|r| {
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        for line in BufReader::new(r).lines().map_while(Result::ok) {
                            let _ = tx.send(Progress::Line(line));
                        }
                    })
                })
                .collect();
            let status = child.wait().map_err(|e| e.to_string())?;
            for r in readers {
                let _ = r.join();
            }
            match status.code() {
                Some(0) => Ok(()),
                // pkexec's codes for a dismissed or refused password question
                Some(126 | 127) if program == "pkexec" => Err("The administrator password was not given".to_string()),
                _ => Err(format!("It ended with an error ({status})")),
            }
        })();
        let _ = tx.send(Progress::Done(done));
    });
}

enum Msg {
    List(Tab, String, Result<Vec<Package>, String>),
    Details(String, Result<Vec<(String, String)>, String>),
    Prepared(Result<Confirm, String>),
    Updates(Updates),
    Catalog(Arc<Catalog>),
    Shot(String, Option<Arc<Pixmap>>),
}

/// A change waiting for a yes.
pub struct Confirm {
    pub change: Change,
    pub yes: &'static str,
    /// Packages that would be installed or removed.
    pub affected: Vec<String>,
    /// The AUR build script, to be read first.
    pub recipe: Option<String>,
}
pub struct Job {
    pub title: String,
    pub lines: Vec<String>,
    pub done: Option<Result<(), String>>,
    rx: Receiver<Progress>,
}

pub struct App {
    system: Arc<dyn System>,
    runner: Runner,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub tab: Tab,
    pub search: Field,
    /// The pointer is held down in the search box, selecting.
    dragging: bool,
    /// What the current list answers, and the list itself.
    pub list: Vec<Package>,
    listed: Option<(Tab, String)>,
    pub loading: bool,
    pub error: Option<String>,
    pub selected: Option<usize>,
    pub details: Option<(String, Vec<(String, String)>)>,
    pub only_chosen: bool,
    pub updates: Option<Updates>,
    pub checking: bool,
    pub confirm: Option<Confirm>,
    preparing: bool,
    pub job: Option<Job>,
    pub note: Option<String>,
    typed: Option<Instant>,
    scroll: f32,
    side_scroll: f32,
    tokens: Tokens,
    mouse: (f32, f32),
    size: (f32, f32),
    hits: Vec<(String, Rect)>,
    requests: Vec<Request>,
    /// The Flatpak catalogue, once read.
    pub catalog: Option<Arc<Catalog>>,
    catalog_asked: bool,
    icons: HashMap<String, Option<Arc<Pixmap>>>,
    /// Screenshots by address: `None` while on the way, `Some(None)` when it could not be had.
    pub shots: HashMap<String, Option<Option<Arc<Pixmap>>>>,
    pub shot: usize,
}

const ROW: f32 = 58.0;

impl App {
    pub fn new(system: Arc<dyn System>, runner: Runner) -> App {
        let (tx, rx) = channel();
        App { system, runner, tx, rx, tab: Tab::Installed, search: Field::new("", false), dragging: false, list: vec![], listed: None, loading: false, error: None, selected: None, details: None, only_chosen: true, updates: None, checking: false, confirm: None, preparing: false, job: None, note: None, typed: None, scroll: 0.0, side_scroll: 0.0, tokens: Tokens::from_settings(&Settings::default()), mouse: (-1.0, -1.0), size: (1000.0, 680.0), hits: vec![], requests: vec![], catalog: None, catalog_asked: false, icons: HashMap::new(), shots: HashMap::new(), shot: 0 }
    }
    pub fn show(&mut self, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.search.set("");
            self.typed = None;
        }
        (self.selected, self.details, self.scroll, self.error, self.note) = (None, None, 0.0, None, None);
        self.list.clear();
        self.listed = None;
        if tab == Tab::Updates && self.updates.is_none() {
            self.check_updates();
        }
    }
    pub fn check_updates(&mut self) {
        if self.checking {
            return;
        }
        self.checking = true;
        let (s, tx) = (self.system.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let scratch = glass_ui::settings::cache_dir().join("checkdb");
            let _ = tx.send(Msg::Updates(pkg::updates(s.as_ref(), &scratch)));
        });
    }
    /// Read the Flatpak catalogue once, when something could use it.
    fn read_catalogue(&mut self) {
        if self.catalog_asked || !matches!(self.tab, Tab::Installed | Tab::Flatpak | Tab::Updates) || !self.system.has("flatpak") {
            return;
        }
        self.catalog_asked = true;
        let (s, tx) = (self.system.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Catalog(Arc::new(Catalog::load(&s.catalogues()))));
        });
    }
    /// What the catalogue says about a Flatpak application.
    pub fn listing(&self, p: &Package) -> Option<&Listing> {
        if p.source != Source::Flatpak {
            return None;
        }
        self.catalog.as_ref()?.get(&p.name)
    }
    /// The Flatpak tab with nothing searched for: what is installed, then everything the catalogue offers.
    fn add_discover(&mut self) {
        let Some(c) = self.catalog.clone() else { return };
        if self.tab != Tab::Flatpak || !self.search.text().trim().is_empty() {
            return;
        }
        self.list.retain(|p| p.installed);
        let have: std::collections::HashSet<String> = self.list.iter().map(|p| p.name.clone()).collect();
        let mut more: Vec<Package> = c.apps.values().filter(|a| !have.contains(&a.id) && pkg::valid_name(&a.id)).map(|a| Package { source: Source::Flatpak, name: a.id.clone(), title: a.name.clone(), version: a.version.clone(), description: a.summary.clone(), origin: a.remote.clone(), ..Default::default() }).collect();
        more.sort_by_key(|p| p.title.to_lowercase());
        self.list.extend(more);
    }
    fn icon_of(&mut self, p: &Package) -> Option<Arc<Pixmap>> {
        let path = self.listing(p)?.icon.clone()?;
        self.icons.entry(p.name.clone()).or_insert_with(|| std::fs::read(path).ok().and_then(|b| media::decode(&b, 128)).map(Arc::new)).clone()
    }
    /// The chosen screenshot of an application, asking for it the first time.
    fn want_shot(&mut self, url: &str) -> Option<Option<Arc<Pixmap>>> {
        if let Some(have) = self.shots.get(url) {
            return have.clone();
        }
        // keep what was looked at lately only
        if self.shots.len() > 40 {
            self.shots.retain(|_, v| v.is_none());
        }
        self.shots.insert(url.to_string(), None);
        let (s, tx, url) = (self.system.clone(), self.tx.clone(), url.to_string());
        std::thread::spawn(move || {
            let picture = media::screenshot(s.as_ref(), &url);
            let _ = tx.send(Msg::Shot(url, picture));
        });
        None
    }

    /// Fetch the list the current tab and words call for, unless it is already shown.
    fn refresh(&mut self) {
        let q = self.search.text().trim().to_string();
        // the installed list is filtered here, not asked again for every letter
        let key = (self.tab, if self.tab == Tab::Installed { String::new() } else { q.clone() });
        if self.tab == Tab::Updates || self.listed.as_ref() == Some(&key) {
            return;
        }
        self.listed = Some(key.clone());
        (self.loading, self.error, self.selected, self.details, self.scroll) = (true, None, None, None, 0.0);
        self.list.clear();
        let (s, tx) = (self.system.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let s = s.as_ref();
            let r = match key.0 {
                Tab::Installed => pkg::installed(s).map(|mut v| {
                    if s.has("flatpak") {
                        v.splice(0..0, pkg::flatpak_installed(s).unwrap_or_default());
                    }
                    v
                }),
                Tab::Repositories => pkg::search_repos(s, &key.1),
                Tab::Aur => pkg::search_aur(s, &key.1),
                Tab::Flatpak if !s.has("flatpak") => Ok(vec![]),
                Tab::Flatpak if key.1.is_empty() => pkg::flatpak_installed(s),
                Tab::Flatpak => pkg::flatpak_search(s, &key.1),
                Tab::Updates => Ok(vec![]),
            };
            let _ = tx.send(Msg::List(key.0, key.1, r));
        });
    }
    /// The packages on screen, after the Installed tab's filter.
    pub fn shown(&self) -> Vec<Package> {
        match self.tab {
            Tab::Installed => {
                let q = self.search.text().trim().to_lowercase();
                self.list.iter().filter(|p| (!self.only_chosen || !q.is_empty() || p.explicit) && (q.is_empty() || p.name.to_lowercase().contains(&q) || p.title.to_lowercase().contains(&q))).cloned().collect()
            }
            Tab::Updates => self.updates.as_ref().map(|u| u.packages.clone()).unwrap_or_default(),
            _ => self.list.clone(),
        }
    }
    pub fn select(&mut self, i: usize) {
        let Some(p) = self.shown().get(i).cloned() else { return };
        (self.selected, self.details, self.side_scroll, self.note, self.shot) = (Some(i), None, 0.0, None, 0);
        if p.source != Source::Aur || p.installed {
            let (s, tx) = (self.system.clone(), self.tx.clone());
            if !(p.source == Source::Flatpak && !p.installed) {
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Details(p.name.clone(), pkg::details(s.as_ref(), &p)));
                });
            }
        }
    }
    pub fn current(&self) -> Option<Package> {
        self.selected.and_then(|i| self.shown().get(i).cloned())
    }
    /// Work out what installing or removing would do, then ask.
    pub fn ask(&mut self, p: Package, remove: bool) {
        if self.preparing || self.job.as_ref().is_some_and(|j| j.done.is_none()) {
            return;
        }
        self.preparing = true;
        let (s, tx) = (self.system.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let s = s.as_ref();
            let r = (|| {
                let change = if remove { pkg::remove(&p)? } else { pkg::install(s, &p)? };
                let affected = pkg::affected(s, &p, remove)?;
                // an AUR package is a script that will run here: show it
                let recipe = if !remove && p.source == Source::Aur { Some(pkg::pkgbuild(s, &p.name)?) } else { None };
                Ok(Confirm { change, yes: if remove { "Remove" } else { "Install" }, affected, recipe })
            })();
            let _ = tx.send(Msg::Prepared(r));
        });
    }
    fn ask_plain(&mut self, change: Change, yes: &'static str) {
        self.confirm = Some(Confirm { change, yes, affected: vec![], recipe: None });
    }
    /// The yes to the question: run it, here or in a terminal.
    pub fn proceed(&mut self) {
        let Some(c) = self.confirm.take() else { return };
        self.side_scroll = 0.0;
        if c.change.terminal {
            match pkg::in_terminal(self.system.as_ref(), &c.change) {
                Ok(argv) => {
                    self.requests.push(Request::Spawn(argv));
                    self.note = Some(format!("{} in a terminal window. Press Refresh when it has finished.", c.change.title));
                }
                Err(e) => self.note = Some(e),
            }
            return;
        }
        let (tx, rx) = channel();
        (self.runner)(&c.change, tx);
        self.job = Some(Job { title: c.change.title, lines: vec![], done: None, rx });
    }
    /// Read everything again.
    pub fn reload(&mut self) {
        self.listed = None;
        self.details = None;
        if self.tab == Tab::Updates {
            self.updates = None;
            self.check_updates();
        } else {
            self.updates = None;
        }
    }
    /// Take in whatever the other threads have finished.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(m) = self.rx.try_recv() {
            changed = true;
            match m {
                Msg::List(tab, q, r) => {
                    if self.listed.as_ref() == Some(&(tab, q)) {
                        self.loading = false;
                        match r {
                            Ok(v) => {
                                self.list = v;
                                self.add_discover();
                            }
                            Err(e) => self.error = Some(e),
                        }
                    }
                }
                Msg::Details(name, r) => {
                    if self.current().is_some_and(|p| p.name == name) {
                        self.details = Some((name, r.unwrap_or_else(|e| vec![("Details".into(), e)])));
                    }
                }
                Msg::Prepared(r) => {
                    self.preparing = false;
                    self.side_scroll = 0.0;
                    match r {
                        Ok(c) => self.confirm = Some(c),
                        Err(e) => self.note = Some(e),
                    }
                }
                Msg::Catalog(c) => {
                    self.catalog = Some(c);
                    self.icons.clear();
                    if !self.loading {
                        self.add_discover();
                    }
                }
                Msg::Shot(url, picture) => {
                    self.shots.insert(url, Some(picture));
                }
                Msg::Updates(u) => {
                    self.checking = false;
                    self.updates = Some(u);
                }
            }
        }
        let mut finished = false;
        if let Some(j) = self.job.as_mut().filter(|j| j.done.is_none()) {
            while let Ok(p) = j.rx.try_recv() {
                changed = true;
                match p {
                    Progress::Line(l) => {
                        j.lines.push(l);
                        let extra = j.lines.len().saturating_sub(400);
                        j.lines.drain(..extra);
                    }
                    Progress::Done(r) => {
                        glass_ui::sound::cue(if r.is_ok() { glass_ui::sound::Sfx::Success } else { glass_ui::sound::Sfx::Error });
                        j.done = Some(r);
                        finished = true;
                    }
                }
            }
        }
        if finished {
            self.listed = None;
            self.updates = None;
        }
        changed
    }

    // ------------------------------------------------------------------ drawing
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| h.1)
    }
    fn button(&mut self, c: &mut Canvas, name: &str, r: Rect, label: &str, style: u8) {
        c.cursor_area(r, "pointer");
        let t = self.tokens.clone();
        let hover = r.contains(self.mouse.0, self.mouse.1);
        let (fill, ink) = match style {
            1 => (t.accent, t.accent_text),
            2 => ([t.accent[0], t.accent[1], t.accent[2], 90], t.text),
            3 => (t.danger, [30, 6, 6, 255]),
            _ => (t.wash(if hover { 40 } else { 22 }), t.text),
        };
        c.fill_rrect(r, 8.0, fill);
        if hover {
            c.stroke_rrect(r.inset(0.5), 8.0, 1.2, t.text);
        }
        let label = c.ellipsize(label, 12.5, true, r.w - 8.0);
        let w = c.text_width(&label, 12.5, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 12.5, true, ink);
        self.hits.push((name.to_string(), r));
    }
    fn tile(c: &mut Canvas, r: Rect, p: &Package) {
        let name = if p.title.is_empty() { &p.name } else { &p.title };
        let hue = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b))) % 6;
        let color = [[214, 90, 110, 255], [120, 100, 220, 255], [38, 150, 150, 255], [222, 140, 50, 255], [60, 130, 220, 255], [96, 160, 84, 255]][hue as usize];
        c.fill_rrect(r, r.w * 0.28, color);
        let letter: String = name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
        let w = c.text_width(&letter, r.w * 0.5, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h * 0.68, &letter, r.w * 0.5, true, [255, 255, 255, 255]);
    }
    fn empty_text(&self) -> String {
        let q = self.search.text().trim();
        match self.tab {
            Tab::Repositories if q.is_empty() => "Search the Arch repositories: type a name or what it does.".into(),
            Tab::Aur if q.chars().count() < 2 => "Search the Arch User Repository (at least two letters). Anyone can publish there: read the build script before installing.".into(),
            Tab::Flatpak if !self.system.has("flatpak") => "Flatpak is not installed.".into(),
            Tab::Flatpak if q.is_empty() && self.catalog.is_none() && self.catalog_asked => "Reading the Flathub catalogue…".into(),
            Tab::Flatpak if q.is_empty() => "No Flatpak applications yet. Search Flathub above.".into(),
            Tab::Updates => "Everything is up to date.".into(),
            _ => "Nothing matches.".into(),
        }
    }
    fn draw(&mut self, c: &mut Canvas) {
        let (w, h) = c.logical_size();
        self.size = (w, h);
        let t = self.tokens.clone();
        c.clear();
        // lots of small text: a mostly solid base over the glass
        let s = t.opaque_surface;
        let base = if t.high_contrast { if t.dark { [0, 0, 0, 255] } else { [255, 255, 255, 255] } } else { [s[0], s[1], s[2], if t.opaque { 255 } else { 214 }] };
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, base);
        self.hits.clear();
        // tabs
        let mut x = 14.0;
        for (tab, label) in TABS {
            let n = if tab == Tab::Updates { self.updates.as_ref().map(|u| u.packages.len()).filter(|n| *n > 0) } else { None };
            let label = n.map_or(label.to_string(), |n| format!("{label} ({n})"));
            let bw = c.text_width(&label, 12.5, true) + 26.0;
            self.button(c, &format!("tab:{tab:?}"), Rect::new(x, 12.0, bw, 30.0), &label, if self.tab == tab { 1 } else { 0 });
            x += bw + 6.0;
        }
        let mut top = 52.0;
        if self.tab != Tab::Updates {
            let extra = if self.tab == Tab::Installed { 176.0 } else { 96.0 };
            let field = Rect::new(14.0, top, w - 28.0 - extra, 34.0);
            let hint = match self.tab {
                Tab::Installed => "Filter installed packages",
                Tab::Repositories => "Search the repositories",
                Tab::Aur => "Search the AUR",
                _ => "Search Flatpak applications",
            };
            self.search.draw(c, &t, field, hint, self.confirm.is_none() && self.job.is_none());
            self.hits.push(("search".into(), field));
            if self.tab == Tab::Installed {
                let label = if self.only_chosen { "Chosen only" } else { "Everything" };
                self.button(c, "chosen", Rect::new(field.right() + 8.0, top + 2.0, 100.0, 30.0), label, if self.only_chosen { 2 } else { 0 });
            }
            self.button(c, "reload", Rect::new(w - 14.0 - 62.0, top + 2.0, 62.0, 30.0), "Refresh", 0);
            top += 44.0;
        } else {
            self.button(c, "reload", Rect::new(14.0, top, 100.0, 30.0), if self.checking { "Checking…" } else { "Check now" }, 0);
            let sys = self.updates.as_ref().is_some_and(|u| u.packages.iter().any(|p| p.source != Source::Flatpak));
            let flat = self.updates.as_ref().is_some_and(|u| u.packages.iter().any(|p| p.source == Source::Flatpak));
            let mut x = 122.0;
            if sys {
                self.button(c, "update-system", Rect::new(x, top, 150.0, 30.0), "Update system…", 1);
                x += 158.0;
            }
            if flat {
                self.button(c, "update-flatpak", Rect::new(x, top, 150.0, 30.0), "Update Flatpaks", 1);
            }
            top += 40.0;
            for note in self.updates.as_ref().map(|u| u.notes.clone()).unwrap_or_default() {
                let note = c.ellipsize(&note, 12.5, false, w - 28.0);
                c.text(16.0, top + 12.0, &note, 12.5, false, [235, 160, 60, 255]);
                top += 20.0;
            }
        }
        if let Some(n) = self.note.clone() {
            let lines: Vec<(usize, usize)> = wrap(&n, w - 32.0, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 12.5, false));
            for (a, b) in lines.into_iter().take(3) {
                c.text(16.0, top + 12.0, &n[a..b], 12.5, false, t.accent);
                top += 18.0;
            }
            top += 4.0;
        }
        // an application with pictures gets more room
        let rich = self.current().is_some_and(|p| self.listing(&p).is_some());
        let (part, most) = if rich { (0.56, 780.0) } else { (0.4, 420.0) };
        let side = if self.current().is_some() { if w >= 760.0 { (w * part).min(most) } else { w - 28.0 } } else { 0.0 };
        let narrow = side > 0.0 && w < 760.0;
        let list = Rect::new(14.0, top, if narrow { w - 28.0 } else { w - 28.0 - if side > 0.0 { side + 12.0 } else { 0.0 } }, if narrow { (h - top - 10.0) * 0.45 } else { h - top - 10.0 }.max(0.0));
        self.draw_list(c, list);
        if side > 0.0 {
            let r = if narrow { Rect::new(14.0, list.bottom() + 8.0, w - 28.0, (h - list.bottom() - 18.0).max(0.0)) } else { Rect::new(w - 14.0 - side, top, side, h - top - 10.0) };
            self.draw_side(c, r);
        }
        if self.confirm.is_some() {
            self.draw_confirm(c);
        } else if self.job.is_some() {
            self.draw_job(c);
        }
    }
    fn draw_list(&mut self, c: &mut Canvas, list: Rect) {
        let t = self.tokens.clone();
        let shown = self.shown();
        // buttons offered when something this tab needs is missing
        if self.tab == Tab::Flatpak && !self.system.has("flatpak") {
            self.button(c, "get-flatpak", Rect::new(list.x + 2.0, list.y + 34.0, 150.0, 30.0), "Install Flatpak…", 1);
        } else if self.tab == Tab::Flatpak && pkg::flatpak_remotes(self.system.as_ref()).is_ok_and(|r| !r.iter().any(|r| r.0 == "flathub")) {
            self.button(c, "get-flathub", Rect::new(list.x + 2.0, list.bottom() - 34.0, 150.0, 30.0), "Add Flathub…", 1);
        }
        if self.loading || (self.tab == Tab::Updates && self.checking && self.updates.is_none()) {
            c.text(list.x + 4.0, list.y + 22.0, "Looking…", 13.5, false, t.text_dim);
            return;
        }
        if let Some(e) = self.error.clone() {
            let e = c.ellipsize(&e, 13.0, false, list.w - 8.0);
            c.text(list.x + 4.0, list.y + 22.0, &e, 13.0, false, t.danger);
            return;
        }
        if shown.is_empty() {
            let text = self.empty_text();
            for (k, (a, b)) in wrap(&text, list.w - 12.0, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 13.5, false)).into_iter().enumerate() {
                c.text(list.x + 4.0, list.y + 22.0 + k as f32 * 20.0, &text[a..b], 13.5, false, t.text_dim);
            }
            return;
        }
        self.scroll = self.scroll.clamp(0.0, (shown.len() as f32 * ROW - list.h).max(0.0));
        c.push_clip(list);
        let first = (self.scroll / ROW) as usize;
        for (i, p) in shown.iter().enumerate().skip(first).take((list.h / ROW) as usize + 2) {
            let r = Rect::new(list.x, list.y + i as f32 * ROW - self.scroll, list.w - 8.0, ROW - 4.0);
            let hover = r.contains(self.mouse.0, self.mouse.1) && list.contains(self.mouse.0, self.mouse.1);
            if self.selected == Some(i) {
                c.fill_rrect(r, 10.0, [t.accent[0], t.accent[1], t.accent[2], 70]);
            } else if hover {
                c.fill_rrect(r, 10.0, t.wash(20));
            }
            let at = Rect::new(r.x + 8.0, r.y + 8.0, 38.0, 38.0);
            match self.icon_of(p) {
                Some(pm) => c.draw_image_fit(at, &pm),
                None => Self::tile(c, at, p),
            }
            let x = r.x + 58.0;
            let mut tag = match p.source {
                Source::Flatpak => "Flatpak".to_string(),
                Source::Aur => {
                    if p.votes > 0 { format!("AUR · {} votes", p.votes) } else { "AUR".into() }
                }
                Source::Repo => p.origin.clone(),
            };
            if p.flagged {
                tag.push_str(" · out of date");
            }
            if p.installed && !matches!(self.tab, Tab::Installed | Tab::Updates) {
                tag = format!("Installed · {tag}");
            }
            let tag_w = c.text_width(&tag, 11.5, false).min(r.w * 0.4);
            let tag = c.ellipsize(&tag, 11.5, false, r.w * 0.4);
            c.text(r.right() - 10.0 - tag_w, r.y + 22.0, &tag, 11.5, false, if p.flagged { [235, 160, 60, 255] } else { t.text_dim });
            let title = if p.title.is_empty() { &p.name } else { &p.title };
            let title = c.ellipsize(title, 14.0, true, r.w - 78.0 - tag_w);
            c.text(x, r.y + 22.0, &title, 14.0, true, t.text);
            let under = if !p.update.is_empty() {
                if p.version.is_empty() { format!("→ {}", p.update) } else { format!("{} → {}", p.version, p.update) }
            } else if p.description.is_empty() {
                p.version.clone()
            } else {
                format!("{}  ·  {}", p.description, p.version)
            };
            let under = c.ellipsize(&under, 12.0, false, r.w - 68.0);
            c.text(x, r.y + 41.0, &under, 12.0, false, t.text_dim);
            if r.y >= list.y - ROW / 2.0 && r.bottom() <= list.bottom() + ROW / 2.0 {
                self.hits.push((format!("row:{i}"), Rect::new(r.x, r.y.max(list.y), r.w, r.h.min(list.bottom() - r.y.max(list.y)))));
            }
        }
        c.pop_clip();
        if shown.len() as f32 * ROW > list.h {
            let total = shown.len() as f32 * ROW;
            let kh = (list.h * list.h / total).max(24.0);
            c.fill_rrect(Rect::new(list.right() - 4.0, list.y + (list.h - kh) * self.scroll / (total - list.h).max(1.0), 4.0, kh), 2.0, t.wash(80));
        }
    }
    fn draw_side(&mut self, c: &mut Canvas, r: Rect) {
        let Some(p) = self.current() else { return };
        let t = self.tokens.clone();
        c.fill_rrect(r, 12.0, t.wash(14));
        let listing = self.listing(&p).cloned();
        let at = Rect::new(r.x + 14.0, r.y + 14.0, 44.0, 44.0);
        match self.icon_of(&p) {
            Some(pm) => c.draw_image_fit(at, &pm),
            None => Self::tile(c, at, &p),
        }
        let title = if p.title.is_empty() { p.name.clone() } else { p.title.clone() };
        let title = c.ellipsize(&title, 16.0, true, r.w - 110.0);
        c.text(r.x + 68.0, r.y + 32.0, &title, 16.0, true, t.text);
        let version = if p.version.is_empty() { p.update.clone() } else { p.version.clone() };
        let by = listing.as_ref().map(|l| l.developer.clone()).filter(|d| !d.is_empty());
        let sub = c.ellipsize(&by.map_or_else(|| format!("{}  {version}", p.name), |d| format!("{d}  ·  {version}")), 12.0, false, r.w - 84.0);
        c.text(r.x + 68.0, r.y + 51.0, &sub, 12.0, false, t.text_dim);
        self.button(c, "close-side", Rect::new(r.right() - 34.0, r.y + 8.0, 26.0, 24.0), "×", 0);
        let y = r.y + 68.0;
        let mut x = r.x + 14.0;
        if self.tab != Tab::Updates {
            if p.installed {
                self.button(c, "remove", Rect::new(x, y, 96.0, 30.0), if self.preparing { "Checking…" } else { "Remove…" }, 3);
                x += 104.0;
                if p.source == Source::Flatpak {
                    self.button(c, "open", Rect::new(x, y, 72.0, 30.0), "Open", 1);
                }
            } else {
                self.button(c, "install", Rect::new(x, y, 110.0, 30.0), if self.preparing { "Checking…" } else if p.source == Source::Aur { "Review…" } else { "Install…" }, 1);
            }
        }
        let area = Rect::new(r.x + 14.0, y + 40.0, r.w - 28.0, (r.bottom() - y - 48.0).max(0.0));
        if let Some(l) = listing {
            return self.draw_listing(c, area, &p, &l);
        }
        let mut facts: Vec<(String, String)> = vec![];
        if !p.description.is_empty() {
            facts.push(("About".into(), p.description.clone()));
        }
        if p.source == Source::Aur {
            facts.push(("Maintainer".into(), if p.maintainer.is_empty() { "none (orphaned)".into() } else { p.maintainer.clone() }));
            facts.push(("Votes".into(), p.votes.to_string()));
            if p.flagged {
                facts.push(("Warning".into(), "Marked out of date".into()));
            }
        }
        if !p.origin.is_empty() {
            facts.push(("From".into(), p.origin.clone()));
        }
        match &self.details {
            Some((name, d)) if *name == p.name => facts.extend(d.iter().filter(|(k, _)| k != "Name" && k != "Version" && (k != "Description" || p.description.is_empty())).cloned()),
            _ => {}
        }
        c.push_clip(area);
        let mut fy = area.y - self.side_scroll;
        for (k, v) in &facts {
            c.text(area.x, fy + 12.0, k, 11.5, true, t.text_dim);
            fy += 17.0;
            for (a, b) in wrap(v, area.w, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 12.5, false)).into_iter().take(40) {
                c.text(area.x, fy + 12.0, &v[a..b], 12.5, false, t.text);
                fy += 17.0;
            }
            fy += 8.0;
        }
        c.pop_clip();
        self.side_scroll = self.side_scroll.min((fy + self.side_scroll - area.y - area.h).max(0.0));
        self.hits.push(("side".into(), area));
    }
    /// Flathub's page for an application: pictures, video, words and facts, scrolled as one.
    fn draw_listing(&mut self, c: &mut Canvas, area: Rect, p: &Package, l: &Listing) {
        let t = self.tokens.clone();
        c.push_clip(area);
        let mut y = area.y - self.side_scroll;
        let seen = |r: Rect| r.y >= area.y - 2.0 && r.bottom() <= area.bottom() + 2.0;
        let words = |c: &mut Canvas, y: &mut f32, text: &str, size: f32, bold: bool, color: [u8; 4]| {
            for (a, b) in wrap(text, area.w - 4.0, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), size, bold)).into_iter().take(60) {
                if *y + size + 6.0 >= area.y && *y <= area.bottom() {
                    c.text(area.x, *y + size + 1.0, &text[a..b], size, bold, color);
                }
                *y += size + 5.0;
            }
        };
        words(c, &mut y, &l.summary, 13.5, true, t.text);
        y += 8.0;
        let mut buttons: Vec<(&str, Rect, &str)> = vec![];
        if !l.screenshots.is_empty() {
            let n = l.screenshots.len();
            self.shot = self.shot.min(n - 1);
            let shot = l.screenshots[self.shot].clone();
            let picture = self.want_shot(&shot.url);
            // its own shape, within the room there is
            let tall = match &picture {
                Some(Some(pm)) => (area.w * pm.height() as f32 / pm.width() as f32).min(430.0),
                _ => (area.w * 0.62).min(300.0),
            };
            let frame = Rect::new(area.x, y, area.w, tall);
            c.fill_rrect(frame, 10.0, t.wash(18));
            match &picture {
                Some(Some(pm)) => c.draw_image_fit(frame, pm),
                other => {
                    let text = if other.is_some() { "This picture could not be downloaded" } else { "Loading the picture…" };
                    let text = c.ellipsize(text, 12.5, false, frame.w - 20.0);
                    let tw = c.text_width(&text, 12.5, false);
                    c.text(frame.x + (frame.w - tw) / 2.0, frame.y + frame.h / 2.0 + 4.0, &text, 12.5, false, t.text_dim);
                }
            }
            y += tall + 8.0;
            if n > 1 {
                buttons.push(("shot-prev", Rect::new(area.x, y, 40.0, 28.0), "‹"));
                buttons.push(("shot-next", Rect::new(area.x + 108.0, y, 40.0, 28.0), "›"));
                let count = format!("{} / {n}", self.shot + 1);
                let cw = c.text_width(&count, 12.0, false);
                c.text(area.x + 74.0 - cw / 2.0, y + 19.0, &count, 12.0, false, t.text);
            }
            if !l.videos.is_empty() {
                buttons.push(("video", Rect::new(area.x + if n > 1 { 160.0 } else { 0.0 }, y, 130.0, 28.0), "▶ Watch video"));
            }
            if n > 1 || !l.videos.is_empty() {
                y += 36.0;
            }
            if !shot.caption.is_empty() {
                words(c, &mut y, &shot.caption, 12.0, false, t.text_dim);
            }
            y += 6.0;
        } else if !l.videos.is_empty() {
            buttons.push(("video", Rect::new(area.x, y, 130.0, 28.0), "▶ Watch video"));
            y += 38.0;
        }
        for paragraph in &l.description {
            words(c, &mut y, paragraph, 12.5, false, t.text);
            y += if paragraph.starts_with('•') { 1.0 } else { 8.0 };
        }
        y += 6.0;
        let facts = [("Developer", l.developer.as_str()), ("Version", p.version.as_str()), ("Licence", l.license.as_str()), ("Identifier", l.id.as_str()), ("From", l.remote.as_str())];
        for (k, v) in facts {
            if !v.is_empty() {
                words(c, &mut y, k, 11.5, true, t.text_dim);
                words(c, &mut y, v, 12.5, false, t.text);
                y += 6.0;
            }
        }
        if !l.homepage.is_empty() {
            buttons.push(("website", Rect::new(area.x, y, 100.0, 28.0), "Website"));
            y += 36.0;
        }
        for (name, r, label) in buttons {
            if r.bottom() > area.y && r.y < area.bottom() {
                self.button(c, name, r, label, 0);
                // only what is wholly in view can be pressed
                if !seen(r) {
                    self.hits.pop();
                }
            }
        }
        c.pop_clip();
        self.side_scroll = self.side_scroll.min((y + self.side_scroll - area.y - area.h).max(0.0));
        self.hits.insert(0, ("side".into(), area));
    }
    fn card(&mut self, c: &mut Canvas, wide: f32, tall: f32) -> Rect {
        let t = self.tokens.clone();
        let (w, h) = self.size;
        self.hits.clear();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, [0, 0, 0, 120]);
        let (cw, ch) = (wide.min(w - 20.0), tall.min(h - 16.0));
        let r = Rect::new((w - cw) / 2.0, (h - ch) / 2.0, cw, ch);
        c.soft_shadow(r, 16.0, 28.0, 0.9);
        c.fill_rrect(r, 16.0, [t.opaque_surface[0], t.opaque_surface[1], t.opaque_surface[2], 255]);
        c.stroke_rrect(r.inset(0.5), 16.0, 1.0, t.wash(60));
        r
    }
    fn draw_confirm(&mut self, c: &mut Canvas) {
        let Some(q) = self.confirm.take() else { return };
        let t = self.tokens.clone();
        let r = self.card(c, if q.recipe.is_some() { 760.0 } else { 520.0 }, if q.recipe.is_some() { 620.0 } else { 200.0 + q.affected.len().min(12) as f32 * 18.0 });
        let what = q.change.title.split_once(' ').map_or(q.change.title.as_str(), |w| w.1);
        let title = c.ellipsize(&format!("{} {what}?", q.yes), 17.0, true, r.w - 40.0);
        c.text(r.x + 20.0, r.y + 34.0, &title, 17.0, true, t.text);
        let mut y = r.y + 52.0;
        let command = c.ellipsize(&format!("Command: {}", q.change.argv.join(" ")), 12.0, false, r.w - 40.0);
        c.text(r.x + 20.0, y + 10.0, &command, 12.0, false, t.text_dim);
        y += 24.0;
        if !q.affected.is_empty() {
            c.text(r.x + 20.0, y + 12.0, &format!("{} package{}:", q.affected.len(), if q.affected.len() == 1 { "" } else { "s" }), 12.5, true, t.text);
            y += 20.0;
            for a in q.affected.iter().take(12) {
                let a = c.ellipsize(a, 12.5, false, r.w - 48.0);
                c.text(r.x + 28.0, y + 12.0, &a, 12.5, false, t.text);
                y += 18.0;
            }
            if q.affected.len() > 12 {
                c.text(r.x + 28.0, y + 8.0, &format!("and {} more", q.affected.len() - 12), 12.0, false, t.text_dim);
            }
        }
        if let Some(recipe) = &q.recipe {
            for line in ["This is a build script written by a member of the public. It runs on your computer.", "Read it: look for anything that downloads from unexpected places or changes your files."] {
                let line = c.ellipsize(line, 12.5, false, r.w - 40.0);
                c.text(r.x + 20.0, y + 12.0, &line, 12.5, false, [235, 160, 60, 255]);
                y += 18.0;
            }
            let area = Rect::new(r.x + 20.0, y + 6.0, r.w - 40.0, (r.bottom() - 58.0 - y - 6.0).max(30.0));
            c.fill_rrect(area, 8.0, [0, 0, 0, 90]);
            let lines: Vec<&str> = recipe.lines().collect();
            self.side_scroll = self.side_scroll.clamp(0.0, (lines.len() as f32 * 16.0 + 12.0 - area.h).max(0.0));
            c.push_clip(area);
            for (k, line) in lines.iter().enumerate().skip((self.side_scroll / 16.0) as usize).take((area.h / 16.0) as usize + 2) {
                let line: String = line.replace('\t', "    ").chars().take(200).collect();
                c.text_face(area.x + 8.0, area.y + 17.0 + k as f32 * 16.0 - self.side_scroll, &line, 12.0, Face::Mono, [225, 228, 235, 255]);
            }
            c.pop_clip();
        }
        let yb = r.bottom() - 44.0;
        let label = if q.change.terminal { format!("{} in terminal", q.yes) } else { q.yes.to_string() };
        let bw = c.text_width(&label, 12.5, true) + 36.0;
        self.button(c, "yes", Rect::new(r.right() - 20.0 - bw, yb, bw, 32.0), &label, if q.yes == "Remove" { 3 } else { 1 });
        self.button(c, "no", Rect::new(r.right() - 28.0 - bw - 90.0, yb, 90.0, 32.0), "Cancel", 0);
        self.confirm = Some(q);
    }
    fn draw_job(&mut self, c: &mut Canvas) {
        let Some(j) = self.job.take() else { return };
        let t = self.tokens.clone();
        let r = self.card(c, 700.0, 440.0);
        let (title, color) = match &j.done {
            None => (format!("{}…", j.title), t.text),
            Some(Ok(())) => (format!("{}: done", j.title), [90, 200, 130, 255]),
            Some(Err(e)) => (e.clone(), t.danger),
        };
        let title = c.ellipsize(&title, 16.0, true, r.w - 40.0);
        c.text(r.x + 20.0, r.y + 34.0, &title, 16.0, true, color);
        let area = Rect::new(r.x + 20.0, r.y + 50.0, r.w - 40.0, r.h - 108.0);
        c.fill_rrect(area, 8.0, [0, 0, 0, 90]);
        c.push_clip(area);
        let fit = ((area.h - 10.0) / 16.0) as usize;
        for (k, line) in j.lines.iter().skip(j.lines.len().saturating_sub(fit)).enumerate() {
            let line: String = line.chars().take(180).collect();
            c.text_face(area.x + 8.0, area.y + 17.0 + k as f32 * 16.0, &line, 12.0, Face::Mono, [225, 228, 235, 255]);
        }
        c.pop_clip();
        if j.done.is_some() {
            self.button(c, "job-close", Rect::new(r.right() - 110.0, r.bottom() - 44.0, 90.0, 32.0), "Close", 1);
        } else {
            c.text(r.x + 20.0, r.bottom() - 22.0, "Do not close the computer while packages are changing.", 12.0, false, t.text_dim);
        }
        self.job = Some(j);
    }
    fn press_on(&mut self, name: &str) {
        if let Some(t) = TABS.iter().find(|(t, _)| format!("tab:{t:?}") == name) {
            return self.show(t.0);
        }
        if let Some(i) = name.strip_prefix("row:").and_then(|k| k.parse::<usize>().ok()) {
            return self.select(i);
        }
        match name {
            "chosen" => {
                self.only_chosen = !self.only_chosen;
                (self.selected, self.scroll) = (None, 0.0);
            }
            "reload" => {
                self.note = None;
                self.reload();
            }
            "close-side" => (self.selected, self.details) = (None, None),
            "shot-prev" | "shot-next" => {
                if let Some(n) = self.current().and_then(|p| self.listing(&p).map(|l| l.screenshots.len())).filter(|n| *n > 0) {
                    self.shot = (self.shot + if name == "shot-next" { 1 } else { n - 1 }) % n;
                }
            }
            "video" | "website" => {
                let address = self.current().and_then(|p| self.listing(&p).and_then(|l| if name == "video" { l.videos.first().cloned() } else { Some(l.homepage.clone()) }));
                if let Some(a) = address.filter(|a| a.starts_with("https://")) {
                    self.requests.push(Request::Spawn(vec!["xdg-open".into(), a]));
                }
            }
            "install" => {
                if let Some(p) = self.current() {
                    self.ask(p, false);
                }
            }
            "remove" => {
                if let Some(p) = self.current() {
                    self.ask(p, true);
                }
            }
            "open" => {
                if let Some(p) = self.current().filter(|p| p.source == Source::Flatpak && pkg::valid_name(&p.name)) {
                    self.requests.push(Request::Spawn(vec!["flatpak".into(), "run".into(), p.name]));
                }
            }
            "yes" => self.proceed(),
            "no" => self.confirm = None,
            "job-close" => {
                self.job = None;
                self.reload();
            }
            "update-system" => {
                let change = pkg::update_system(self.system.as_ref());
                self.ask_plain(change, "Update");
            }
            "update-flatpak" => self.ask_plain(pkg::update_flatpaks(), "Update"),
            "get-flathub" => self.ask_plain(pkg::add_flathub(), "Add"),
            "get-flatpak" => self.ask(Package { name: "flatpak".into(), origin: "extra".into(), ..Default::default() }, false),
            _ => {}
        }
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-software"
    }
    fn title(&self) -> String {
        "Software".into()
    }
    fn initial_size(&self) -> (f32, f32) {
        (1040.0, 700.0)
    }
    fn theme(&mut self, s: &Settings) {
        self.tokens = Tokens::from_settings(s);
    }
    fn render(&mut self, c: &mut Canvas) {
        // typed words are searched a moment after the typing stops
        if self.typed.is_none_or(|t| t.elapsed() >= Duration::from_millis(450)) {
            self.typed = None;
            self.refresh();
        }
        self.read_catalogue();
        self.draw(c);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if self.dragging {
            self.search.point(x, y, true);
        }
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        self.mouse = (x, y);
        match button {
            Button::Left => {
                let Some(name) = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone()) else { return };
                if name == "search" {
                    self.search.point(x, y, mods.shift);
                    self.dragging = true;
                } else {
                    self.press_on(&name);
                }
            }
            Button::Back => {
                if self.confirm.take().is_none() && self.selected.take().is_none() {
                    let i = TABS.iter().position(|t| t.0 == self.tab).unwrap_or(0);
                    self.show(TABS[i.saturating_sub(1)].0);
                }
            }
            _ => {}
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {
        self.dragging = false;
    }
    fn wheel(&mut self, lines: f32, _sideways: f32, _mods: Mods) {
        if self.confirm.is_some() || self.control("side").is_some_and(|r| r.contains(self.mouse.0, self.mouse.1)) {
            self.side_scroll = (self.side_scroll + lines * 40.0).max(0.0);
        } else {
            self.scroll = (self.scroll + lines * ROW).max(0.0);
        }
    }
    fn key(&mut self, key: Key, mods: Mods) {
        match key {
            Key::Char('w' | 'q') if mods.ctrl => {
                if self.job.as_ref().is_none_or(|j| j.done.is_some()) {
                    self.requests.push(Request::Quit);
                }
            }
            Key::Escape => {
                if self.confirm.take().is_some() {
                } else if self.job.as_ref().is_some_and(|j| j.done.is_some()) {
                    self.press_on("job-close");
                } else if self.selected.take().is_none() {
                    self.search.set("");
                    self.typed = None;
                }
            }
            _ if self.confirm.is_some() || self.job.is_some() => {}
            Key::F(5) => self.reload(),
            Key::Up | Key::Down => {
                let n = self.shown().len();
                if n > 0 {
                    let i = match self.selected {
                        None => 0,
                        Some(i) if key == Key::Up => i.saturating_sub(1),
                        Some(i) => (i + 1).min(n - 1),
                    };
                    self.select(i);
                    let top = i as f32 * ROW;
                    self.scroll = self.scroll.clamp((top - self.size.1 * 0.5).max(0.0), top);
                }
            }
            Key::Enter => {
                self.typed = None;
                if let Some(p) = self.current() {
                    if !p.installed {
                        self.ask(p, false);
                    }
                }
            }
            _ => {
                let before = self.search.text().to_string();
                match self.search.key(key, mods) {
                    Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                    Outcome::Paste => self.requests.push(Request::Paste),
                    _ => {}
                }
                if before != self.search.text() {
                    self.typed = Some(Instant::now());
                    (self.selected, self.scroll) = (None, 0.0);
                }
            }
        }
    }
    fn paste(&mut self, text: Option<String>) {
        if let Some(t) = text {
            self.search.paste(&t);
            self.typed = Some(Instant::now());
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let mut changed = self.poll();
        if self.typed.is_some_and(|t| t.elapsed() >= Duration::from_millis(450)) {
            changed = true;
        }
        let busy = self.shots.values().any(Option::is_none) || (self.catalog_asked && self.catalog.is_none()) || self.loading || self.checking || self.preparing || self.typed.is_some() || self.job.as_ref().is_some_and(|j| j.done.is_none());
        (changed, Duration::from_millis(if busy { 80 } else { 900 }))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
