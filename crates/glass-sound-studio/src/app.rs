//! The window: packs on the left, every sound with its switch on the right, and below it a designer that makes a new
//! sound, or a workbench that reshapes the one that is there.
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods, Outcome};
use glass_ui::field::Field;
use glass_ui::picker::{self, Filter, Picking};
use glass_ui::sound::{self, ALL, Sfx};
use glass_ui::soundpack::{self, BUILT_IN, Choices, Clip, PRESETS, Shape, Synth, WAVES};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What a box asking for something is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    NewPack,
    Rename,
    Import,
    Export,
    File,
    Delete,
}
impl Ask {
    fn words(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Ask::NewPack => ("New pack", "It starts as a copy of the pack you are looking at.", "Create"),
            Ask::Rename => ("Rename this pack", "Its sounds stay as they are.", "Rename"),
            Ask::Import => ("Import a pack", "The file's location, for example ~/Downloads/chimes.nacresounds", "Import"),
            Ask::Export => ("Export this pack", "Where to write it. An existing file is never replaced.", "Export"),
            Ask::File => ("Use a sound file", "Its location. WAV is used as it is; other formats are converted (first 5 seconds).", "Use it"),
            Ask::Delete => ("Delete this pack?", "Its sounds are removed from this computer.", "Delete"),
        }
    }
    /// Does it ask where a file is (so Files can answer)?
    fn wants_a_file(self) -> bool {
        matches!(self, Ask::Import | Ask::Export | Ask::File)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Pack(usize),
    New,
    Import,
    Export,
    Rename,
    Delete,
    Use,
    PlayAll,
    Toggle(usize),
    Play(usize),
    Select(usize),
    /// The designer (false) or the workbench (true).
    Tab(bool),
    Wave(usize),
    Preset(usize),
    Surprise,
    Reverse,
    Slider(usize),
    Hear,
    Original,
    Apply,
    FromFile,
    Undo,
    Reset,
    Field,
    Browse,
    Ok,
    Cancel,
}

const DESIGN: [&str; 10] = ["Pitch at the start", "Pitch at the end", "Length", "Swell in", "Fade", "Shimmer", "Wobble", "Breath", "Echo", "Loudness"];
const RESHAPE: [&str; 5] = ["Cut from the start", "Cut from the end", "Volume", "Fade out", "Speed"];
const ROWS: usize = 7;
const ROW: f32 = 34.0;
/// The size the window is laid out for; smaller windows show it scaled down.
const SIZE: (f32, f32) = (940.0, 752.0);

struct Undo {
    pack: String,
    sfx: Sfx,
    wav: Option<Vec<u8>>,
    design: Option<Synth>,
}
struct Browsing {
    ask: Ask,
    picking: Picking,
    pack: String,
    sfx: Sfx,
}

pub struct App {
    config: PathBuf,
    pub choices: Choices,
    pub packs: Vec<String>,
    /// The pack being looked at (empty: built in).
    pub shown: String,
    pub selected: usize,
    pub synth: Synth,
    pub shape: Shape,
    pub reshaping: bool,
    /// The chosen sound as it is now, and which (pack, sound) that is.
    current: Option<(String, usize, Option<Clip>)>,
    pub scroll: usize,
    pub asking: Option<(Ask, Field)>,
    browsing: Option<Browsing>,
    undo: Vec<Undo>,
    playing_all: Option<(usize, Instant)>,
    pub message: String,
    pub bad: bool,
    dragging: Option<usize>,
    selecting: bool,
    pub focus: usize,
    pub hits: Vec<(Rect, Hit)>,
    order: Vec<Hit>,
    sliders: [Rect; 10],
    mouse: (f32, f32),
    zoom: f32,
    tokens: Tokens,
    waves: glass_ui::Ui,
    requests: Vec<Request>,
    surprises: u64,
    /// The program asked for files (tests put their own in its place).
    pub picker: PathBuf,
    /// What was last asked to be heard (tests).
    pub heard: Option<PathBuf>,
}

fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    match (p.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => Path::new(&home).join(rest),
        _ => PathBuf::from(p),
    }
}
/// "window-open" -> "Window open"
pub fn title(name: &str) -> String {
    let s = name.replace('-', " ");
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

impl App {
    pub fn new(config: PathBuf) -> App {
        let choices = Choices::load(&config);
        let packs = soundpack::list(&config);
        let shown = if packs.contains(&choices.pack) { choices.pack.clone() } else { String::new() };
        let zero = Rect::new(0.0, 0.0, 0.0, 0.0);
        let mut waves = glass_ui::Ui::default();
        waves.waves = true;
        App { config, choices, packs, shown, selected: 0, synth: Synth::default(), shape: Shape::default(), reshaping: false, current: None, scroll: 0, asking: None, browsing: None, undo: vec![], playing_all: None, message: String::new(), bad: false, dragging: None, selecting: false, focus: 0, hits: vec![], order: vec![], sliders: [zero; 10], mouse: (-1.0, -1.0), zoom: 1.0, tokens: Tokens::from_settings(&Settings::default()), waves, requests: vec![], surprises: u64::from(std::process::id()), picker: picker::program(), heard: None }
    }
    fn say(&mut self, r: Result<String, String>) {
        (self.message, self.bad) = match r {
            Ok(m) => (m, false),
            Err(e) => (e, true),
        };
        self.packs = soundpack::list(&self.config);
        if !self.shown.is_empty() && !self.packs.contains(&self.shown) {
            self.shown.clear();
        }
        self.current = None;
    }
    fn keep_choices(&mut self) {
        if let Err(e) = self.choices.save(&self.config) {
            self.say(Err(e));
        }
        sound::forget_choices();
    }
    pub fn import(&mut self, file: &Path) {
        let r = soundpack::import(&self.config, file);
        if let Ok(name) = &r {
            self.shown = name.clone();
        }
        self.say(r.map(|n| format!("Imported “{n}”. Press “Use this pack” to hear it everywhere.")));
    }
    pub fn sound(&self) -> Sfx {
        ALL[self.selected.min(ALL.len() - 1)].0
    }
    fn hear(&mut self, path: Option<PathBuf>) {
        if let Some(p) = &path {
            sound::preview(p, 0.8);
        }
        self.heard = path;
    }
    /// The chosen sound as the shown pack has it.
    fn current(&mut self) -> Option<&Clip> {
        if self.current.as_ref().is_none_or(|c| c.0 != self.shown || c.1 != self.selected) {
            let clip = sound::file_in(&self.shown, self.sound()).and_then(|f| std::fs::read(f).ok()).and_then(|b| Clip::read(&b).ok());
            self.current = Some((self.shown.clone(), self.selected, clip));
        }
        self.current.as_ref().and_then(|c| c.2.as_ref())
    }
    /// What the open tab would put in the sound's place.
    fn result(&mut self) -> Option<Vec<u8>> {
        if self.reshaping {
            let shape = self.shape;
            self.current().map(|c| c.shaped(&shape).write())
        } else {
            Some(self.synth.render())
        }
    }
    fn hear_result(&mut self) {
        let Some(bytes) = self.result() else { return self.say(Err("This sound cannot be reshaped; use \"From a file\" to convert it".into())) };
        let at = glass_ui::settings::cache_dir().join("sound-studio-preview.wav");
        let wrote = at.parent().map(std::fs::create_dir_all).is_some_and(|r| r.is_ok()) && std::fs::write(&at, bytes).is_ok();
        self.hear(wrote.then_some(at));
    }
    /// Choose a sound: its design comes back if it was designed here.
    fn select(&mut self, i: usize) {
        if i != self.selected {
            self.shape = Shape::default();
        }
        self.selected = i.min(ALL.len() - 1);
        if let Some(d) = soundpack::designs(&self.config, &self.shown).get(self.sound().name()) {
            self.synth = *d;
        }
        self.scroll = self.scroll.clamp(self.selected.saturating_sub(ROWS - 1), self.selected);
    }
    /// Remember what a sound of one of your packs is now, before changing it.
    fn remember(&mut self, pack: &str, sfx: Sfx) {
        if !soundpack::valid_name(pack) {
            return;
        }
        let wav = std::fs::read(soundpack::dir(&self.config, pack).join(format!("{}.wav", sfx.name()))).ok();
        let design = soundpack::designs(&self.config, pack).get(sfx.name()).copied();
        self.undo.push(Undo { pack: pack.into(), sfx, wav, design });
        if self.undo.len() > 30 {
            self.undo.remove(0);
        }
    }
    fn undo(&mut self) {
        let Some(u) = self.undo.pop() else { return self.say(Err("Nothing to undo".into())) };
        let r = match &u.wav {
            Some(w) => soundpack::replace(&self.config, &u.pack, u.sfx, w),
            None => soundpack::reset(&self.config, &u.pack, u.sfx),
        }
        .and_then(|()| soundpack::keep_design(&self.config, &u.pack, u.sfx, u.design));
        sound::forget_choices();
        self.say(r.map(|()| format!("{} in “{}” is as it was before.", title(u.sfx.name()), u.pack)));
    }
    /// Put bytes in place of a sound of the shown pack.
    fn put(&mut self, bytes: &[u8], design: Option<Synth>, what: &str) {
        let (sfx, pack) = (self.sound(), self.shown.clone());
        self.remember(&pack, sfx);
        let r = soundpack::replace(&self.config, &pack, sfx, bytes).and_then(|()| soundpack::keep_design(&self.config, &pack, sfx, design));
        if r.is_ok() {
            self.hear(sound::file_in(&pack, sfx));
        } else {
            self.undo.pop();
        }
        self.say(r.map(|()| format!("{} now uses {what}.", title(sfx.name()))));
        sound::forget_choices();
    }
    fn open_box(&mut self, a: Ask, text: &str) {
        self.asking = Some((a, Field::new(text, false)));
        // no button is chosen until Tab chooses one, so Enter means what was typed
        self.focus = usize::MAX;
        self.message.clear();
    }
    fn ask(&mut self, a: Ask) {
        let text = match a {
            Ask::Export => format!("~/{}.nacresounds", self.shown),
            Ask::Rename => self.shown.clone(),
            _ => String::new(),
        };
        // files are chosen in Files; typing the location is the way when that cannot be opened
        if a.wants_a_file() {
            if let Err(e) = self.browse(a) {
                self.open_box(a, &text);
                self.say(Err(e));
            }
        } else {
            self.open_box(a, &text);
        }
    }
    fn browse(&mut self, a: Ask) -> Result<(), String> {
        let packs = Filter::new("Nacre sound packs", &["*.nacresounds"]);
        let all = Filter::new("All files", &["*"]);
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut r = picker::Request { dir: home, ..Default::default() };
        match a {
            Ask::Import => {
                (r.title, r.accept, r.filters) = ("Import a sound pack".into(), "Import".into(), vec![packs, all]);
            }
            Ask::Export => {
                (r.mode, r.title, r.accept, r.filters) = (picker::Mode::Save, "Export this sound pack".into(), "Export".into(), vec![packs]);
                r.name = format!("{}.nacresounds", self.shown);
            }
            _ => {
                (r.title, r.accept) = (format!("A sound for “{}”", title(self.sound().name())), "Use it".into());
                r.filters = vec![Filter::new("Sounds", &["audio/*", "*.wav", "*.ogg", "*.oga", "*.mp3", "*.flac", "*.m4a", "*.opus", "*.aiff"]), all];
            }
        }
        let picking = Picking::start_with(&self.picker, &r)?;
        self.message = "Choose the file in the window that opened.".into();
        self.bad = false;
        self.browsing = Some(Browsing { ask: a, picking, pack: self.shown.clone(), sfx: self.sound() });
        Ok(())
    }
    /// The picker answered.
    fn browsed(&mut self) -> bool {
        let Some(answer) = self.browsing.as_mut().and_then(|b| b.picking.poll()) else { return false };
        let b = self.browsing.take().expect("polled");
        self.message.clear();
        let Some(path) = answer.and_then(|a| a.paths().into_iter().next()) else { return true };
        // what was chosen applies to the pack and sound it was asked for
        (self.shown, self.selected) = (b.pack, ALL.iter().position(|a| a.0 == b.sfx).unwrap_or(0));
        let path = if b.ask == Ask::Export && path.extension().is_none() { path.with_extension("nacresounds") } else { path };
        self.use_file(b.ask, &path);
        true
    }
    fn use_file(&mut self, a: Ask, path: &Path) {
        match a {
            Ask::Import => self.import(path),
            Ask::Export => {
                let r = soundpack::export(&self.config, &self.shown, path);
                self.say(r.map(|n| format!("Wrote {n} sound{} to {}", if n == 1 { "" } else { "s" }, path.display())));
            }
            Ask::File => {
                let (sfx, pack) = (self.sound(), self.shown.clone());
                self.remember(&pack, sfx);
                let r = soundpack::replace_from(&self.config, &pack, sfx, path).and_then(|()| soundpack::keep_design(&self.config, &pack, sfx, None));
                if r.is_ok() {
                    self.hear(sound::file_in(&pack, sfx));
                } else {
                    self.undo.pop();
                }
                self.say(r.map(|()| format!("{} now uses your file.", title(sfx.name()))));
            }
            _ => {}
        }
        sound::forget_choices();
    }
    fn confirm(&mut self) {
        let Some((a, field)) = self.asking.take() else { return };
        let text = field.text().to_string();
        match a {
            Ask::NewPack => {
                let name = text.trim().to_string();
                let r = soundpack::create(&self.config, &name, &self.shown);
                if r.is_ok() {
                    self.shown = name.clone();
                }
                self.say(r.map(|_| format!("“{name}” is ready: choose a sound and change it.")));
            }
            Ask::Rename => {
                let (from, name) = (self.shown.clone(), text.trim().to_string());
                let r = soundpack::rename(&self.config, &from, &name);
                if r.is_ok() {
                    for u in self.undo.iter_mut().filter(|u| u.pack == from) {
                        u.pack = name.clone();
                    }
                    self.shown = name.clone();
                    self.choices = Choices::load(&self.config);
                }
                self.say(r.map(|_| format!("The pack is now “{name}”.")));
            }
            Ask::Import | Ask::Export | Ask::File => self.use_file(a, &expand(&text)),
            Ask::Delete => {
                let name = self.shown.clone();
                let r = soundpack::delete(&self.config, &name);
                if r.is_ok() {
                    self.undo.retain(|u| u.pack != name);
                }
                self.choices = Choices::load(&self.config);
                self.say(r.map(|_| format!("“{name}” was deleted.")));
            }
        }
        sound::forget_choices();
    }
    pub fn activate(&mut self, h: Hit) {
        if self.asking.is_some() && !matches!(h, Hit::Ok | Hit::Cancel | Hit::Browse | Hit::Field) {
            return;
        }
        let own = !self.shown.is_empty();
        if !own && matches!(h, Hit::Export | Hit::Rename | Hit::Delete | Hit::FromFile | Hit::Apply | Hit::Reset) {
            return self.say(Err("The built-in sounds stay as they are: make a pack of your own first (New pack)".into()));
        }
        match h {
            Hit::Pack(i) => {
                self.shown = if i == 0 { String::new() } else { self.packs.get(i - 1).cloned().unwrap_or_default() };
                self.message.clear();
                self.shape = Shape::default();
                self.select(self.selected);
            }
            Hit::New => self.ask(Ask::NewPack),
            Hit::Import => self.ask(Ask::Import),
            Hit::Export => self.ask(Ask::Export),
            Hit::Rename => self.ask(Ask::Rename),
            Hit::Delete => self.ask(Ask::Delete),
            Hit::FromFile => self.ask(Ask::File),
            Hit::Use => {
                self.choices.pack = self.shown.clone();
                self.keep_choices();
                let name = if self.shown.is_empty() { BUILT_IN.to_string() } else { self.shown.clone() };
                self.say(Ok(format!("“{name}” is now the sound pack.")));
            }
            Hit::PlayAll => {
                self.playing_all = match self.playing_all {
                    Some(_) => None,
                    None => Some((0, Instant::now())),
                };
            }
            Hit::Toggle(i) => {
                let name = ALL[i].1.to_string();
                if !self.choices.muted.remove(&name) {
                    self.choices.muted.insert(name);
                }
                self.keep_choices();
            }
            Hit::Play(i) => {
                self.select(i);
                self.hear(sound::file_in(&self.shown, ALL[i].0));
            }
            Hit::Select(i) => self.select(i),
            Hit::Tab(reshaping) => {
                self.reshaping = reshaping;
                self.focus = 0;
            }
            Hit::Wave(i) => {
                self.synth.wave = WAVES[i].0;
                self.hear_result();
            }
            Hit::Preset(i) => {
                self.synth = Synth::preset(i);
                self.hear_result();
            }
            Hit::Surprise => {
                self.surprises += 1;
                self.synth = Synth::random(self.surprises);
                self.hear_result();
            }
            Hit::Reverse => {
                self.shape.reverse = !self.shape.reverse;
                self.hear_result();
            }
            Hit::Slider(_) | Hit::Field => {}
            Hit::Hear => self.hear_result(),
            Hit::Original => self.hear(sound::file_in("", self.sound())),
            Hit::Apply => match self.result() {
                Some(bytes) if self.reshaping => {
                    self.put(&bytes, None, "your changes");
                    // what is there now is what is reshaped next
                    self.shape = Shape::default();
                }
                Some(bytes) => {
                    let design = self.synth;
                    self.put(&bytes, Some(design), "your design");
                }
                None => self.say(Err("This sound cannot be reshaped; use \"From a file\" to convert it".into())),
            },
            Hit::Undo => self.undo(),
            Hit::Reset => {
                let (sfx, pack) = (self.sound(), self.shown.clone());
                self.remember(&pack, sfx);
                let r = soundpack::reset(&self.config, &pack, sfx);
                sound::forget_choices();
                self.say(r.map(|_| format!("{} is back to the built-in sound.", title(sfx.name()))));
            }
            Hit::Browse => {
                if let Some(a) = self.asking.as_ref().map(|a| a.0) {
                    match self.browse(a) {
                        Ok(()) => self.asking = None,
                        Err(e) => self.say(Err(e)),
                    }
                }
            }
            Hit::Ok => self.confirm(),
            Hit::Cancel => self.asking = None,
        }
    }

    // ------------------------------------------------------------------------------------------------ sliders
    fn count(&self) -> usize {
        if self.reshaping { RESHAPE.len() } else { DESIGN.len() }
    }
    /// (lowest, highest, spread evenly to the ear) of slider `i` of the open tab.
    fn range(&self, i: usize) -> (f32, f32, bool) {
        match (self.reshaping, i) {
            (false, 0 | 1) => (80.0, 3000.0, true),
            (false, 2) => (0.03, 1.2, false),
            (true, 0 | 1) => (0.0, 0.9, false),
            (true, 2) => (0.0, 3.0, false),
            (true, 4) => (0.5, 2.0, true),
            _ => (0.0, 1.0, false),
        }
    }
    fn value(&self, i: usize) -> f32 {
        let (s, h) = (&self.synth, &self.shape);
        if self.reshaping {
            [h.start, 1.0 - h.end, h.volume, h.fade, h.speed][i]
        } else {
            [s.from, s.to, s.length, s.attack, s.decay, s.shimmer, s.wobble, s.breath, s.echo, s.loudness][i]
        }
    }
    fn set_slider(&mut self, i: usize, f: f32) {
        let (lo, hi, even) = self.range(i);
        let f = f.clamp(0.0, 1.0);
        let v = if even { lo * (hi / lo).powf(f) } else { lo + (hi - lo) * f };
        if self.reshaping {
            let h = &mut self.shape;
            match i {
                0 => h.start = v.min(h.end - 0.05),
                1 => h.end = (1.0 - v).max(h.start + 0.05),
                2 => h.volume = v,
                3 => h.fade = v,
                _ => h.speed = v,
            }
        } else {
            let s = &mut self.synth;
            *[&mut s.from, &mut s.to, &mut s.length, &mut s.attack, &mut s.decay, &mut s.shimmer, &mut s.wobble, &mut s.breath, &mut s.echo, &mut s.loudness][i] = v;
        }
    }
    fn slider_at(&self, i: usize) -> f32 {
        let (lo, hi, even) = self.range(i);
        let v = self.value(i);
        (if even { (v / lo).ln() / (hi / lo).ln() } else { (v - lo) / (hi - lo) }).clamp(0.0, 1.0)
    }
    fn shown_value(&self, i: usize) -> String {
        let v = self.value(i);
        match (self.reshaping, i) {
            (false, 0 | 1) => format!("{v:.0} Hz"),
            (false, 2) => format!("{:.0} ms", v * 1000.0),
            (true, 4) => format!("{v:.2}×"),
            _ => format!("{:.0}%", v * 100.0),
        }
    }

    // ------------------------------------------------------------------------------------------------ drawing
    fn control(&mut self, c: &mut Canvas, r: Rect, hit: Hit, label: &str, on: bool) {
        c.cursor_area(r, "pointer");
        let t = self.tokens.clone();
        self.order.push(hit);
        let focused = self.order.len() - 1 == self.focus;
        self.hits.push((r, hit));
        let hov = r.contains(self.mouse.0, self.mouse.1);
        c.fill_rrect(r, 9.0, if on { t.accent } else if hov { t.control_hover } else { t.control_fill });
        if focused {
            c.stroke_rrect(r.inset(-1.5), 10.0, 2.0, t.text);
        }
        let label = c.ellipsize(label, 12.5, true, r.w - 10.0);
        let w = c.text_width(&label, 12.5, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 12.5, true, if on { t.accent_text } else { t.text });
    }
    fn draw_packs(&mut self, c: &mut Canvas, h: f32) {
        let t = self.tokens.clone();
        c.text(18.0, 34.0, "Sound packs", 15.0, true, t.text);
        let names: Vec<String> = std::iter::once(String::new()).chain(self.packs.clone()).collect();
        let room = ((h - 214.0) / 36.0).max(1.0) as usize;
        let at = names.iter().position(|n| *n == self.shown).unwrap_or(0);
        let first = (at + 1).saturating_sub(room);
        for (row, (i, n)) in names.iter().enumerate().skip(first).take(room).enumerate() {
            let r = Rect::new(12.0, 48.0 + row as f32 * 36.0, 166.0, 31.0);
            let label = format!("{}{}", if n.is_empty() { BUILT_IN } else { n }, if *n == self.choices.pack { "  ✓" } else { "" });
            self.control(c, r, Hit::Pack(i), &label, *n == self.shown);
        }
        let all = if self.playing_all.is_some() { "Stop" } else { "Play every sound" };
        self.control(c, Rect::new(12.0, h - 132.0, 166.0, 32.0), Hit::PlayAll, all, self.playing_all.is_some());
        self.control(c, Rect::new(12.0, h - 92.0, 166.0, 32.0), Hit::New, "New pack…", false);
        self.control(c, Rect::new(12.0, h - 52.0, 166.0, 32.0), Hit::Import, "Import…", false);
    }
    fn draw_sounds(&mut self, c: &mut Canvas, x: f32, w: f32) {
        let t = self.tokens.clone();
        let name = if self.shown.is_empty() { BUILT_IN.to_string() } else { self.shown.clone() };
        let name = c.ellipsize(&name, 21.0, true, w - 420.0);
        c.text(x, 38.0, &name, 21.0, true, t.text);
        let used = self.shown == self.choices.pack;
        self.control(c, Rect::new(x + w - 130.0, 16.0, 130.0, 32.0), Hit::Use, if used { "In use" } else { "Use this pack" }, !used);
        if !self.shown.is_empty() {
            self.control(c, Rect::new(x + w - 224.0, 16.0, 86.0, 32.0), Hit::Export, "Export…", false);
            self.control(c, Rect::new(x + w - 318.0, 16.0, 86.0, 32.0), Hit::Rename, "Rename…", false);
            self.control(c, Rect::new(x + w - 406.0, 16.0, 80.0, 32.0), Hit::Delete, "Delete…", false);
        }
        let list = Rect::new(x, 58.0, w, ROW * ROWS as f32 + 10.0);
        c.fill_rrect(list, 12.0, t.wash(12));
        self.scroll = self.scroll.min(ALL.len() - ROWS);
        for (row, i) in (self.scroll..self.scroll + ROWS).enumerate() {
            let (sfx, id, _) = ALL[i];
            let r = Rect::new(list.x + 5.0, list.y + 5.0 + row as f32 * ROW, list.w - 10.0, ROW - 3.0);
            if i == self.selected {
                c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], 66]);
            }
            self.hits.push((r, Hit::Select(i)));
            // the switch
            let on = !self.choices.muted.contains(id);
            let sw = Rect::new(r.x + 8.0, r.y + 6.0, 34.0, 19.0);
            self.order.push(Hit::Toggle(i));
            if self.order.len() - 1 == self.focus {
                c.stroke_rrect(sw.inset(-2.0), 12.0, 1.5, t.text);
            }
            self.hits.push((sw, Hit::Toggle(i)));
            c.fill_rrect(sw, 9.5, if on { [60, 190, 112, 255] } else { t.wash(60) });
            c.fill_circle(if on { sw.right() - 9.5 } else { sw.x + 9.5 }, sw.y + 9.5, 7.5, [255, 255, 255, 255]);
            c.text(r.x + 56.0, r.y + 20.0, &title(id), 13.5, i == self.selected, if on { t.text } else { t.text_dim });
            let yours = soundpack::replaces(&self.config, &self.shown, sfx);
            c.text(r.right() - 150.0, r.y + 20.0, if yours { "Yours" } else { "Built in" }, 12.0, yours, if yours && i != self.selected { t.accent } else if yours { t.text } else { t.text_dim });
            self.control(c, Rect::new(r.right() - 66.0, r.y + 3.0, 58.0, 25.0), Hit::Play(i), "Play", false);
        }
        // a thin scroll mark
        let track = list.h - 16.0;
        let thumb = track * ROWS as f32 / ALL.len() as f32;
        c.fill_rrect(Rect::new(list.right() + 4.0, list.y + 8.0 + (track - thumb) * self.scroll as f32 / (ALL.len() - ROWS) as f32, 3.0, thumb), 1.5, t.wash(90));
    }
    /// The shape of a sound: its loudest moments from start to end.
    fn draw_wave(&self, c: &mut Canvas, r: Rect, clip: Option<&Clip>) {
        let t = &self.tokens;
        c.fill_rrect(r, 10.0, t.wash(14));
        let Some(clip) = clip else {
            c.text(r.x + 14.0, r.y + r.h / 2.0 + 4.0, "This sound cannot be drawn", 12.0, false, t.text_dim);
            return;
        };
        let words = format!("{:.0} ms", clip.seconds() * 1000.0);
        let ww = c.text_width(&words, 11.0, false);
        let room = r.w - ww - 34.0;
        let n = (room / 4.0).max(1.0) as usize;
        for (i, p) in clip.peaks(n).into_iter().enumerate() {
            let h = (p.sqrt() * (r.h - 10.0)).max(1.5);
            c.fill_rrect(Rect::new(r.x + 10.0 + i as f32 * 4.0, r.y + (r.h - h) / 2.0, 2.4, h), 1.2, t.accent);
        }
        c.text(r.right() - ww - 12.0, r.y + r.h / 2.0 + 4.0, &words, 11.0, false, t.text_dim);
    }
    fn draw_designer(&mut self, c: &mut Canvas, x: f32, w: f32) {
        let t = self.tokens.clone();
        let y = 58.0 + ROW * ROWS as f32 + 22.0;
        let head = c.ellipsize(&format!("“{}”", title(ALL[self.selected].1)), 15.0, true, w - 260.0);
        c.text(x, y + 20.0, &head, 15.0, true, t.text);
        self.control(c, Rect::new(x + w - 244.0, y + 5.0, 118.0, 26.0), Hit::Tab(false), "Design a new one", !self.reshaping);
        self.control(c, Rect::new(x + w - 120.0, y + 5.0, 120.0, 26.0), Hit::Tab(true), "Reshape this one", self.reshaping);
        let mut sy = y + 40.0;
        if self.reshaping {
            c.text(x, sy + 18.0, "Cut, turn round, speed up or change the volume of the sound as it is now.", 12.0, false, t.text_dim);
            self.control(c, Rect::new(x + w - 120.0, sy, 120.0, 28.0), Hit::Reverse, "Backwards", self.shape.reverse);
            sy += 66.0;
        } else {
            let bw = (w - 5.0 * 6.0) / 6.0;
            for (i, (_, name)) in WAVES.iter().enumerate() {
                let on = self.synth.wave == WAVES[i].0;
                self.control(c, Rect::new(x + i as f32 * (bw + 6.0), sy, bw, 28.0), Hit::Wave(i), name, on);
            }
            for (i, name) in PRESETS.iter().enumerate() {
                self.control(c, Rect::new(x + i as f32 * (bw + 6.0), sy + 34.0, bw, 26.0), Hit::Preset(i), name, false);
            }
            self.control(c, Rect::new(x + 5.0 * (bw + 6.0), sy + 34.0, bw, 26.0), Hit::Surprise, "Surprise me", false);
            sy += 66.0;
        }
        let half = (w - 24.0) / 2.0;
        let n = self.count();
        for i in 0..n {
            let (sx, ry) = (x + (i % 2) as f32 * (half + 24.0), sy + (i / 2) as f32 * 40.0);
            let label = if self.reshaping { RESHAPE[i] } else { DESIGN[i] };
            c.text(sx, ry + 12.0, label, 12.0, false, t.text_dim);
            let value = self.shown_value(i);
            let vw = c.text_width(&value, 12.0, true);
            c.text(sx + half - vw, ry + 12.0, &value, 12.0, true, t.text);
            let track = Rect::new(sx + 4.0, ry + 22.0, half - 8.0, 6.0);
            let amp = self.waves.wave_of(i as u32 + if self.reshaping { 100 } else { 0 }, self.dragging == Some(i));
            glass_ui::ui::draw_slider(c, &t, track, self.slider_at(i), amp);
            self.order.push(Hit::Slider(i));
            if self.order.len() - 1 == self.focus {
                c.stroke_rrect(Rect::new(sx - 4.0, ry + 13.0, half + 8.0, 24.0), 12.0, 1.5, t.text);
            }
            self.sliders[i] = track;
            self.hits.push((Rect::new(sx - 4.0, ry + 14.0, half + 8.0, 22.0), Hit::Slider(i)));
        }
        let wy = sy + 5.0 * 40.0 + 6.0;
        let clip = self.result().and_then(|b| Clip::read(&b).ok());
        self.draw_wave(c, Rect::new(x, wy, w, 46.0), clip.as_ref());
        let by = wy + 56.0;
        let apply = if self.reshaping { "Keep the changes" } else { "Use this design" };
        let mut bx = x;
        let can_undo = !self.undo.is_empty();
        let row: [(Hit, &str, f32, bool); 6] = [(Hit::Hear, "Hear it", 80.0, false), (Hit::Apply, apply, 138.0, true), (Hit::FromFile, "From a file…", 108.0, false), (Hit::Original, "Hear built in", 104.0, false), (Hit::Undo, "Undo", 70.0, false), (Hit::Reset, "Back to built in", 118.0, false)];
        for (hit, label, bw, primary) in row {
            if hit != Hit::Undo || can_undo {
                self.control(c, Rect::new(bx, by, bw, 32.0), hit, label, primary);
            }
            bx += bw + 8.0;
        }
    }
    fn draw_ask(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let Some(a) = self.asking.as_ref().map(|a| a.0) else { return };
        let t = self.tokens.clone();
        // only the box can be used while it is open
        self.hits.clear();
        self.order.clear();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, [0, 0, 0, 140]);
        let r = Rect::new((w - 520.0) / 2.0, (h - 200.0) / 2.0, 520.0, 200.0);
        c.fill_rrect(r, 18.0, t.opaque_surface);
        c.stroke_rrect(r.inset(0.5), 18.0, 1.0, t.wash(60));
        let (head, about, go) = a.words();
        c.text(r.x + 24.0, r.y + 36.0, head, 18.0, true, t.text);
        let about = c.ellipsize(about, 12.0, false, r.w - 48.0);
        c.text(r.x + 24.0, r.y + 60.0, &about, 12.0, false, t.text_dim);
        if a != Ask::Delete {
            let f = Rect::new(r.x + 24.0, r.y + 76.0, r.w - 48.0, 36.0);
            if let Some((_, field)) = self.asking.as_mut() {
                field.draw(c, &t, f, "", true);
            }
            self.hits.push((f, Hit::Field));
        }
        if a.wants_a_file() {
            self.control(c, Rect::new(r.x + 24.0, r.bottom() - 56.0, 110.0, 34.0), Hit::Browse, "Browse…", false);
        }
        // Cancel comes first for the keyboard, so that nothing is deleted by an Enter too many
        self.control(c, Rect::new(r.right() - 24.0 - 232.0, r.bottom() - 56.0, 104.0, 34.0), Hit::Cancel, "Cancel", false);
        self.control(c, Rect::new(r.right() - 24.0 - 120.0, r.bottom() - 56.0, 120.0, 34.0), Hit::Ok, go, true);
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-sound-studio"
    }
    fn title(&self) -> String {
        "Sound Studio".into()
    }
    fn initial_size(&self) -> (f32, f32) {
        SIZE
    }
    fn theme(&mut self, settings: &Settings) {
        self.tokens = Tokens::from_settings(settings);
        self.waves.waves = settings.slider_waves && !settings.reduced_motion;
    }
    fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        c.clear();
        let (w, h) = c.logical_size();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, if t.opaque || t.high_contrast { t.opaque_surface } else { [0, 0, 0, 0] });
        self.zoom = (w / SIZE.0).min(h / SIZE.1).min(1.0).max(0.3);
        let base = c.scale();
        c.set_scale(base * self.zoom);
        let (w, h) = c.logical_size();
        self.hits.clear();
        self.order.clear();
        let mouse = self.mouse;
        self.mouse = (mouse.0 / self.zoom, mouse.1 / self.zoom);
        self.draw_packs(c, h);
        c.fill_rrect(Rect::new(190.0, 16.0, 1.0, h - 32.0), 0.0, t.wash(30));
        let x = 210.0;
        let cw = (w - x - 22.0).min(760.0);
        self.draw_sounds(c, x, cw);
        self.draw_designer(c, x, cw);
        if !self.message.is_empty() {
            let m = c.ellipsize(&self.message, 12.5, true, cw);
            c.text(x, h - 10.0, &m, 12.5, true, if self.bad { t.danger } else { t.text });
        }
        self.draw_ask(c, w, h);
        self.mouse = mouse;
        c.set_scale(base);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if let Some(i) = self.dragging {
            let r = self.sliders[i];
            self.set_slider(i, (x / self.zoom - r.x) / r.w.max(1.0));
        }
        if self.selecting {
            if let Some((_, f)) = self.asking.as_mut() {
                f.point(x / self.zoom, y / self.zoom, true);
            }
        }
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        if button != Button::Left {
            return;
        }
        let (x, y) = (x / self.zoom, y / self.zoom);
        if let Some(h) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1) {
            if let Some(p) = self.order.iter().position(|o| *o == h) {
                self.focus = p;
            }
            match h {
                Hit::Slider(i) => {
                    if self.asking.is_none() {
                        self.dragging = Some(i);
                        let r = self.sliders[i];
                        self.set_slider(i, (x - r.x) / r.w.max(1.0));
                    }
                }
                Hit::Field => {
                    if let Some((_, f)) = self.asking.as_mut() {
                        f.point(x, y, mods.shift);
                        self.selecting = true;
                    }
                }
                _ => self.activate(h),
            }
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {
        self.selecting = false;
        // hearing it when the slider is let go
        if self.dragging.take().is_some() {
            self.hear_result();
        }
    }
    fn wheel(&mut self, lines: f32, _sideways: f32, _mods: Mods) {
        let step = lines.abs().ceil() as usize;
        self.scroll = if lines > 0.0 { (self.scroll + step).min(ALL.len() - ROWS) } else { self.scroll.saturating_sub(step) };
    }
    fn key(&mut self, key: Key, mods: Mods) {
        let at = self.order.get(self.focus).copied();
        if let Some(a) = self.asking.as_ref().map(|a| a.0) {
            match key {
                Key::Escape => self.asking = None,
                Key::Enter => match at {
                    Some(h) => self.activate(h),
                    // deleting takes choosing its button
                    None if a == Ask::Delete => self.asking = None,
                    None => self.confirm(),
                },
                Key::Tab => self.focus = if self.focus >= self.order.len() { 0 } else { (self.focus + 1) % self.order.len() },
                // everything else edits the text: arrows, Home and End, selecting, words, copy and paste
                _ => {
                    if let Some((_, f)) = self.asking.as_mut().filter(|_| a != Ask::Delete) {
                        match f.key(key, mods) {
                            Outcome::Copy(text, _) => self.requests.push(Request::Copy(text)),
                            Outcome::Paste => self.requests.push(Request::Paste),
                            _ => {}
                        }
                    }
                }
            }
            return;
        }
        let n = self.order.len().max(1);
        match key {
            Key::Tab => self.focus = if mods.shift { (self.focus + n - 1) % n } else { (self.focus + 1) % n },
            Key::Up | Key::Down => {
                let to = if key == Key::Up { self.selected.saturating_sub(1) } else { (self.selected + 1).min(ALL.len() - 1) };
                self.select(to);
            }
            Key::Left | Key::Right => {
                if let Some(Hit::Slider(i)) = at {
                    let f = self.slider_at(i) + if key == Key::Right { 0.04 } else { -0.04 };
                    self.set_slider(i, f);
                    self.hear_result();
                }
            }
            Key::Enter => {
                if let Some(h) = at {
                    self.activate(h);
                }
            }
            Key::Char('z') if mods.ctrl => self.undo(),
            Key::Char(' ') => self.activate(match at {
                Some(h) if !matches!(h, Hit::Slider(_)) => h,
                _ => Hit::Play(self.selected),
            }),
            _ => {}
        }
    }
    fn paste(&mut self, text: Option<String>) {
        if let (Some((_, field)), Some(t)) = (self.asking.as_mut(), text) {
            let t: String = t.chars().filter(|c| !c.is_control() || *c == '\n').take(400).collect();
            field.paste(&t);
        }
    }
    /// A pack dropped on the window is imported; a sound file goes to the chosen sound.
    fn dropped(&mut self, paths: Vec<PathBuf>) {
        let Some(p) = paths.first() else { return };
        self.asking = None;
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("nacresounds")) {
            self.import(p);
        } else if self.shown.is_empty() {
            self.say(Err("Make a pack of your own first, then drop the sound again".into()));
        } else {
            self.use_file(Ask::File, p);
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let mut redraw = self.browsed();
        if let Some((i, due)) = self.playing_all {
            if Instant::now() >= due {
                if i >= ALL.len() {
                    self.playing_all = None;
                } else {
                    self.select(i);
                    self.hear(sound::file_in(&self.shown, ALL[i].0));
                    let long = self.current().map_or(0.3, Clip::seconds).min(2.5);
                    self.playing_all = Some((i + 1, Instant::now() + Duration::from_secs_f32(long + 0.35)));
                }
                redraw = true;
            }
        }
        if self.waves.waving() || self.dragging.is_some() {
            return (true, Duration::from_millis(16));
        }
        let wait = if self.browsing.is_some() || self.playing_all.is_some() { 80 } else { 900 };
        (redraw, Duration::from_millis(wait))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn press(a: &mut App, c: &mut Canvas, h: Hit) {
        a.render(c);
        let r = a.hits.iter().find(|(_, x)| *x == h).unwrap_or_else(|| panic!("{h:?} not shown")).0;
        a.press(Button::Left, (r.x + r.w / 2.0) * a.zoom, (r.y + r.h / 2.0) * a.zoom, Mods::default());
        a.release(Button::Left, 0.0, 0.0);
        a.render(c);
    }
    fn typed(a: &mut App, text: &str) {
        for ch in text.chars() {
            a.key(Key::Char(ch), Mods::default());
        }
    }
    fn shot(c: &Canvas, name: &str) {
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            c.save_png(&Path::new(&dir).join(format!("studio-{name}.png"))).unwrap();
        }
    }
    /// A stand-in for Files: it "chooses" whatever the file beside it says.
    fn stand_in(base: &Path) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let (program, choice) = (base.join("picker"), base.join("choice"));
        std::fs::write(&program, format!("#!/bin/sh\necho \"$@\" > {0}.args\nwhile [ ! -e {0} ]; do sleep 0.01; done\nif [ -s {0} ]; then cat {0}; rm {0}; else rm {0}; exit 1; fi\n", choice.display())).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        (program, choice)
    }
    fn choose(a: &mut App, choice: &Path, what: Option<&Path>) {
        std::fs::write(choice, what.map_or(String::new(), |p| format!("{{\"uris\":[\"{}\"],\"filter\":0}}\n", glass_ui::mime::uri_of(p)))).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while a.browsing.is_some() && Instant::now() < end {
            a.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(a.browsing.is_none());
    }

    #[test]
    fn a_pack_is_made_designed_used_exported_and_brought_back() {
        let base = std::env::temp_dir().join(format!("nacre-studio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // SAFETY: the only test of this program that reads the folders
        unsafe {
            std::env::set_var("GLASS_CONFIG_DIR", base.join("config"));
            std::env::set_var("GLASS_CACHE_DIR", base.join("cache"));
        }
        let config = base.join("config");
        let mut a = App::new(config.clone());
        let (program, choice) = stand_in(&base);
        a.picker = program;
        let mut c = Canvas::new(940, 752);
        a.theme(&Settings { theme: 1, ..Default::default() });
        a.render(&mut c);
        shot(&c, "1-built-in");
        // a switched-off sound is remembered; built-in sounds cannot be replaced
        press(&mut a, &mut c, Hit::Toggle(0));
        assert!(Choices::load(&config).muted.contains("tap"));
        press(&mut a, &mut c, Hit::Apply);
        assert!(a.bad && a.message.contains("New pack"));
        press(&mut a, &mut c, Hit::New);
        typed(&mut a, "Chmes");
        // the arrow keys move the cursor in the box
        for _ in 0..3 {
            a.key(Key::Left, Mods::default());
        }
        typed(&mut a, "i");
        a.key(Key::End, Mods::default());
        a.key(Key::Home, Mods::default());
        a.key(Key::Right, Mods::default());
        a.key(Key::Delete, Mods::default());
        typed(&mut a, "h");
        assert_eq!(a.asking.as_ref().unwrap().1.text(), "Chimes");
        a.render(&mut c);
        shot(&c, "2-new");
        a.key(Key::Enter, Mods::default());
        assert!(a.shown == "Chimes" && !a.bad, "{}", a.message);
        press(&mut a, &mut c, Hit::Select(3));
        press(&mut a, &mut c, Hit::Wave(1));
        assert!(a.heard.is_some());
        // a slider follows the pointer
        a.render(&mut c);
        let track = a.sliders[0];
        a.press(Button::Left, (track.x + track.w * 0.9) * a.zoom, (track.y + 3.0) * a.zoom, Mods::default());
        a.release(Button::Left, 0.0, 0.0);
        assert!(a.synth.from > 1800.0, "{}", a.synth.from);
        press(&mut a, &mut c, Hit::Apply);
        assert!(soundpack::replaces(&config, "Chimes", ALL[3].0), "{}", a.message);
        let designed = std::fs::read(soundpack::dir(&config, "Chimes").join(format!("{}.wav", ALL[3].1))).unwrap();
        // the design comes back with the sound
        let kept = a.synth;
        press(&mut a, &mut c, Hit::Preset(2));
        press(&mut a, &mut c, Hit::Select(4));
        press(&mut a, &mut c, Hit::Select(3));
        assert_eq!(a.synth, kept);
        press(&mut a, &mut c, Hit::Surprise);
        assert_ne!(a.synth, kept);
        shot(&c, "3-designed");
        // reshaped, then undone
        press(&mut a, &mut c, Hit::Tab(true));
        let track = a.sliders[4];
        a.press(Button::Left, (track.right() + 20.0).min(track.right()) * a.zoom - 1.0, (track.y + 3.0) * a.zoom, Mods::default());
        a.release(Button::Left, 0.0, 0.0);
        press(&mut a, &mut c, Hit::Reverse);
        assert!(a.shape.speed > 1.8 && a.shape.reverse, "{:?}", a.shape);
        shot(&c, "4-reshape");
        press(&mut a, &mut c, Hit::Apply);
        let file = soundpack::dir(&config, "Chimes").join(format!("{}.wav", ALL[3].1));
        let reshaped = std::fs::read(&file).unwrap();
        assert!(!a.bad && reshaped.len() < designed.len() && a.shape == Shape::default(), "{}", a.message);
        press(&mut a, &mut c, Hit::Undo);
        assert_eq!(std::fs::read(&file).unwrap(), designed, "{}", a.message);
        assert_eq!(soundpack::designs(&config, "Chimes")[ALL[3].1], kept);
        press(&mut a, &mut c, Hit::Tab(false));
        press(&mut a, &mut c, Hit::Use);
        assert_eq!(Choices::load(&config).pack, "Chimes");
        assert_eq!(sound::file(ALL[3].0), Some(file));
        // renamed; the pack in use follows
        press(&mut a, &mut c, Hit::Rename);
        a.key(Key::Char('a'), Mods { ctrl: true, ..Default::default() });
        typed(&mut a, "Bells");
        a.key(Key::Enter, Mods::default());
        assert!(a.shown == "Bells" && Choices::load(&config).pack == "Bells", "{}", a.message);
        // a file of one's own, dropped on the window, and one chosen in Files
        let own = base.join("own.wav");
        std::fs::write(&own, Synth::default().render()).unwrap();
        press(&mut a, &mut c, Hit::Select(5));
        a.dropped(vec![own.clone()]);
        assert!(soundpack::replaces(&config, "Bells", ALL[5].0), "{}", a.message);
        press(&mut a, &mut c, Hit::Select(6));
        press(&mut a, &mut c, Hit::FromFile);
        // looking elsewhere meanwhile does not move the answer to another sound
        press(&mut a, &mut c, Hit::Select(1));
        choose(&mut a, &choice, Some(&own));
        assert!(a.selected == 6 && soundpack::replaces(&config, "Bells", ALL[6].0) && !soundpack::replaces(&config, "Bells", ALL[1].0), "{}", a.message);
        let args = std::fs::read_to_string(base.join("choice.args")).unwrap();
        assert!(args.contains("--pick open") && args.contains("*.wav"), "{args}");
        // cancelled: nothing happens
        press(&mut a, &mut c, Hit::Select(2));
        press(&mut a, &mut c, Hit::FromFile);
        choose(&mut a, &choice, None);
        assert!(!soundpack::replaces(&config, "Bells", ALL[2].0) && a.asking.is_none());
        // out to a file and back in
        let out = base.join("out.nacresounds");
        press(&mut a, &mut c, Hit::Export);
        choose(&mut a, &choice, Some(&base.join("out")));
        assert!(out.is_file(), "{}", a.message);
        press(&mut a, &mut c, Hit::Delete);
        a.key(Key::Enter, Mods::default());
        assert!(soundpack::list(&config) == ["Bells"] && a.asking.is_none(), "Enter alone does not delete");
        press(&mut a, &mut c, Hit::Delete);
        press(&mut a, &mut c, Hit::Ok);
        assert!(soundpack::list(&config).is_empty() && a.shown.is_empty() && Choices::load(&config).pack.is_empty());
        press(&mut a, &mut c, Hit::Import);
        choose(&mut a, &choice, Some(&out));
        // the file remembers the name the pack had
        assert_eq!(a.shown, "Bells", "{}", a.message);
        a.render(&mut c);
        shot(&c, "5-imported");
        // without Files, the location is typed (and can be pasted into)
        a.picker = base.join("missing");
        press(&mut a, &mut c, Hit::Import);
        assert!(a.asking.as_ref().is_some_and(|x| x.0 == Ask::Import) && a.bad);
        a.paste(Some(out.display().to_string()));
        a.render(&mut c);
        shot(&c, "6-typed");
        press(&mut a, &mut c, Hit::Ok);
        assert_eq!(a.shown, "Bells 2", "{}", a.message);
        // scrolling reaches the last sound; every sound can be played in turn
        a.wheel(100.0, 0.0, Mods::default());
        press(&mut a, &mut c, Hit::Play(ALL.len() - 1));
        press(&mut a, &mut c, Hit::PlayAll);
        a.tick();
        assert!(a.playing_all.is_some_and(|p| p.0 == 1) && a.selected == 0);
        press(&mut a, &mut c, Hit::PlayAll);
        assert!(a.playing_all.is_none());
        // everything stays inside smaller windows, and nothing lies on anything else
        for (w, h) in [(600u32, 460u32), (940, 752), (1500, 950)] {
            for reshaping in [false, true] {
                a.reshaping = reshaping;
                let mut c = Canvas::new(w, h);
                c.start_audit();
                a.render(&mut c);
                assert!(c.text_faults().is_empty(), "{w}x{h} {:?}", c.text_faults());
                for (r, hit) in &a.hits {
                    assert!(r.x >= -0.5 && r.right() * a.zoom <= w as f32 + 0.5 && r.bottom() * a.zoom <= h as f32 + 0.5, "{w}x{h} {hit:?} {r:?}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(base);
    }
}
