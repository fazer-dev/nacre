//! The window: packs on the left, every sound with its switch on the right, and a small designer for the chosen one.
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods};
use glass_ui::sound::{self, ALL, Sfx};
use glass_ui::soundpack::{self, BUILT_IN, Choices, Synth, WAVES};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What a box asking for text is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    NewPack,
    Import,
    Export,
    File,
    Delete,
}
impl Ask {
    fn words(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Ask::NewPack => ("New pack", "It starts as a copy of the pack you are looking at.", "Create"),
            Ask::Import => ("Import a pack", "The file's location, for example ~/Downloads/chimes.nacresounds", "Import"),
            Ask::Export => ("Export this pack", "Where to write it. An existing file is never replaced.", "Export"),
            Ask::File => ("Use a sound file", "Its location. WAV is used as it is; other formats are converted (first 5 seconds).", "Use it"),
            Ask::Delete => ("Delete this pack?", "Its sounds are removed from this computer.", "Delete"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Pack(usize),
    New,
    Import,
    Export,
    Delete,
    Use,
    Toggle(usize),
    Play(usize),
    Select(usize),
    Wave(usize),
    Slider(usize),
    Hear,
    Apply,
    FromFile,
    Reset,
    Ok,
    Cancel,
}

const SLIDERS: [(&str, f32, f32); 6] = [("Pitch at the start", 80.0, 3000.0), ("Pitch at the end", 80.0, 3000.0), ("Length", 0.03, 1.2), ("Fade", 0.0, 1.0), ("Shimmer", 0.0, 1.0), ("Loudness", 0.0, 1.0)];
const ROWS: usize = 8;
const ROW: f32 = 34.0;

pub struct App {
    config: PathBuf,
    pub choices: Choices,
    pub packs: Vec<String>,
    /// The pack being looked at (empty: built in).
    pub shown: String,
    pub selected: usize,
    pub synth: Synth,
    pub scroll: usize,
    pub asking: Option<(Ask, String)>,
    pub message: String,
    pub bad: bool,
    dragging: Option<usize>,
    pub focus: usize,
    pub hits: Vec<(Rect, Hit)>,
    order: Vec<Hit>,
    sliders: [Rect; 6],
    mouse: (f32, f32),
    zoom: f32,
    tokens: Tokens,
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
        App { config, choices, packs, shown, selected: 0, synth: Synth::default(), scroll: 0, asking: None, message: String::new(), bad: false, dragging: None, focus: 0, hits: vec![], order: vec![], sliders: [Rect::new(0.0, 0.0, 0.0, 0.0); 6], mouse: (-1.0, -1.0), zoom: 1.0, tokens: Tokens::from_settings(&Settings::default()), heard: None }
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
    fn hear_design(&mut self) {
        let at = glass_ui::settings::cache_dir().join("sound-studio-preview.wav");
        let wrote = at.parent().map(std::fs::create_dir_all).is_some_and(|r| r.is_ok()) && std::fs::write(&at, self.synth.render()).is_ok();
        self.hear(wrote.then_some(at));
    }
    fn ask(&mut self, a: Ask) {
        let text = match a {
            Ask::Export => format!("~/{}.nacresounds", self.shown),
            _ => String::new(),
        };
        self.asking = Some((a, text));
        self.focus = 0;
        self.message.clear();
    }
    fn confirm(&mut self) {
        let Some((a, text)) = self.asking.take() else { return };
        match a {
            Ask::NewPack => {
                let name = text.trim().to_string();
                let r = soundpack::create(&self.config, &name, &self.shown);
                if r.is_ok() {
                    self.shown = name.clone();
                }
                self.say(r.map(|_| format!("“{name}” is ready: choose a sound and change it.")));
            }
            Ask::Import => self.import(&expand(&text)),
            Ask::Export => {
                let to = expand(&text);
                let r = soundpack::export(&self.config, &self.shown, &to);
                self.say(r.map(|n| format!("Wrote {n} sound{} to {}", if n == 1 { "" } else { "s" }, to.display())));
            }
            Ask::File => {
                let (sfx, pack) = (self.sound(), self.shown.clone());
                let r = soundpack::replace_from(&self.config, &pack, sfx, &expand(&text));
                if r.is_ok() {
                    self.hear(sound::file_in(&pack, sfx));
                }
                self.say(r.map(|_| format!("{} now uses your file.", title(sfx.name()))));
            }
            Ask::Delete => {
                let name = self.shown.clone();
                let r = soundpack::delete(&self.config, &name);
                self.choices = Choices::load(&self.config);
                self.say(r.map(|_| format!("“{name}” was deleted.")));
            }
        }
        sound::forget_choices();
    }
    pub fn activate(&mut self, h: Hit) {
        if self.asking.is_some() && !matches!(h, Hit::Ok | Hit::Cancel) {
            return;
        }
        let own = !self.shown.is_empty();
        match h {
            Hit::Pack(i) => {
                self.shown = if i == 0 { String::new() } else { self.packs.get(i - 1).cloned().unwrap_or_default() };
                self.message.clear();
            }
            Hit::New => self.ask(Ask::NewPack),
            Hit::Import => self.ask(Ask::Import),
            Hit::Export if own => self.ask(Ask::Export),
            Hit::Delete if own => self.ask(Ask::Delete),
            Hit::FromFile if own => self.ask(Ask::File),
            Hit::Export | Hit::Delete | Hit::FromFile | Hit::Apply | Hit::Reset if !own => self.say(Err("The built-in sounds stay as they are: make a pack of your own first (New pack)".into())),
            Hit::Use => {
                self.choices.pack = self.shown.clone();
                self.keep_choices();
                let name = if self.shown.is_empty() { BUILT_IN.to_string() } else { self.shown.clone() };
                self.say(Ok(format!("“{name}” is now the sound pack.")));
            }
            Hit::Toggle(i) => {
                let name = ALL[i].1.to_string();
                if !self.choices.muted.remove(&name) {
                    self.choices.muted.insert(name);
                }
                self.keep_choices();
            }
            Hit::Play(i) => {
                self.selected = i;
                self.hear(sound::file_in(&self.shown, ALL[i].0));
            }
            Hit::Select(i) => self.selected = i,
            Hit::Wave(i) => {
                self.synth.wave = WAVES[i].0;
                self.hear_design();
            }
            Hit::Slider(_) => {}
            Hit::Hear => self.hear_design(),
            Hit::Apply => {
                let (sfx, pack) = (self.sound(), self.shown.clone());
                let r = soundpack::replace(&self.config, &pack, sfx, &self.synth.render());
                if r.is_ok() {
                    self.hear(sound::file_in(&pack, sfx));
                }
                self.say(r.map(|_| format!("{} now uses your design.", title(sfx.name()))));
                sound::forget_choices();
            }
            Hit::Reset => {
                let (sfx, pack) = (self.sound(), self.shown.clone());
                let r = soundpack::reset(&self.config, &pack, sfx);
                self.say(r.map(|_| format!("{} is back to the built-in sound.", title(sfx.name()))));
            }
            Hit::Ok => self.confirm(),
            Hit::Cancel => self.asking = None,
            _ => {}
        }
    }
    fn value(&mut self, i: usize) -> &mut f32 {
        match i {
            0 => &mut self.synth.from,
            1 => &mut self.synth.to,
            2 => &mut self.synth.length,
            3 => &mut self.synth.decay,
            4 => &mut self.synth.shimmer,
            _ => &mut self.synth.loudness,
        }
    }
    /// Pitches are spread evenly to the ear along their sliders.
    fn set_slider(&mut self, i: usize, f: f32) {
        let (_, lo, hi) = SLIDERS[i];
        let f = f.clamp(0.0, 1.0);
        *self.value(i) = if i < 2 { lo * (hi / lo).powf(f) } else { lo + (hi - lo) * f };
    }
    fn slider_at(&mut self, i: usize) -> f32 {
        let (_, lo, hi) = SLIDERS[i];
        let v = *self.value(i);
        (if i < 2 { (v / lo).ln() / (hi / lo).ln() } else { (v - lo) / (hi - lo) }).clamp(0.0, 1.0)
    }

    // ------------------------------------------------------------------------------------------------ drawing
    fn control(&mut self, c: &mut Canvas, r: Rect, hit: Hit, label: &str, on: bool) {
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
        let room = ((h - 170.0) / 36.0).max(1.0) as usize;
        let at = names.iter().position(|n| *n == self.shown).unwrap_or(0);
        let first = (at + 1).saturating_sub(room);
        for (row, (i, n)) in names.iter().enumerate().skip(first).take(room).enumerate() {
            let r = Rect::new(12.0, 48.0 + row as f32 * 36.0, 166.0, 31.0);
            let label = format!("{}{}", if n.is_empty() { BUILT_IN } else { n }, if *n == self.choices.pack { "  ✓" } else { "" });
            self.control(c, r, Hit::Pack(i), &label, *n == self.shown);
        }
        self.control(c, Rect::new(12.0, h - 92.0, 166.0, 32.0), Hit::New, "New pack…", false);
        self.control(c, Rect::new(12.0, h - 52.0, 166.0, 32.0), Hit::Import, "Import…", false);
    }
    fn draw_sounds(&mut self, c: &mut Canvas, x: f32, w: f32) {
        let t = self.tokens.clone();
        let name = if self.shown.is_empty() { BUILT_IN.to_string() } else { self.shown.clone() };
        let name = c.ellipsize(&name, 21.0, true, w - 330.0);
        c.text(x, 38.0, &name, 21.0, true, t.text);
        let used = self.shown == self.choices.pack;
        self.control(c, Rect::new(x + w - 130.0, 16.0, 130.0, 32.0), Hit::Use, if used { "In use" } else { "Use this pack" }, !used);
        if !self.shown.is_empty() {
            self.control(c, Rect::new(x + w - 224.0, 16.0, 86.0, 32.0), Hit::Export, "Export…", false);
            self.control(c, Rect::new(x + w - 314.0, 16.0, 82.0, 32.0), Hit::Delete, "Delete…", false);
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
    fn draw_designer(&mut self, c: &mut Canvas, x: f32, w: f32) {
        let t = self.tokens.clone();
        let y = 58.0 + ROW * ROWS as f32 + 24.0;
        let head = format!("Design a sound for “{}”", title(ALL[self.selected].1));
        c.text(x, y + 14.0, &head, 15.0, true, t.text);
        for (i, (_, name)) in WAVES.iter().enumerate() {
            let on = self.synth.wave == WAVES[i].0;
            self.control(c, Rect::new(x + i as f32 * 80.0, y + 26.0, 74.0, 28.0), Hit::Wave(i), name, on);
        }
        let half = (w - 24.0) / 2.0;
        for (i, (label, _, _)) in SLIDERS.iter().enumerate() {
            let (sx, sy) = (x + (i % 2) as f32 * (half + 24.0), y + 66.0 + (i / 2) as f32 * 44.0);
            let v = *self.value(i);
            let value = match i {
                0 | 1 => format!("{v:.0} Hz"),
                2 => format!("{:.0} ms", v * 1000.0),
                _ => format!("{:.0}%", v * 100.0),
            };
            c.text(sx, sy + 12.0, label, 12.0, false, t.text_dim);
            let vw = c.text_width(&value, 12.0, true);
            c.text(sx + half - vw, sy + 12.0, &value, 12.0, true, t.text);
            let track = Rect::new(sx, sy + 22.0, half, 6.0);
            let f = self.slider_at(i);
            c.fill_rrect(track, 3.0, t.wash(50));
            c.fill_rrect(Rect::new(track.x, track.y, track.w * f, track.h), 3.0, t.accent);
            c.fill_circle(track.x + track.w * f, track.y + 3.0, 8.0, [255, 255, 255, 255]);
            self.order.push(Hit::Slider(i));
            if self.order.len() - 1 == self.focus {
                c.stroke_rrect(Rect::new(sx - 4.0, sy + 13.0, half + 8.0, 24.0), 12.0, 1.5, t.text);
            }
            self.sliders[i] = track;
            self.hits.push((Rect::new(sx - 4.0, sy + 14.0, half + 8.0, 22.0), Hit::Slider(i)));
        }
        let by = y + 204.0;
        self.control(c, Rect::new(x, by, 90.0, 32.0), Hit::Hear, "Hear it", false);
        self.control(c, Rect::new(x + 98.0, by, 150.0, 32.0), Hit::Apply, "Use this design", true);
        self.control(c, Rect::new(x + 256.0, by, 110.0, 32.0), Hit::FromFile, "From a file…", false);
        self.control(c, Rect::new(x + 374.0, by, 120.0, 32.0), Hit::Reset, "Back to built in", false);
    }
    fn draw_ask(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let Some((a, text)) = self.asking.clone() else { return };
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
            c.fill_rrect(f, 10.0, t.wash(20));
            c.stroke_rrect(f.inset(0.5), 10.0, 2.0, t.accent);
            let mut start = 0;
            while c.text_width(&text[start..], 13.5, false) > f.w - 28.0 {
                start += text[start..].chars().next().map_or(1, char::len_utf8);
            }
            let tw = c.text(f.x + 12.0, f.y + 23.0, &text[start..], 13.5, false, t.text);
            c.fill_rrect(Rect::new(f.x + 13.0 + tw, f.y + 8.0, 2.0, 20.0), 1.0, t.accent);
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
        (860.0, 640.0)
    }
    fn theme(&mut self, settings: &Settings) {
        self.tokens = Tokens::from_settings(settings);
    }
    fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        c.clear();
        let (w, h) = c.logical_size();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, if t.opaque || t.high_contrast { t.opaque_surface } else { [0, 0, 0, 0] });
        // designed for 860 x 640: scaled down when the window is smaller
        self.zoom = (w / 860.0).min(h / 640.0).min(1.0).max(0.3);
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
        let cw = (w - x - 22.0).min(700.0);
        self.draw_sounds(c, x, cw);
        self.draw_designer(c, x, cw);
        if !self.message.is_empty() {
            let m = c.ellipsize(&self.message, 12.5, true, cw);
            c.text(x, h - 14.0, &m, 12.5, true, if self.bad { t.danger } else { t.text });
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
    }
    fn press(&mut self, button: Button, x: f32, y: f32, _mods: Mods) {
        if button != Button::Left {
            return;
        }
        let (x, y) = (x / self.zoom, y / self.zoom);
        if let Some(h) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1) {
            if let Some(p) = self.order.iter().position(|o| *o == h) {
                self.focus = p;
            }
            if let Hit::Slider(i) = h {
                if self.asking.is_none() {
                    self.dragging = Some(i);
                    let r = self.sliders[i];
                    self.set_slider(i, (x - r.x) / r.w.max(1.0));
                }
            } else {
                self.activate(h);
            }
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {
        // hearing it when the slider is let go
        if self.dragging.take().is_some() {
            self.hear_design();
        }
    }
    fn wheel(&mut self, lines: f32, _sideways: f32, _mods: Mods) {
        let step = lines.abs().ceil() as usize;
        self.scroll = if lines > 0.0 { (self.scroll + step).min(ALL.len() - ROWS) } else { self.scroll.saturating_sub(step) };
    }
    fn key(&mut self, key: Key, mods: Mods) {
        if let Some((a, text)) = self.asking.as_mut() {
            match key {
                Key::Escape => self.asking = None,
                Key::Enter => {
                    // deleting takes choosing the button (Cancel is chosen when the box opens)
                    let on = self.order.get(self.focus).copied();
                    if on == Some(Hit::Cancel) && *a == Ask::Delete {
                        self.asking = None;
                    } else if *a != Ask::Delete || on == Some(Hit::Ok) {
                        self.confirm();
                    }
                }
                Key::Backspace => drop(text.pop()),
                Key::Tab => self.focus = (self.focus + 1) % self.order.len().max(1),
                Key::Char(ch) if !mods.ctrl && !mods.alt && text.len() < 300 => text.push(ch),
                _ => {}
            }
            return;
        }
        let n = self.order.len().max(1);
        let at = self.order.get(self.focus).copied();
        match key {
            Key::Tab => self.focus = if mods.shift { (self.focus + n - 1) % n } else { (self.focus + 1) % n },
            Key::Up | Key::Down => {
                self.selected = if key == Key::Up { self.selected.saturating_sub(1) } else { (self.selected + 1).min(ALL.len() - 1) };
                self.scroll = self.scroll.clamp(self.selected.saturating_sub(ROWS - 1), self.selected);
            }
            Key::Left | Key::Right => {
                if let Some(Hit::Slider(i)) = at {
                    let f = self.slider_at(i) + if key == Key::Right { 0.04 } else { -0.04 };
                    self.set_slider(i, f);
                    self.hear_design();
                }
            }
            Key::Enter => {
                if let Some(h) = at {
                    self.activate(h);
                }
            }
            Key::Char(' ') => self.activate(match at {
                Some(h) if !matches!(h, Hit::Slider(_)) => h,
                _ => Hit::Play(self.selected),
            }),
            _ => {}
        }
    }
    fn paste(&mut self, text: Option<String>) {
        if let (Some((_, field)), Some(t)) = (self.asking.as_mut(), text) {
            field.extend(t.chars().filter(|c| !c.is_control()).take(300));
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
            self.asking = Some((Ask::File, p.display().to_string()));
            self.confirm();
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        (false, Duration::from_millis(900))
    }
    fn requests(&mut self) -> Vec<Request> {
        vec![]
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
        let mut c = Canvas::new(860, 640);
        a.theme(&Settings { theme: 1, ..Default::default() });
        a.render(&mut c);
        shot(&c, "1-built-in");
        // a switched-off sound is remembered; built-in sounds cannot be replaced
        press(&mut a, &mut c, Hit::Toggle(0));
        assert!(Choices::load(&config).muted.contains("tap"));
        press(&mut a, &mut c, Hit::Apply);
        assert!(a.bad && a.message.contains("New pack"));
        press(&mut a, &mut c, Hit::New);
        typed(&mut a, "Chimes");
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
        press(&mut a, &mut c, Hit::Use);
        assert_eq!(Choices::load(&config).pack, "Chimes");
        assert_eq!(sound::file(ALL[3].0), Some(soundpack::dir(&config, "Chimes").join(format!("{}.wav", ALL[3].1))));
        shot(&c, "3-designed");
        // a file of one's own, dropped on the window
        let own = base.join("own.wav");
        std::fs::write(&own, Synth::default().render()).unwrap();
        press(&mut a, &mut c, Hit::Select(5));
        a.dropped(vec![own]);
        assert!(soundpack::replaces(&config, "Chimes", ALL[5].0), "{}", a.message);
        // out to a file and back in
        let out = base.join("out.nacresounds");
        press(&mut a, &mut c, Hit::Export);
        a.asking.as_mut().unwrap().1 = out.display().to_string();
        press(&mut a, &mut c, Hit::Ok);
        assert!(out.is_file(), "{}", a.message);
        press(&mut a, &mut c, Hit::Delete);
        a.key(Key::Enter, Mods::default());
        assert!(soundpack::list(&config) == ["Chimes"], "Enter alone does not delete");
        a.key(Key::Escape, Mods::default());
        press(&mut a, &mut c, Hit::Delete);
        press(&mut a, &mut c, Hit::Ok);
        assert!(soundpack::list(&config).is_empty() && a.shown.is_empty() && Choices::load(&config).pack.is_empty());
        a.dropped(vec![out]);
        assert_eq!(a.shown, "Chimes", "{}", a.message);
        a.render(&mut c);
        shot(&c, "4-imported");
        // scrolling reaches the last sound
        a.wheel(100.0, 0.0, Mods::default());
        press(&mut a, &mut c, Hit::Play(ALL.len() - 1));
        // everything stays inside smaller windows
        for (w, h) in [(600u32, 460u32), (860, 640), (1500, 950)] {
            let mut c = Canvas::new(w, h);
            a.render(&mut c);
            for (r, hit) in &a.hits {
                assert!(r.x >= -0.5 && r.right() * a.zoom <= w as f32 + 0.5 && r.bottom() * a.zoom <= h as f32 + 0.5, "{w}x{h} {hit:?} {r:?}");
            }
        }
        let _ = std::fs::remove_dir_all(base);
    }
}
