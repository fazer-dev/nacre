//! The welcome window. Anything that changes the system runs in a terminal inside the window, so it can be watched, and
//! only through `nacre-welcome-system`, which knows a fixed list of steps.
use glass_app::{Button, Program, Request};
use glass_installer::Graphics;
use glass_term::Terminal;
use glass_ui::edit::{Key, Mods};
use glass_ui::field::{Field, wrap};
use glass_ui::wifi::Wifi;
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Hello,
    Wifi,
    Graphics,
    Folders,
    Extras,
    Done,
}
pub const PAGES: [Page; 6] = [Page::Hello, Page::Wifi, Page::Graphics, Page::Folders, Page::Extras, Page::Done];
pub const FOLDERS: [(&str, &str); 8] = [("DOCUMENTS", "Documents"), ("DOWNLOAD", "Downloads"), ("PICTURES", "Pictures"), ("MUSIC", "Music"), ("VIDEOS", "Videos"), ("", "Projects"), ("", "Games"), ("", "Pictures/Screenshots")];
const SIZE: (f32, f32) = (820.0, 620.0);

/// The word the system script takes for these cards.
pub fn kind_word(g: Graphics) -> &'static str {
    match g {
        Graphics::Nvidia => "nvidia",
        Graphics::Hybrid => "hybrid",
        Graphics::Nouveau => "nouveau",
        Graphics::Amd => "amd",
        Graphics::Intel => "intel",
        _ => "basic",
    }
}
/// Make the chosen folders and tell programs where the usual ones are. Existing folders and settings are kept.
pub fn make_folders(home: &std::path::Path, chosen: &[bool]) -> Result<usize, String> {
    let mut made = 0;
    let mut dirs = String::new();
    for ((key, name), on) in FOLDERS.iter().zip(chosen) {
        if !on {
            continue;
        }
        let path = home.join(name);
        if !path.is_dir() {
            std::fs::create_dir_all(&path).map_err(|e| format!("{name}: {e}"))?;
            made += 1;
        }
        if !key.is_empty() {
            dirs.push_str(&format!("XDG_{key}_DIR=\"$HOME/{name}\"\n"));
        }
    }
    let file = home.join(".config/user-dirs.dirs");
    if !file.exists() && !dirs.is_empty() {
        std::fs::create_dir_all(home.join(".config")).and_then(|()| std::fs::write(&file, dirs)).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(made)
}
/// May this be given to Git as a repository's address?
pub fn valid_repo(url: &str) -> bool {
    (url.starts_with("https://") && !url.contains('@') || url.starts_with("git@")) && url.len() < 300 && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub struct App {
    home: PathBuf,
    pub page: Page,
    pub wifi: Wifi,
    pub graphics: Graphics,
    pub gaming: bool,
    pub tools: bool,
    pub folders: [bool; 8],
    pub repo: Field,
    repo_focus: bool,
    pub term: Option<Terminal>,
    pub message: String,
    /// The system script (tests give their own).
    pub script: String,
    pub hits: Vec<(String, Rect)>,
    mouse: (f32, f32),
    zoom: f32,
    tokens: Tokens,
    requests: Vec<Request>,
}

impl App {
    pub fn new(home: PathBuf, sys: PathBuf) -> App {
        let graphics = Graphics::detect(&Graphics::cards(&sys));
        let script = glass_ui::beside_program("nacre-welcome-system");
        App { home, page: Page::Hello, wifi: Wifi::default(), graphics, gaming: false, tools: true, folders: [true, true, true, true, true, true, false, true], repo: Field::new("", false), repo_focus: false, term: None, message: String::new(), script, hits: vec![], mouse: (-1.0, -1.0), zoom: 1.0, tokens: Tokens::from_settings(&Settings::default()), requests: vec![] }
    }
    /// The words of the system step for what is chosen. Multilib comes first: 32-bit packages live there.
    pub fn system_steps(&self) -> Vec<String> {
        let mut v = vec!["multilib".to_string(), format!("graphics:{}", kind_word(self.graphics))];
        if self.gaming {
            v.push("gaming".into());
        }
        if self.tools {
            v.push("tools".into());
        }
        v
    }
    fn run(&mut self, argv: Vec<String>) {
        if self.term.as_ref().is_some_and(|t| t.exited.is_none()) {
            self.message = "Wait for the running step to finish.".into();
            return;
        }
        match Terminal::spawn(&argv, &self.home, &[], 90, 18) {
            Ok(t) => (self.term, self.message, self.repo_focus) = (Some(t), String::new(), false),
            Err(e) => self.message = e,
        }
    }
    fn busy(&self) -> bool {
        self.term.as_ref().is_some_and(|t| t.exited.is_none())
    }
    fn go(&mut self, by: isize) {
        let at = PAGES.iter().position(|p| *p == self.page).unwrap_or(0) as isize;
        self.page = PAGES[(at + by).clamp(0, PAGES.len() as isize - 1) as usize];
        if !self.busy() {
            self.term = None;
        }
        self.message.clear();
        self.repo_focus = false;
    }
    fn finish(&mut self) {
        let mark = glass_ui::settings::config_dir().join("welcome-done");
        if let Some(d) = mark.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(mark, "done\n");
        self.requests.push(Request::Quit);
    }
    pub fn press_on(&mut self, hit: &str) {
        let (kind, rest) = hit.split_once(':').unwrap_or((hit, ""));
        match kind {
            "next" if self.page == Page::Folders => match make_folders(&self.home, &self.folders) {
                Ok(_) => self.go(1),
                Err(e) => self.message = e,
            },
            "next" => self.go(1),
            "back" => self.go(-1),
            "finish" => self.finish(),
            "install" => {
                let mut argv = vec!["pkexec".to_string(), self.script.clone()];
                argv.extend(self.system_steps());
                self.run(argv);
            }
            "kind" => {
                if let Some(g) = Graphics::ALL.get(rest.parse::<usize>().unwrap_or(99)) {
                    self.graphics = *g;
                }
            }
            "gaming" => self.gaming = !self.gaming,
            "tools" => self.tools = !self.tools,
            "folder" => {
                if let Some(f) = rest.parse::<usize>().ok().and_then(|i| self.folders.get_mut(i)) {
                    *f = !*f;
                }
            }
            "repo" => self.repo_focus = true,
            "github" => {
                let url = self.repo.text().trim().to_string();
                if !valid_repo(&url) {
                    self.message = "Write the repository's address, such as https://github.com/you/nacre.git".into();
                    return;
                }
                // the address is a separate word, never part of the script
                let script = format!("set -e; command -v gh >/dev/null || pkexec '{}' github; gh auth status >/dev/null 2>&1 || gh auth login; nacre-source setup \"$1\"", self.script.replace('\'', ""));
                self.run(vec!["bash".into(), "-c".into(), script, "welcome".into(), url]);
            }
            "claude" => self.run(vec!["bash".into(), "-c".into(), "set -e; command -v claude >/dev/null || [ -x \"$HOME/.local/bin/claude\" ] || curl -fsSL https://claude.ai/install.sh | bash; PATH=\"$HOME/.local/bin:$PATH\" claude".into()]),
            "stop" => self.term = None,
            _ => {}
        }
    }

    fn button(&mut self, c: &mut Canvas, hit: &str, r: Rect, label: &str, primary: bool) {
        c.cursor_area(r, "pointer");
        let t = self.tokens.clone();
        c.fill_rrect(r, 10.0, if primary { t.accent } else if r.contains(self.mouse.0, self.mouse.1) { t.control_hover } else { t.control_fill });
        let label = c.ellipsize(label, 13.0, true, r.w - 12.0);
        let w = c.text_width(&label, 13.0, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 13.0, true, if primary { t.accent_text } else { t.text });
        self.hits.push((hit.into(), r));
    }
    fn check(&mut self, c: &mut Canvas, hit: &str, x: f32, y: f32, on: bool, label: &str) {
        let t = self.tokens.clone();
        let b = Rect::new(x, y, 20.0, 20.0);
        c.fill_rrect(b, 6.0, if on { t.accent } else { t.wash(40) });
        if on {
            c.polyline(&[(x + 5.0, y + 10.0), (x + 9.0, y + 14.0), (x + 15.0, y + 6.0)], 2.2, t.accent_text);
        }
        let w = c.text(x + 30.0, y + 15.0, label, 13.5, false, t.text);
        let r = Rect::new(x, y - 4.0, 34.0 + w, 28.0);
        c.cursor_area(r, "pointer");
        self.hits.push((hit.into(), r));
    }
    fn words(c: &mut Canvas, x: f32, y: &mut f32, w: f32, text: &str, color: [u8; 4]) {
        for (a, b) in wrap(text, w, |ch| c.text_width(ch.encode_utf8(&mut [0; 4]), 13.0, false)) {
            c.text(x, *y + 13.0, &text[a..b], 13.0, false, color);
            *y += 19.0;
        }
        *y += 8.0;
    }
    fn terminal(&mut self, c: &mut Canvas, r: Rect) {
        c.fill_rrect(r, 10.0, glass_term::BACKGROUND);
        if let Some(t) = self.term.as_mut() {
            let inner = r.inset(8.0);
            c.push_clip(inner);
            t.draw(c, inner, true);
            c.pop_clip();
        }
    }
    fn draw(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let (w, h) = c.logical_size();
        self.hits.clear();
        let (x, cw) = (40.0, w - 80.0);
        let title = match self.page {
            Page::Hello => "Welcome to Nacre",
            Page::Wifi => "Get online",
            Page::Graphics => "Graphics drivers and tools",
            Page::Folders => "Your folders",
            Page::Extras => "Optional: your source and Claude",
            Page::Done => "All set",
        };
        c.text(x, 56.0, title, 24.0, true, t.text);
        for (i, p) in PAGES.iter().enumerate() {
            c.fill_circle(w - 40.0 - (PAGES.len() - 1 - i) as f32 * 18.0, 46.0, 4.5, if *p == self.page { t.accent } else { t.wash(60) });
        }
        let mut y = 76.0;
        match self.page {
            Page::Hello => {
                glass_ui::brand::mark(c, Rect::new(w / 2.0 - 60.0, 120.0, 120.0, 120.0));
                y = 280.0;
                Self::words(c, x, &mut y, cw, "A few steps make this computer ready: a network, the right graphics driver, your folders, and if you like, your own copy of Nacre's source and Claude Code. Every step can be skipped, and Welcome can be opened again from the launcher.", t.text);
            }
            Page::Wifi => self.wifi.draw(c, &t, Rect::new(x, 90.0, cw, h - 90.0 - 90.0)),
            Page::Graphics => {
                Self::words(c, x, &mut y, cw, "Without the right driver the processor draws everything and the computer feels slow. This enables the multilib repository, installs the driver for your card with its 32-bit libraries, and (if ticked) developer tools. Your password is asked for.", t.text_dim);
                let mut bx = x;
                for (i, g) in Graphics::ALL.iter().enumerate().filter(|(_, g)| **g != Graphics::Auto) {
                    let name = match g {
                        Graphics::Nvidia => "NVIDIA",
                        Graphics::Nouveau => "Older NVIDIA",
                        Graphics::Amd => "AMD",
                        Graphics::Intel => "Intel",
                        Graphics::Hybrid => "Laptop with NVIDIA",
                        _ => "Virtual / other",
                    };
                    let bw = c.text_width(name, 13.0, true) + 26.0;
                    self.button(c, &format!("kind:{i}"), Rect::new(bx, y, bw, 32.0), name, self.graphics == *g);
                    bx += bw + 8.0;
                }
                y += 46.0;
                self.check(c, "tools", x, y, self.tools, "Developer tools (base-devel, git, Rust, clang)");
                self.check(c, "gaming", x + 400.0, y, self.gaming, "Steam and GameMode");
                y += 34.0;
                let label = if self.busy() { "Installing…" } else { "Install now" };
                self.button(c, "install", Rect::new(x, y, 150.0, 34.0), label, true);
                if self.term.as_ref().is_some_and(|t| t.exited == Some(Some(0))) {
                    c.text(x + 170.0, y + 22.0, "Done. Restart the computer to use a new graphics driver.", 13.0, true, t.text);
                }
                y += 44.0;
                self.terminal(c, Rect::new(x, y, cw, h - y - 76.0));
            }
            Page::Folders => {
                Self::words(c, x, &mut y, cw, "These are made in your home folder; any that exist are left as they are.", t.text_dim);
                for (i, (_, name)) in FOLDERS.iter().enumerate() {
                    self.check(c, &format!("folder:{i}"), x + (i % 2) as f32 * 300.0, y + (i / 2) as f32 * 40.0, self.folders[i], name);
                }
            }
            Page::Extras => {
                Self::words(c, x, &mut y, cw, "If you keep Nacre's source in a Git repository, enter its address to fetch, build and install it here. Do the graphics and tools step first.", t.text_dim);
                let f = Rect::new(x, y, cw - 190.0, 34.0);
                self.repo.draw(c, &t, f, "https://github.com/you/nacre.git", self.repo_focus);
                self.hits.push(("repo".into(), f));
                self.button(c, "github", Rect::new(x + cw - 180.0, y, 180.0, 34.0), "Sign in and set up", false);
                y += 46.0;
                self.button(c, "claude", Rect::new(x, y, 240.0, 34.0), "Install and sign in to Claude Code", false);
                if self.busy() {
                    self.button(c, "stop", Rect::new(x + 250.0, y, 100.0, 34.0), "Stop", false);
                }
                y += 46.0;
                self.terminal(c, Rect::new(x, y, cw, h - y - 76.0));
            }
            Page::Done => {
                Self::words(c, x, &mut y, cw, "Settings holds everything else: themes, wallpapers, pointer packs, the taskbar, displays and more. If you installed a graphics driver, restart the computer now.", t.text);
            }
        }
        if !self.message.is_empty() {
            let m = c.ellipsize(&self.message, 13.0, true, cw - 260.0);
            c.text(x + 130.0, h - 34.0, &m, 13.0, true, t.text);
        }
        if self.page != Page::Hello {
            self.button(c, "back", Rect::new(x, h - 56.0, 110.0, 36.0), "Back", false);
        }
        let (hit, label) = match self.page {
            Page::Done => ("finish", "Finish"),
            Page::Hello => ("next", "Get started"),
            Page::Folders => ("next", "Make folders"),
            _ => ("next", "Continue"),
        };
        self.button(c, hit, Rect::new(x + cw - 140.0, h - 56.0, 140.0, 36.0), label, true);
    }
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| h.1)
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-welcome"
    }
    fn title(&self) -> String {
        "Welcome".into()
    }
    fn initial_size(&self) -> (f32, f32) {
        SIZE
    }
    fn theme(&mut self, settings: &Settings) {
        self.tokens = Tokens::from_settings(settings);
    }
    fn render(&mut self, c: &mut Canvas) {
        let (w, h) = c.logical_size();
        self.zoom = (w / SIZE.0).min(h / SIZE.1).min(1.0);
        c.clear();
        let base = c.scale();
        c.set_scale(base * self.zoom);
        self.draw(c);
        c.set_scale(base);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x / self.zoom, y / self.zoom);
    }
    fn press(&mut self, button: Button, x: f32, y: f32, _mods: Mods) {
        let (x, y) = (x / self.zoom, y / self.zoom);
        if button != Button::Left || (self.page == Page::Wifi && self.wifi.press(x, y)) {
            return;
        }
        self.repo_focus = false;
        if let Some(h) = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone()) {
            self.press_on(&h);
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {}
    fn wheel(&mut self, lines: f32, _sideways: f32, _mods: Mods) {
        if self.page == Page::Wifi {
            self.wifi.scroll_by(lines);
        } else if let Some(t) = self.term.as_mut() {
            t.scroll(lines.signum() as i32 * 3);
        }
    }
    fn key(&mut self, key: Key, mods: Mods) {
        if self.page == Page::Wifi && self.wifi.key(key, mods) {
            return;
        }
        if self.repo_focus {
            match self.repo.key(key, mods) {
                glass_ui::edit::Outcome::Paste => self.requests.push(Request::Paste),
                _ if key == Key::Enter => self.press_on("github"),
                _ => {}
            }
        } else if let Some(t) = self.term.as_mut().filter(|t| t.exited.is_none()) {
            if mods.ctrl && mods.shift && matches!(key, Key::Char('v' | 'V')) {
                self.requests.push(Request::Paste);
            } else {
                t.key(key, mods);
            }
        }
    }
    fn paste(&mut self, text: Option<String>) {
        let Some(text) = text else { return };
        if self.page == Page::Wifi {
            self.wifi.paste(&text);
        } else if self.repo_focus {
            self.repo.paste(&text);
        } else if let Some(t) = self.term.as_ref() {
            t.paste(&text);
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let mut changed = self.page == Page::Wifi && self.wifi.poll();
        if let Some(t) = self.term.as_mut() {
            changed |= t.poll();
        }
        (changed, Duration::from_millis(if self.busy() { 30 } else { 150 }))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
