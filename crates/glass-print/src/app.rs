//! The print window: a preview of each sheet on the left, every choice on the right.
use crate::cups::{self, Choice, Service};
use crate::doc::{self, Document, Layout};
use crate::options::{MARGIN_NAMES, Options, PER_SHEET, QUALITY, SCALING, SIDES, WHICH};
use glass_app::{Button, Program, Request};
use glass_pkg::System;
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::picker::{self, Browse};
use glass_ui::field::{Field, wrap};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use tiny_skia::Pixmap;

pub const SAVE: &str = "Save as PDF";
const ROW: f32 = 34.0;

enum Msg {
    Service(Service),
    Choices(String, Vec<Choice>),
    Page(String, Result<Pixmap, String>),
    Done(Result<String, String>),
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    None,
    Range,
    Path,
    Name,
    Address,
}

pub struct App {
    system: Arc<dyn System>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    doc: Option<Document>,
    pub path: Option<PathBuf>,
    pub service: Option<Service>,
    /// Index into [`App::destinations`].
    pub printer: usize,
    chose_printer: bool,
    pub opts: Options,
    pub choices: Vec<Choice>,
    pub sheet: usize,
    /// (text, good news)
    pub message: Option<(String, bool)>,
    pub saved: Option<PathBuf>,
    pub busy: bool,
    pub save_dir: PathBuf,
    adding: bool,
    pub path_field: Field,
    /// The file picker, choosing what to print.
    pub browse: Browse<()>,
    /// The pointer is held down in a box, selecting.
    dragging: bool,
    pub range_field: Field,
    pub name_field: Field,
    pub address_field: Field,
    focus: Focus,
    pages: HashMap<String, Result<Pixmap, String>>,
    rendering: HashSet<String>,
    /// Page count for the current paper (counting text pages is work).
    count: Option<(Layout, usize)>,
    scroll: f32,
    tokens: Tokens,
    mouse: (f32, f32),
    options_area: Rect,
    hits: Vec<(String, Rect)>,
    requests: Vec<Request>,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from)
}
/// A name in `dir` that overwrites nothing.
fn free_name(dir: &Path, stem: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.pdf"));
    if !first.exists() {
        return first;
    }
    (2..10_000).map(|n| dir.join(format!("{stem} ({n}).pdf"))).find(|p| !p.exists()).unwrap_or(first)
}

impl App {
    pub fn new(system: Arc<dyn System>) -> App {
        let (tx, rx) = channel();
        let mut app = App { dragging: false, browse: Default::default(), system, tx, rx, doc: None, path: None, service: None, printer: 0, chose_printer: false, opts: Options::default(), choices: vec![], sheet: 0, message: None, saved: None, busy: false, save_dir: home().join("Documents"), adding: false, path_field: Field::new("", false), range_field: Field::new("", false), name_field: Field::new("", false), address_field: Field::new("", false), focus: Focus::Path, pages: HashMap::new(), rendering: HashSet::new(), count: None, scroll: 0.0, tokens: Tokens::from_settings(&Settings::default()), mouse: (-1.0, -1.0), options_area: Rect::new(0.0, 0.0, 0.0, 0.0), hits: vec![], requests: vec![] };
        app.look();
        app
    }
    /// Ask about the printing service and its printers.
    pub fn look(&mut self) {
        let (s, tx) = (self.system.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Service(cups::service(s.as_ref())));
        });
    }
    pub fn add_mode(&mut self) {
        self.adding = true;
        self.focus = Focus::Address;
    }
    pub fn open(&mut self, path: &Path) {
        (self.sheet, self.count, self.message, self.saved) = (0, None, None, None);
        self.pages.clear();
        self.rendering.clear();
        match Document::load(path) {
            Ok(d) => {
                self.doc = Some(d);
                self.path = Some(path.to_path_buf());
                self.focus = Focus::None;
            }
            Err(e) => {
                self.doc = None;
                self.message = Some((e, false));
                self.path_field.set(&path.display().to_string());
                self.focus = Focus::Path;
            }
        }
    }
    pub fn destinations(&self) -> Vec<String> {
        let mut v: Vec<String> = match &self.service {
            Some(Service::Running(p)) => p.iter().map(|p| p.name.clone()).collect(),
            _ => vec![],
        };
        v.push(SAVE.into());
        v
    }
    pub fn destination(&self) -> String {
        let d = self.destinations();
        d[self.printer.min(d.len() - 1)].clone()
    }
    fn saving(&self) -> bool {
        self.destination() == SAVE
    }
    fn choose_printer(&mut self, i: usize) {
        self.printer = i;
        self.choices.clear();
        self.opts.extra.clear();
        let name = self.destination();
        if name != SAVE {
            let (s, tx) = (self.system.clone(), self.tx.clone());
            std::thread::spawn(move || {
                let c = cups::options(s.as_ref(), &name);
                let _ = tx.send(Msg::Choices(name, c));
            });
        }
    }
    pub fn layout(&self) -> Layout {
        Layout { paper: doc::paper_size(&self.opts.paper, self.opts.landscape), margin: doc::MARGINS[self.opts.margins.min(2)] }
    }
    pub fn page_count(&mut self) -> usize {
        let l = self.layout();
        match self.count {
            Some((at, n)) if at == l => n,
            _ => {
                let n = self.doc.as_ref().map_or(0, |d| d.pages(l));
                self.count = Some((l, n));
                n
            }
        }
    }
    /// The pages on each sheet.
    pub fn sheets(&mut self) -> Result<Vec<Vec<usize>>, String> {
        let n = self.page_count();
        let per = if self.saving() { 1 } else { PER_SHEET[self.opts.per_sheet.min(5)] as usize };
        let mut o = self.opts.clone();
        if self.saving() {
            o.reverse = false;
        }
        Ok(o.pages(n)?.chunks(per).map(<[usize]>::to_vec).collect())
    }
    /// Print, or write the PDF.
    pub fn print(&mut self) {
        if self.busy {
            return;
        }
        let (Some(path), count, l) = (self.path.clone(), self.page_count(), self.layout()) else { return };
        if self.doc.is_none() {
            return;
        }
        (self.message, self.saved) = (None, None);
        let pages = match self.sheets() {
            Ok(s) => s.concat(),
            Err(e) => {
                self.message = Some((e, false));
                return;
            }
        };
        let Some(d) = self.doc.as_ref() else { return };
        let title = path.file_name().map_or_else(|| "Document".into(), |n| n.to_string_lossy().into_owned());
        let destination = self.destination();
        let (system, tx) = (self.system.clone(), self.tx.clone());
        let pdf = match d {
            Document::Pdf { path, .. } => Some(path.clone()),
            _ => None,
        };
        if destination == SAVE {
            let stem = path.file_stem().map_or_else(|| "Document".into(), |n| n.to_string_lossy().into_owned());
            if let Err(e) = std::fs::create_dir_all(&self.save_dir) {
                self.message = Some((format!("{}: {e}", self.save_dir.display()), false));
                return;
            }
            let out = free_name(&self.save_dir, &stem);
            let all = pages.len() == count;
            let r = match pdf {
                None => d.write_pdf(l, &pages, &out),
                Some(from) if all => std::fs::copy(&from, &out).map(|_| ()).map_err(|e| e.to_string()),
                Some(from) => {
                    // only some pages: ghostscript writes them out
                    let list = crate::options::ranges(&pages);
                    let argv = ["gs", "-dBATCH", "-dNOPAUSE", "-dQUIET", "-dSAFER", "-sDEVICE=pdfwrite", &format!("-sPageList={list}"), &format!("-sOutputFile={}", out.display().to_string().replace('%', "%%")), "-f"].map(String::from);
                    let from = from.display().to_string();
                    let mut argv: Vec<&str> = argv.iter().map(String::as_str).collect();
                    argv.push(&from);
                    system.read(&argv).map(|_| ())
                }
            };
            match r {
                Ok(()) => {
                    self.message = Some((format!("Saved to {}", out.display()), true));
                    self.saved = Some(out);
                }
                Err(e) => self.message = Some((e, false)),
            }
            return;
        }
        // to a printer: a PDF goes as it is; anything else is first laid out as one
        let (file, laid_out) = match pdf {
            Some(p) => (p, false),
            None => {
                let tmp = glass_ui::settings::cache_dir().join("print").join(format!("job-{}.pdf", std::process::id()));
                let all: Vec<usize> = (1..=count).collect();
                if let Err(e) = std::fs::create_dir_all(tmp.parent().unwrap_or(&tmp)).map_err(|e| e.to_string()).and_then(|_| d.write_pdf(l, &all, &tmp)) {
                    self.message = Some((e, false));
                    return;
                }
                (tmp, true)
            }
        };
        let argv = match self.opts.lp(&destination, &title, &file.display().to_string(), count, laid_out) {
            Ok(a) => a,
            Err(e) => {
                self.message = Some((e, false));
                return;
            }
        };
        self.busy = true;
        std::thread::spawn(move || {
            let args: Vec<&str> = argv.iter().map(String::as_str).collect();
            let r = system.read(&args).map(|said| format!("Sent to {destination}. {}", said.trim()));
            // lp has copied the file into its queue
            if laid_out {
                let _ = std::fs::remove_file(file);
            }
            let _ = tx.send(Msg::Done(r));
        });
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(m) = self.rx.try_recv() {
            changed = true;
            match m {
                Msg::Service(s) => {
                    let default = match &s {
                        Service::Running(p) => p.iter().position(|p| p.default).or((!p.is_empty()).then_some(0)),
                        _ => None,
                    };
                    self.service = Some(s);
                    // the default printer is chosen until the user picks another
                    let keep = self.chose_printer && self.printer < self.destinations().len();
                    if !keep {
                        self.choose_printer(default.unwrap_or(self.destinations().len() - 1));
                    }
                }
                Msg::Choices(name, c) => {
                    if self.destination() == name {
                        for ch in &c {
                            let now = ch.choices[ch.current].as_str();
                            match ch.key.as_str() {
                                "PageSize" => self.opts.paper = now.into(),
                                "Duplex" => self.opts.sides = if now.contains("NoTumble") { 1 } else if now.contains("Tumble") { 2 } else { 0 },
                                "ColorModel" => self.opts.mono = now.to_ascii_lowercase().contains("gray"),
                                _ => {}
                            }
                        }
                        self.choices = c;
                    }
                }
                Msg::Page(key, r) => {
                    self.rendering.remove(&key);
                    self.pages.insert(key, r);
                }
                Msg::Done(r) => {
                    glass_ui::sound::cue(if r.is_ok() { glass_ui::sound::Sfx::Success } else { glass_ui::sound::Sfx::Error });
                    self.busy = false;
                    self.message = Some(match r {
                        Ok(m) => (m, true),
                        Err(e) => (e, false),
                    });
                }
            }
        }
        changed
    }
    /// The picture of page `n` at about `dpi`, if it is ready (PDF pages are drawn on another thread).
    fn page_image(&mut self, n: usize, dpi: f32) -> Option<Result<Pixmap, String>> {
        let l = self.layout();
        let dpi = ((dpi / 12.0).ceil() * 12.0).clamp(12.0, 168.0);
        let mono = self.opts.mono && !self.saving();
        // a PDF's pages look the same on any paper; the others are laid out again
        let on = if matches!(self.doc, Some(Document::Pdf { .. })) { String::new() } else { format!("{l:?}") };
        let key = format!("{n}/{dpi}/{mono}/{on}");
        if let Some(r) = self.pages.get(&key) {
            return Some(r.clone());
        }
        if self.pages.len() > 60 {
            self.pages.clear();
        }
        match self.doc.as_ref()? {
            Document::Pdf { path, .. } => {
                if self.rendering.len() < 4 && self.rendering.insert(key.clone()) {
                    let (path, tx) = (path.clone(), self.tx.clone());
                    std::thread::spawn(move || {
                        let r = doc::render_pdf(&path, n, dpi).map(|p| if mono { gray(p) } else { p });
                        let _ = tx.send(Msg::Page(key, r));
                    });
                }
                None
            }
            d => {
                let r = d.render(n, l, dpi).map(|p| if mono { gray(p) } else { p });
                self.pages.insert(key, r.clone());
                Some(r)
            }
        }
    }

    // ------------------------------------------------------------------ drawing
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| h.1)
    }
    fn button(&mut self, c: &mut Canvas, name: &str, r: Rect, label: &str, primary: bool) {
        c.cursor_area(r, "pointer");
        let t = self.tokens.clone();
        let hover = r.contains(self.mouse.0, self.mouse.1);
        c.fill_rrect(r, 8.0, if primary { t.accent } else { t.wash(if hover { 44 } else { 24 }) });
        if hover {
            c.stroke_rrect(r.inset(0.5), 8.0, 1.2, t.text);
        }
        let label = c.ellipsize(label, 12.5, true, r.w - 8.0);
        let w = c.text_width(&label, 12.5, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 12.5, true, if primary { t.accent_text } else { t.text });
        self.hits.push((name.to_string(), r));
    }
    /// Wrapped text; returns the height used.
    fn para(c: &mut Canvas, x: f32, y: f32, w: f32, text: &str, size: f32, color: [u8; 4]) -> f32 {
        let lines = wrap(text, w, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), size, false));
        for (k, (a, b)) in lines.iter().take(6).enumerate() {
            c.text(x, y + size + k as f32 * (size + 5.0), &text[*a..*b], size, false, color);
        }
        lines.len().min(6) as f32 * (size + 5.0) + 6.0
    }
    fn field(&mut self, c: &mut Canvas, which: Focus, name: &str, r: Rect, hint: &str) {
        let t = self.tokens.clone();
        let focused = self.focus == which;
        let f = match which {
            Focus::Range => &mut self.range_field,
            Focus::Name => &mut self.name_field,
            Focus::Address => &mut self.address_field,
            _ => &mut self.path_field,
        };
        f.draw(c, &t, r, hint, focused);
        self.hits.push((name.to_string(), r));
    }
    fn draw(&mut self, c: &mut Canvas) {
        let (w, h) = c.logical_size();
        let t = self.tokens.clone();
        c.clear();
        let s = t.opaque_surface;
        let base = if t.high_contrast { if t.dark { [0, 0, 0, 255] } else { [255, 255, 255, 255] } } else { [s[0], s[1], s[2], if t.opaque { 255 } else { 214 }] };
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, base);
        self.hits.clear();
        if self.adding {
            return self.draw_add(c, w);
        }
        if self.doc.is_none() {
            return self.draw_open(c, w);
        }
        let side = (w * 0.46).clamp(250.0, 360.0).min(w - 160.0);
        self.draw_preview(c, Rect::new(12.0, 12.0, w - side - 36.0, h - 24.0));
        self.draw_options(c, Rect::new(w - side - 12.0, 12.0, side, h - 24.0));
    }
    fn draw_add(&mut self, c: &mut Canvas, w: f32) {
        let t = self.tokens.clone();
        let width = (w - 48.0).min(560.0);
        c.text(24.0, 40.0, "Add a printer", 20.0, true, t.text);
        let mut y = 56.0 + Self::para(c, 24.0, 56.0, width, "Type the printer's network address. Most printers made in the last ten years work with ipp://NAME-OR-NUMBER/ipp/print. Adding asks for an administrator password in a terminal window.", 13.0, t.text_dim);
        c.text(24.0, y + 14.0, "Address", 12.5, true, t.text);
        self.field(c, Focus::Address, "field:address", Rect::new(24.0, y + 20.0, width, 34.0), "ipp://192.168.1.20/ipp/print");
        y += 66.0;
        c.text(24.0, y + 14.0, "Name", 12.5, true, t.text);
        self.field(c, Focus::Name, "field:name", Rect::new(24.0, y + 20.0, width, 34.0), "Office_printer");
        y += 70.0;
        self.button(c, "add", Rect::new(24.0, y, 130.0, 34.0), "Add printer…", true);
        y += 48.0;
        if let Some((m, good)) = self.message.clone() {
            Self::para(c, 24.0, y, width, &m, 13.0, if good { t.accent } else { t.danger });
        }
    }
    fn draw_open(&mut self, c: &mut Canvas, w: f32) {
        let t = self.tokens.clone();
        let width = (w - 48.0).min(620.0);
        c.text(24.0, 40.0, "Print", 20.0, true, t.text);
        let y = 52.0 + Self::para(c, 24.0, 52.0, width, "Choose Print in an application or in Files, drop a file here, or browse for it.", 13.0, t.text_dim);
        self.field(c, Focus::Path, "field:path", Rect::new(24.0, y + 6.0, width - 188.0, 34.0), "/home/you/Documents/letter.pdf");
        self.button(c, "browse", Rect::new(24.0 + width - 178.0, y + 8.0, 90.0, 30.0), "Browse…", false);
        self.button(c, "open", Rect::new(24.0 + width - 82.0, y + 8.0, 82.0, 30.0), "Open", true);
        if let Some((m, _)) = self.message.clone() {
            Self::para(c, 24.0, y + 50.0, width, &m, 13.0, t.danger);
        }
    }
    fn draw_preview(&mut self, c: &mut Canvas, area: Rect) {
        let t = self.tokens.clone();
        c.fill_rrect(area, 12.0, [0, 0, 0, 60]);
        let sheets = match self.sheets() {
            Ok(s) => s,
            Err(e) => {
                Self::para(c, area.x + 14.0, area.y + 14.0, area.w - 28.0, &e, 13.0, t.text_dim);
                return;
            }
        };
        self.sheet = self.sheet.min(sheets.len() - 1);
        let on = sheets[self.sheet].clone();
        let per = if self.saving() { 1 } else { PER_SHEET[self.opts.per_sheet.min(5)] };
        let l = self.layout();
        // a saved PDF keeps its own page size
        let page = self.doc.as_ref().map_or(l.paper, |d| d.page_size(l));
        let (mut pw, mut ph) = if self.saving() { page } else { l.paper };
        // two and six pages share a sheet turned the other way
        let (cols, rows) = match per {
            2 => (2, 1),
            4 => (2, 2),
            6 => (3, 2),
            9 => (3, 3),
            16 => (4, 4),
            _ => (1, 1),
        };
        if matches!(per, 2 | 6) {
            std::mem::swap(&mut pw, &mut ph);
        }
        let room = Rect::new(area.x + 16.0, area.y + 16.0, (area.w - 32.0).max(10.0), (area.h - 76.0).max(10.0));
        let k = (room.w / pw).min(room.h / ph);
        let sheet = Rect::new(room.x + (room.w - pw * k) / 2.0, room.y + (room.h - ph * k) / 2.0, pw * k, ph * k);
        c.soft_shadow(sheet, 3.0, 16.0, 0.7);
        c.fill_rrect(sheet, 2.0, [255, 255, 255, 255]);
        let scale = c.scale();
        for (i, n) in on.iter().enumerate() {
            let cell = Rect::new(sheet.x + (i % cols) as f32 * sheet.w / cols as f32, sheet.y + (i / cols) as f32 * sheet.h / rows as f32, sheet.w / cols as f32, sheet.h / rows as f32);
            let cell = if per > 1 { cell.inset(3.0) } else { cell };
            let fit = (cell.w / page.0).min(cell.h / page.1);
            let z = match (per, self.opts.scaling, self.saving()) {
                (1, 1, false) => k,
                (1, 2, false) => (cell.w / page.0).max(cell.h / page.1),
                _ => fit,
            };
            let r = Rect::new(cell.x + (cell.w - page.0 * z) / 2.0, cell.y + (cell.h - page.1 * z) / 2.0, page.0 * z, page.1 * z);
            match self.page_image(*n, 72.0 * z * scale) {
                Some(Ok(img)) => {
                    c.push_clip(cell);
                    c.draw_image_fit(r, &img);
                    c.pop_clip();
                }
                Some(Err(e)) => {
                    Self::para(c, cell.x + 8.0, cell.y + 8.0, cell.w - 16.0, &e, 11.0, [150, 30, 30, 255]);
                }
                None => {
                    c.text(cell.x + 10.0, cell.y + 22.0, "Drawing…", 11.0, false, [110, 110, 120, 255]);
                }
            }
            if per > 1 {
                c.stroke_rrect(cell, 1.0, 0.6, [190, 190, 196, 255]);
            }
        }
        let bar = area.bottom() - 40.0;
        let mid = area.x + area.w / 2.0;
        self.button(c, "prev", Rect::new(mid - 110.0, bar, 34.0, 28.0), "‹", false);
        self.button(c, "next", Rect::new(mid + 76.0, bar, 34.0, 28.0), "›", false);
        let label = format!("{} {} of {}", if self.saving() { "Page" } else { "Sheet" }, self.sheet + 1, sheets.len());
        let lw = c.text_width(&label, 12.5, false);
        c.text(mid - lw / 2.0, bar + 19.0, &label, 12.5, false, t.text);
    }
    /// A row: label, then ‹ value ›.
    #[allow(clippy::too_many_arguments)]
    fn choice(&mut self, c: &mut Canvas, x: f32, y: &mut f32, w: f32, key: &str, label: &str, value: &str) {
        let t = self.tokens.clone();
        let label = c.ellipsize(label, 12.5, false, w * 0.4);
        c.text(x, *y + 20.0, &label, 12.5, false, t.text_dim);
        let bx = x + w * 0.4 + 4.0;
        self.button(c, &format!("{key}-"), Rect::new(bx, *y + 3.0, 26.0, 26.0), "‹", false);
        self.button(c, &format!("{key}+"), Rect::new(x + w - 26.0, *y + 3.0, 26.0, 26.0), "›", false);
        let room = x + w - 26.0 - (bx + 26.0) - 8.0;
        let value = c.ellipsize(value, 12.5, true, room);
        let vw = c.text_width(&value, 12.5, true);
        c.text(bx + 30.0 + (room - vw) / 2.0, *y + 20.0, &value, 12.5, true, t.text);
        *y += ROW;
    }
    fn draw_options(&mut self, c: &mut Canvas, area: Rect) {
        let t = self.tokens.clone();
        self.options_area = area;
        let foot = 96.0;
        let view = Rect::new(area.x, area.y, area.w, (area.h - foot).max(0.0));
        let (x, w) = (area.x + 2.0, area.w - 8.0);
        let mut y = view.y - self.scroll;
        c.push_clip(view);
        let before = self.hits.len();
        let name = self.path.as_ref().and_then(|p| p.file_name()).map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let name = c.ellipsize(&name, 15.0, true, w);
        c.text(x, y + 18.0, &name, 15.0, true, t.text);
        y += 30.0;
        match self.service.clone() {
            Some(Service::Missing) => {
                y += Self::para(c, x, y, w, "Printing is not set up: CUPS, the printing service, is not installed. You can still save a PDF.", 12.5, [235, 160, 60, 255]);
                self.button(c, "setup", Rect::new(x, y, 150.0, 28.0), "Set up printing…", false);
                y += 36.0;
            }
            Some(Service::Stopped) => {
                y += Self::para(c, x, y, w, "The printing service is not running. You can still save a PDF.", 12.5, [235, 160, 60, 255]);
                self.button(c, "start", Rect::new(x, y, 150.0, 28.0), "Start printing…", false);
                y += 36.0;
            }
            Some(Service::Running(p)) if p.is_empty() => {
                y += Self::para(c, x, y, w, "No printer has been added yet (Settings → Printers).", 12.5, t.text_dim);
            }
            _ => {}
        }
        let saving = self.saving();
        let dest = self.destination();
        let state = match &self.service {
            Some(Service::Running(p)) => p.iter().find(|p| p.name == dest).map(|p| p.state.clone()),
            _ => None,
        };
        let o = self.opts.clone();
        self.choice(c, x, &mut y, w, "printer", "Printer", &dest);
        if let Some(s) = state.filter(|s| s == "paused") {
            y += Self::para(c, x, y - 4.0, w, &format!("This printer is {s}: the job will wait."), 12.0, [235, 160, 60, 255]);
        }
        if !saving {
            self.choice(c, x, &mut y, w, "copies", "Copies", &o.copies.to_string());
            if o.copies > 1 {
                self.choice(c, x, &mut y, w, "collate", "Collate", if o.collate { "On" } else { "Off" });
            }
        }
        self.choice(c, x, &mut y, w, "which", "Pages", WHICH[o.which.min(3)]);
        if o.which == 3 {
            self.field(c, Focus::Range, "field:range", Rect::new(x + w * 0.4 + 4.0, y, w * 0.6 - 4.0, 30.0), "1-3, 5");
            y += ROW;
        }
        if matches!(self.doc, Some(Document::Text(_) | Document::Picture(_))) || !saving {
            self.choice(c, x, &mut y, w, "paper", "Paper", &o.paper);
            self.choice(c, x, &mut y, w, "turn", "Orientation", if o.landscape { "Landscape" } else { "Portrait" });
        }
        if matches!(self.doc, Some(Document::Text(_) | Document::Picture(_))) {
            self.choice(c, x, &mut y, w, "margins", "Margins", MARGIN_NAMES[o.margins.min(2)]);
        }
        if !saving {
            self.choice(c, x, &mut y, w, "sides", "Sides", SIDES[o.sides.min(2)]);
            self.choice(c, x, &mut y, w, "colour", "Colour", if o.mono { "Black and white" } else { "Colour" });
            self.choice(c, x, &mut y, w, "quality", "Quality", QUALITY[o.quality.min(2)]);
            self.choice(c, x, &mut y, w, "per", "Pages per sheet", &PER_SHEET[o.per_sheet.min(5)].to_string());
            self.choice(c, x, &mut y, w, "scaling", "Size", SCALING[o.scaling.min(2)]);
            self.choice(c, x, &mut y, w, "reverse", "Reverse order", if o.reverse { "On" } else { "Off" });
            let more: Vec<Choice> = self.choices.iter().filter(|c| !["PageSize", "PageRegion", "Duplex", "ColorModel", "cupsPrintQuality"].contains(&c.key.as_str())).cloned().collect();
            if !more.is_empty() {
                c.text(x, y + 18.0, "This printer", 12.5, true, t.text);
                y += 26.0;
                for ch in more {
                    let value = o.extra.get(&ch.key).cloned().unwrap_or_else(|| ch.choices[ch.current].clone());
                    self.choice(c, x, &mut y, w, &format!("own:{}", ch.key), &ch.label, &value);
                }
            }
        }
        c.pop_clip();
        // rows scrolled out of sight take no clicks
        let mut i = before;
        while i < self.hits.len() {
            let r = self.hits[i].1;
            if r.bottom() > view.bottom() + 1.0 || r.y < view.y - 1.0 {
                self.hits.remove(i);
            } else {
                i += 1;
            }
        }
        let total = y + self.scroll - view.y;
        self.scroll = self.scroll.min((total - view.h).max(0.0));
        let yb = area.bottom() - foot + 8.0;
        if let Some((m, good)) = self.message.clone() {
            let lines = wrap(&m, w, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 12.0, false));
            for (k, (a, b)) in lines.into_iter().take(2).enumerate() {
                c.text(x, yb + 12.0 + k as f32 * 16.0, &m[a..b], 12.0, false, if good { t.accent } else { t.danger });
            }
        } else if let Ok(s) = self.sheets() {
            let both = if !saving && self.opts.sides > 0 { 2 } else { 1 };
            let paper = s.len().div_ceil(both) * if saving { 1 } else { self.opts.copies as usize };
            let text = if saving { format!("{} page{} will be saved", s.len(), if s.len() == 1 { "" } else { "s" }) } else { format!("{paper} sheet{} of paper", if paper == 1 { "" } else { "s" }) };
            c.text(x, yb + 12.0, &text, 12.0, false, t.text_dim);
        }
        let label = if self.busy { "Sending…" } else if saving { "Save" } else { "Print" };
        self.button(c, "print", Rect::new(area.right() - 126.0, area.bottom() - 40.0, 120.0, 36.0), label, true);
        if self.saved.is_some() {
            self.button(c, "show", Rect::new(area.right() - 230.0, area.bottom() - 40.0, 96.0, 36.0), "Open it", false);
        } else {
            self.button(c, "cancel", Rect::new(area.right() - 230.0, area.bottom() - 40.0, 96.0, 36.0), "Close", false);
        }
    }
    fn step(&mut self, key: &str, up: bool) {
        let turn = |v: usize, n: usize| if up { (v + 1) % n } else { (v + n - 1) % n };
        match key {
            "printer" => {
                let i = turn(self.printer.min(self.destinations().len() - 1), self.destinations().len());
                self.chose_printer = true;
                self.choose_printer(i);
            }
            "copies" => self.opts.copies = if up { (self.opts.copies + 1).min(999) } else { self.opts.copies.saturating_sub(1).max(1) },
            "collate" => self.opts.collate = !self.opts.collate,
            "which" => {
                self.opts.which = turn(self.opts.which, 4);
                self.focus = if self.opts.which == 3 { Focus::Range } else { Focus::None };
            }
            "paper" => {
                let list: Vec<String> = self.choices.iter().find(|c| c.key == "PageSize").map(|c| c.choices.clone()).unwrap_or_else(|| doc::PAPERS.iter().map(|p| p.0.to_string()).collect());
                let at = list.iter().position(|p| *p == self.opts.paper).unwrap_or(0);
                self.opts.paper = list[turn(at, list.len())].clone();
            }
            "turn" => self.opts.landscape = !self.opts.landscape,
            "margins" => self.opts.margins = turn(self.opts.margins, 3),
            "sides" => self.opts.sides = turn(self.opts.sides, 3),
            "colour" => self.opts.mono = !self.opts.mono,
            "quality" => self.opts.quality = turn(self.opts.quality, 3),
            "per" => self.opts.per_sheet = turn(self.opts.per_sheet, 6),
            "scaling" => self.opts.scaling = turn(self.opts.scaling, 3),
            "reverse" => self.opts.reverse = !self.opts.reverse,
            own => {
                if let Some(ch) = own.strip_prefix("own:").and_then(|k| self.choices.iter().find(|c| c.key == k)) {
                    let now = self.opts.extra.get(&ch.key).and_then(|v| ch.choices.iter().position(|c| c == v)).unwrap_or(ch.current);
                    let value = ch.choices[turn(now, ch.choices.len())].clone();
                    self.opts.extra.insert(ch.key.clone(), value);
                }
            }
        }
        (self.message, self.saved) = (None, None);
    }
    fn add(&mut self) {
        let name = self.name_field.text().trim().to_string();
        let uri = self.address_field.text().trim().to_string();
        let name = if name.is_empty() { cups::name_for(uri.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("")) } else { cups::name_for(&name) };
        self.message = Some(match cups::add(&name, &uri).and_then(|ch| glass_pkg::in_terminal(self.system.as_ref(), &ch)) {
            Ok(argv) => {
                self.requests.push(Request::Spawn(argv));
                (format!("Adding \"{name}\" in a terminal window."), true)
            }
            Err(e) => (e, false),
        });
    }
    fn press_on(&mut self, name: &str) {
        match name {
            "print" => self.print(),
            "cancel" => self.requests.push(Request::Quit),
            "show" => {
                if let Some(p) = &self.saved {
                    self.requests.push(Request::Spawn(vec!["xdg-open".into(), p.display().to_string()]));
                }
            }
            "prev" => self.sheet = self.sheet.saturating_sub(1),
            "next" => self.sheet += 1,
            "open" => {
                let p = self.path_field.text().trim().to_string();
                if !p.is_empty() {
                    let p = p.strip_prefix("~/").map_or_else(|| PathBuf::from(&p), |rest| home().join(rest));
                    self.open(&p);
                }
            }
            "add" => self.add(),
            "browse" => {
                let r = picker::Request::open("Choose a file to print").with_filter("Documents and pictures", &["application/pdf", "image/*", "text/*"]).with_filter("All files", &["*"]).from_typed(self.path_field.text());
                if let Err(e) = self.browse.ask((), &r) {
                    self.message = Some((e, false));
                }
            }
            "setup" | "start" => {
                let ch = cups::set_up(name == "start");
                match glass_pkg::in_terminal(self.system.as_ref(), &ch) {
                    Ok(argv) => {
                        self.requests.push(Request::Spawn(argv));
                        self.message = Some(("Follow the terminal window, then reopen this one.".into(), true));
                    }
                    Err(e) => self.message = Some((e, false)),
                }
            }
            "field:range" => self.focus = Focus::Range,
            "field:path" => self.focus = Focus::Path,
            "field:name" => self.focus = Focus::Name,
            "field:address" => self.focus = Focus::Address,
            _ => {
                if let Some(k) = name.strip_suffix('+') {
                    self.step(k, true);
                } else if let Some(k) = name.strip_suffix('-') {
                    self.step(k, false);
                }
            }
        }
    }
    fn focused(&mut self) -> Option<&mut Field> {
        match self.focus {
            Focus::Range => Some(&mut self.range_field),
            Focus::Path => Some(&mut self.path_field),
            Focus::Name => Some(&mut self.name_field),
            Focus::Address => Some(&mut self.address_field),
            Focus::None => None,
        }
    }
}

fn gray(mut pm: Pixmap) -> Pixmap {
    for p in pm.pixels_mut() {
        let y = ((u32::from(p.red()) * 299 + u32::from(p.green()) * 587 + u32::from(p.blue()) * 114) / 1000) as u8;
        if let Some(g) = tiny_skia::PremultipliedColorU8::from_rgba(y.min(p.alpha()), y.min(p.alpha()), y.min(p.alpha()), p.alpha()) {
            *p = g;
        }
    }
    pm
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-print"
    }
    fn title(&self) -> String {
        match &self.path {
            Some(p) if !self.adding => format!("Print {}", p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())),
            _ if self.adding => "Add a printer".into(),
            _ => "Print".into(),
        }
    }
    fn initial_size(&self) -> (f32, f32) {
        if self.adding { (640.0, 420.0) } else { (920.0, 660.0) }
    }
    fn theme(&mut self, s: &Settings) {
        self.tokens = Tokens::from_settings(s);
    }
    fn render(&mut self, c: &mut Canvas) {
        self.draw(c);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if self.dragging {
            if let Some(f) = self.focused() {
                f.point(x, y, true);
            }
        }
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        self.mouse = (x, y);
        match button {
            Button::Left => {
                let Some(name) = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone()) else {
                    self.focus = Focus::None;
                    return;
                };
                self.press_on(&name);
                if name.starts_with("field:") {
                    if let Some(f) = self.focused() {
                        f.point(x, y, mods.shift);
                        self.dragging = true;
                    }
                }
            }
            Button::Back => self.sheet = self.sheet.saturating_sub(1),
            Button::Forward => self.sheet += 1,
            _ => {}
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {
        self.dragging = false;
    }
    fn wheel(&mut self, lines: f32, _sideways: f32, _mods: Mods) {
        if self.options_area.contains(self.mouse.0, self.mouse.1) {
            self.scroll = (self.scroll + lines * ROW).max(0.0);
        } else if lines > 0.0 {
            self.sheet += 1;
        } else {
            self.sheet = self.sheet.saturating_sub(1);
        }
    }
    fn key(&mut self, key: Key, mods: Mods) {
        match key {
            Key::Char('w' | 'q') if mods.ctrl => self.requests.push(Request::Quit),
            Key::Char('p') if mods.ctrl => self.print(),
            Key::Escape => self.requests.push(Request::Quit),
            Key::Enter => match self.focus {
                Focus::Path => self.press_on("open"),
                Focus::Name | Focus::Address => self.add(),
                _ => self.print(),
            },
            Key::Tab if self.adding => self.focus = if self.focus == Focus::Address { Focus::Name } else { Focus::Address },
            _ => {
                if self.focus == Focus::None {
                    match key {
                        Key::Left | Key::Up | Key::PageUp => self.sheet = self.sheet.saturating_sub(1),
                        Key::Right | Key::Down | Key::PageDown => self.sheet += 1,
                        _ => {}
                    }
                    return;
                }
                let Some(f) = self.focused() else { return };
                let outcome = f.key(key, mods);
                if self.focus == Focus::Range {
                    self.opts.range = self.range_field.text().to_string();
                    self.message = None;
                }
                match outcome {
                    Outcome::Copy(t, _) => self.requests.push(Request::Copy(t)),
                    Outcome::Paste => self.requests.push(Request::Paste),
                    _ => {}
                }
            }
        }
    }
    fn paste(&mut self, text: Option<String>) {
        if let (Some(t), Some(f)) = (text, self.focused()) {
            f.paste(&t);
            self.opts.range = self.range_field.text().to_string();
        }
    }
    fn dropped(&mut self, paths: Vec<PathBuf>) {
        if let Some(p) = paths.first() {
            self.adding = false;
            self.open(p);
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let mut changed = self.poll();
        if let Some((_, chosen)) = self.browse.poll() {
            changed = true;
            if let Some(path) = chosen.into_iter().next() {
                self.open(&path);
            }
        }
        let busy = self.busy || self.browse.busy() || self.service.is_none() || !self.rendering.is_empty();
        (changed, Duration::from_millis(if busy { 60 } else { 900 }))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
