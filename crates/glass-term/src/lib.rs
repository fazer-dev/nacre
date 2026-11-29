//! A terminal: a program on a pseudo-terminal, its screen (kept by `alacritty_terminal`), and drawing it.
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Face, Rect};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// The terminal's own dark background.
pub const BACKGROUND: [u8; 4] = [16, 14, 13, 242];
const FOREGROUND: [u8; 3] = [226, 221, 214];
const ANSI: [[u8; 3]; 16] = [[40, 36, 34], [226, 100, 90], [134, 190, 110], [222, 180, 92], [110, 160, 230], [196, 130, 214], [90, 190, 190], [206, 200, 192], [118, 110, 104], [244, 130, 116], [164, 216, 136], [244, 206, 120], [140, 186, 248], [222, 162, 236], [122, 214, 212], [246, 242, 236]];

#[derive(Clone)]
struct Proxy(Sender<Event>);
impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        let _ = self.0.send(event);
    }
}
#[derive(Clone, Copy)]
struct Size {
    cols: usize,
    rows: usize,
}
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

#[derive(Clone, Copy)]
struct Shown {
    c: char,
    fg: [u8; 4],
    bg: Option<[u8; 4]>,
    flags: Flags,
}

pub struct Terminal {
    term: Arc<FairMutex<Term<Proxy>>>,
    tx: EventLoopSender,
    rx: Receiver<Event>,
    size: Size,
    /// The exit code once the program has ended.
    pub exited: Option<Option<i32>>,
    /// Text the program asked to put on the clipboard.
    pub copied: Option<String>,
    /// Where it was last drawn, and the size of one character there.
    area: Rect,
    cell: (f32, f32),
    /// The button is down on a program that takes the mouse itself, and the character it was last told about.
    held: bool,
    told: Option<(usize, usize)>,
}

/// The colour of an indexed entry: the 16 named ones, the colour cube and the greys.
fn indexed(i: usize) -> [u8; 3] {
    match i {
        0..16 => ANSI[i],
        16..232 => {
            let n = i - 16;
            let level = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
            [level(n / 36), level(n / 6 % 6), level(n % 6)]
        }
        232..256 => [(8 + (i - 232) * 10) as u8; 3],
        _ => FOREGROUND,
    }
}
fn rgb(color: Color, set: &alacritty_terminal::term::color::Colors, bold: bool) -> [u8; 3] {
    let own = |i: usize| set[i].map(|c: Rgb| [c.r, c.g, c.b]);
    match color {
        Color::Spec(c) => [c.r, c.g, c.b],
        Color::Indexed(i) => own(i as usize).unwrap_or_else(|| indexed(i as usize + if bold && i < 8 { 8 } else { 0 })),
        Color::Named(n) => own(n as usize).unwrap_or_else(|| match n {
            NamedColor::Foreground | NamedColor::BrightForeground => FOREGROUND,
            NamedColor::Background => [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2]],
            NamedColor::Cursor => [240, 150, 110],
            NamedColor::DimForeground => [160, 154, 148],
            other => {
                let i = other as usize;
                if i < 16 { indexed(i + if bold && i < 8 { 8 } else { 0 }) } else { FOREGROUND }
            }
        }),
    }
}

/// The bytes a key sends to the program. `app_cursor`: the program asked for the other arrow codes.
pub fn encode(key: Key, m: Mods, app_cursor: bool) -> Option<Vec<u8>> {
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl);
    let arrow = |c: char| if modifier > 1 { format!("\x1b[1;{modifier}{c}") } else if app_cursor { format!("\x1bO{c}") } else { format!("\x1b[{c}") };
    let tilde = |n: u8| if modifier > 1 { format!("\x1b[{n};{modifier}~") } else { format!("\x1b[{n}~") };
    let alt = |mut v: Vec<u8>| {
        if m.alt {
            v.insert(0, 0x1b);
        }
        v
    };
    Some(match key {
        Key::Char(c) if m.ctrl => alt(vec![match c.to_ascii_lowercase() {
            l @ 'a'..='z' => l as u8 - b'a' + 1,
            ' ' | '@' | '2' => 0,
            '[' | '3' => 27,
            '\\' | '4' => 28,
            ']' | '5' => 29,
            '^' | '6' => 30,
            '_' | '/' | '-' | '7' => 31,
            _ => return None,
        }]),
        Key::Char(c) => alt(c.to_string().into_bytes()),
        // Shift or Alt with Enter: a new line without sending
        Key::Enter if m.shift || m.alt => b"\x1b\r".to_vec(),
        Key::Enter => b"\r".to_vec(),
        Key::Backspace if m.ctrl => alt(vec![0x08]),
        Key::Backspace => alt(vec![0x7f]),
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => b"\t".to_vec(),
        Key::Escape => b"\x1b".to_vec(),
        Key::Up => arrow('A').into_bytes(),
        Key::Down => arrow('B').into_bytes(),
        Key::Right => arrow('C').into_bytes(),
        Key::Left => arrow('D').into_bytes(),
        Key::Home => arrow('H').into_bytes(),
        Key::End => arrow('F').into_bytes(),
        Key::Insert => tilde(2).into_bytes(),
        Key::Delete => tilde(3).into_bytes(),
        Key::PageUp => tilde(5).into_bytes(),
        Key::PageDown => tilde(6).into_bytes(),
        Key::F(n @ 1..=4) => format!("\x1bO{}", (b'P' + n - 1) as char).into_bytes(),
        Key::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]).into_bytes(),
        _ => return None,
    })
}

/// What the mouse did, for a program that asked to be told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    Press,
    Release,
    /// Moved with the button down.
    Drag,
    /// Moved with no button down.
    Move,
    WheelUp,
    WheelDown,
}

/// The bytes that report the mouse at a character (counted from 0). `sgr`: the program asked for the modern form.
pub fn mouse_report(what: Pointer, column: usize, row: usize, m: Mods, sgr: bool) -> Vec<u8> {
    let button = match what {
        Pointer::Press => 0,
        // the old form does not say which button was let go
        Pointer::Release => if sgr { 0 } else { 3 },
        Pointer::Drag => 32,
        Pointer::Move => 35,
        Pointer::WheelUp => 64,
        Pointer::WheelDown => 65,
    } + 8 * u8::from(m.alt) + 16 * u8::from(m.ctrl);
    if sgr {
        let end = if what == Pointer::Release { 'm' } else { 'M' };
        format!("\x1b[<{button};{};{}{end}", column + 1, row + 1).into_bytes()
    } else {
        // one byte each, so no further than the 223rd column or row
        let at = |v: usize| 32 + (v + 1).min(223) as u8;
        vec![0x1b, b'[', b'M', 32 + button, at(column), at(row)]
    }
}

/// Lines and blocks drawn as shapes, so boxes join without gaps. Returns false for other characters.
fn shape(c: &mut Canvas, ch: char, r: Rect, color: [u8; 4]) -> bool {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    // which arms the character has: left, right, up, down
    let arms = |c: &mut Canvas, a: [bool; 4], w: f32| {
        if a[0] {
            c.fill_rrect(Rect::new(r.x, cy - w / 2.0, cx - r.x + w / 2.0, w), 0.0, color);
        }
        if a[1] {
            c.fill_rrect(Rect::new(cx - w / 2.0, cy - w / 2.0, r.right() - cx + w / 2.0, w), 0.0, color);
        }
        if a[2] {
            c.fill_rrect(Rect::new(cx - w / 2.0, r.y, w, cy - r.y + w / 2.0), 0.0, color);
        }
        if a[3] {
            c.fill_rrect(Rect::new(cx - w / 2.0, cy - w / 2.0, w, r.bottom() - cy + w / 2.0), 0.0, color);
        }
    };
    let turn = |c: &mut Canvas, dx: f32, dy: f32| {
        // a rounded corner from the horizontal edge (dx) to the vertical one (dy)
        let k = (r.w / 2.0).min(r.h / 2.0);
        let mut p = vec![(cx + dx * r.w / 2.0, cy)];
        for i in 0..=6 {
            let a = i as f32 / 6.0 * std::f32::consts::FRAC_PI_2;
            p.push((cx + dx * k * (1.0 - a.sin()), cy + dy * k * (1.0 - a.cos())));
        }
        p.push((cx, cy + dy * r.h / 2.0));
        c.polyline(&p, 1.2, color);
    };
    match ch {
        '─' => arms(c, [true, true, false, false], 1.2),
        '━' => arms(c, [true, true, false, false], 2.4),
        '│' => arms(c, [false, false, true, true], 1.2),
        '┃' => arms(c, [false, false, true, true], 2.4),
        '┌' => arms(c, [false, true, false, true], 1.2),
        '┐' => arms(c, [true, false, false, true], 1.2),
        '└' => arms(c, [false, true, true, false], 1.2),
        '┘' => arms(c, [true, false, true, false], 1.2),
        '├' => arms(c, [false, true, true, true], 1.2),
        '┤' => arms(c, [true, false, true, true], 1.2),
        '┬' => arms(c, [true, true, false, true], 1.2),
        '┴' => arms(c, [true, true, true, false], 1.2),
        '┼' => arms(c, [true, true, true, true], 1.2),
        '╭' => turn(c, 1.0, 1.0),
        '╮' => turn(c, -1.0, 1.0),
        '╰' => turn(c, 1.0, -1.0),
        '╯' => turn(c, -1.0, -1.0),
        '█' => c.fill_rrect(r, 0.0, color),
        '▀' => c.fill_rrect(Rect::new(r.x, r.y, r.w, r.h / 2.0), 0.0, color),
        '▄' => c.fill_rrect(Rect::new(r.x, cy, r.w, r.h / 2.0), 0.0, color),
        '▌' => c.fill_rrect(Rect::new(r.x, r.y, r.w / 2.0, r.h), 0.0, color),
        '▐' => c.fill_rrect(Rect::new(cx, r.y, r.w / 2.0, r.h), 0.0, color),
        '░' | '▒' | '▓' => {
            let a = match ch {
                '░' => 60,
                '▒' => 120,
                _ => 180,
            };
            c.fill_rrect(r, 0.0, [color[0], color[1], color[2], a]);
        }
        _ => return false,
    }
    true
}

impl Terminal {
    pub fn spawn(argv: &[String], dir: &Path, env: &[(String, String)], cols: usize, rows: usize) -> Result<Terminal, String> {
        let (program, args) = argv.split_first().ok_or("nothing to run")?;
        let mut vars: HashMap<String, String> = [("TERM".to_string(), "xterm-256color".to_string()), ("COLORTERM".into(), "truecolor".into())].into();
        vars.extend(env.iter().cloned());
        let options = tty::Options { shell: Some(tty::Shell::new(program.clone(), args.to_vec())), working_directory: Some(dir.to_path_buf()), drain_on_exit: true, env: vars, ..Default::default() };
        let size = Size { cols: cols.max(20), rows: rows.max(5) };
        let (tx, rx) = channel();
        let proxy = Proxy(tx);
        let term = Arc::new(FairMutex::new(Term::new(Config { scrolling_history: 5000, ..Default::default() }, &size, proxy.clone())));
        let pty = tty::new(&options, window(size), 0).map_err(|e| format!("{program} could not be started: {e}"))?;
        let reader = EventLoop::new(term.clone(), proxy, pty, true, false).map_err(|e| e.to_string())?;
        let sender = reader.channel();
        reader.spawn();
        Ok(Terminal { term, tx: sender, rx, size, exited: None, copied: None, area: Rect::new(0.0, 0.0, 0.0, 0.0), cell: (8.0, 17.0), held: false, told: None })
    }
    pub fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.tx.send(Msg::Input(bytes.into()));
        }
    }
    /// Type text as if pasted (in the brackets the program asked for, with nothing that could close them early).
    pub fn paste(&self, text: &str) {
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let clean: String = text.chars().filter(|&c| c == '\n' || c == '\t' || !c.is_control()).collect();
        let clean = clean.replace('\n', "\r");
        self.write(if bracketed { format!("\x1b[200~{clean}\x1b[201~") } else { clean }.into_bytes());
    }
    pub fn key(&mut self, key: Key, mods: Mods) {
        if mods.shift && matches!(key, Key::PageUp | Key::PageDown) {
            self.term.lock().scroll_display(if key == Key::PageUp { Scroll::PageUp } else { Scroll::PageDown });
            return;
        }
        let app_cursor = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        if let Some(bytes) = encode(key, mods, app_cursor) {
            let mut t = self.term.lock();
            t.selection = None;
            t.scroll_display(Scroll::Bottom);
            drop(t);
            self.write(bytes);
        }
    }
    pub fn scroll(&mut self, lines: i32) {
        let mut t = self.term.lock();
        if t.mode().contains(TermMode::ALT_SCREEN) {
            // full-screen programs get arrow keys
            drop(t);
            for _ in 0..lines.unsigned_abs().min(10) {
                self.write(if lines > 0 { b"\x1b[B".to_vec() } else { b"\x1b[A".to_vec() });
            }
            return;
        }
        t.scroll_display(Scroll::Delta(-lines));
    }
    fn point_at(&self, x: f32, y: f32) -> (Point, Side) {
        let col = ((x - self.area.x) / self.cell.0).clamp(0.0, self.size.cols as f32 - 1.0);
        let row = ((y - self.area.y) / self.cell.1).clamp(0.0, self.size.rows as f32 - 1.0) as i32;
        let offset = self.term.lock().grid().display_offset() as i32;
        (Point::new(Line(row - offset), Column(col as usize)), if col.fract() < 0.5 { Side::Left } else { Side::Right })
    }
    /// The program's own idea of the mouse, when it has asked for it and its screen is not scrolled back.
    fn mouse_mode(&self) -> Option<TermMode> {
        let t = self.term.lock();
        let mode = *t.mode();
        (self.exited.is_none() && mode.intersects(TermMode::MOUSE_MODE) && t.grid().display_offset() == 0).then_some(mode)
    }
    /// The character under a point of the window (column, row).
    fn cell_at(&self, x: f32, y: f32) -> (usize, usize) {
        let at = |v: f32, n: usize| (v.max(0.0) as usize).min(n - 1);
        (at((x - self.area.x) / self.cell.0, self.size.cols), at((y - self.area.y) / self.cell.1, self.size.rows))
    }
    fn tell(&mut self, what: Pointer, x: f32, y: f32, m: Mods, mode: TermMode) {
        let at = self.cell_at(x, y);
        self.told = Some(at);
        self.write(mouse_report(what, at.0, at.1, m, mode.contains(TermMode::SGR_MOUSE)));
    }
    /// The left button went down. A program that takes the mouse (Claude Code puts its cursor where it is clicked) is
    /// told, and true is returned; otherwise, or with Shift held, it is the window's to select with.
    pub fn pointer_down(&mut self, x: f32, y: f32, m: Mods) -> bool {
        let Some(mode) = self.mouse_mode().filter(|_| !m.shift) else { return false };
        self.term.lock().selection = None;
        self.held = true;
        self.tell(Pointer::Press, x, y, m, mode);
        true
    }
    /// The pointer moved: passed on if the program wants to know, once for each character it comes to.
    pub fn pointer_moved(&mut self, x: f32, y: f32) {
        let Some(mode) = self.mouse_mode() else { return };
        let wanted = if self.held { TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION } else { TermMode::MOUSE_MOTION };
        if mode.intersects(wanted) && (self.held || self.area.contains(x, y)) && self.told != Some(self.cell_at(x, y)) {
            self.tell(if self.held { Pointer::Drag } else { Pointer::Move }, x, y, Mods::default(), mode);
        }
    }
    /// The button was let go.
    pub fn pointer_up(&mut self, x: f32, y: f32) {
        if std::mem::take(&mut self.held) {
            if let Some(mode) = self.mouse_mode() {
                self.tell(Pointer::Release, x, y, Mods::default(), mode);
            }
        }
    }
    /// The wheel over the terminal (`lines`, positive: down): the program's if it takes the mouse, else it scrolls.
    pub fn wheel(&mut self, lines: i32, x: f32, y: f32, m: Mods) {
        match self.mouse_mode().filter(|_| !m.shift) {
            Some(mode) => {
                for _ in 0..lines.unsigned_abs().min(10) {
                    self.tell(if lines > 0 { Pointer::WheelDown } else { Pointer::WheelUp }, x, y, m, mode);
                }
            }
            None => self.scroll(lines),
        }
    }
    pub fn select(&mut self, x: f32, y: f32, words: bool) {
        let (point, side) = self.point_at(x, y);
        self.term.lock().selection = Some(Selection::new(if words { SelectionType::Semantic } else { SelectionType::Simple }, point, side));
    }
    pub fn drag(&mut self, x: f32, y: f32) {
        let (point, side) = self.point_at(x, y);
        if let Some(s) = self.term.lock().selection.as_mut() {
            s.update(point, side);
        }
    }
    pub fn selected(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|s| !s.is_empty())
    }
    /// The text on screen (for tests).
    pub fn screen(&self) -> String {
        let t = self.term.lock();
        let content = t.renderable_content();
        let mut out = String::new();
        let mut line = None;
        for cell in content.display_iter {
            if line.is_some_and(|l| l != cell.point.line) {
                out.truncate(out.trim_end_matches(' ').len());
                out.push('\n');
            }
            line = Some(cell.point.line);
            if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                out.push(cell.c);
            }
        }
        out.truncate(out.trim_end().len());
        out
    }
    /// Take in what the program did. True if the screen may look different.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::Wakeup | Event::Title(_) | Event::Bell => changed = true,
                Event::PtyWrite(s) => self.write(s.into_bytes()),
                Event::ColorRequest(i, answer) => {
                    let [r, g, b] = if i == NamedColor::Background as usize { [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2]] } else { indexed(i) };
                    self.write(answer(Rgb { r, g, b }).into_bytes());
                }
                Event::TextAreaSizeRequest(answer) => self.write(answer(window(self.size)).into_bytes()),
                Event::ClipboardStore(_, text) => self.copied = Some(text),
                Event::ChildExit(status) => {
                    self.exited = Some(status.code());
                    changed = true;
                }
                Event::Exit => {
                    self.exited.get_or_insert(None);
                    changed = true;
                }
                // the program never reads the clipboard by itself
                _ => {}
            }
        }
        changed
    }
    pub fn draw(&mut self, c: &mut Canvas, area: Rect, focused: bool) {
        const SIZE: f32 = 13.0;
        let cw = c.text_width_face(&"M".repeat(50), SIZE, Face::Mono) / 50.0;
        let ch = (SIZE * 1.38).round();
        let (cols, rows) = (((area.w / cw) as usize).max(20), ((area.h / ch) as usize).max(5));
        if cols != self.size.cols || rows != self.size.rows {
            self.size = Size { cols, rows };
            self.term.lock().resize(self.size);
            let _ = self.tx.send(Msg::Resize(window(self.size)));
        }
        (self.area, self.cell) = (area, (cw, ch));
        let blank = Shown { c: ' ', fg: [0; 4], bg: None, flags: Flags::empty() };
        let mut grid = vec![vec![blank; cols]; rows];
        let cursor = {
            let t = self.term.lock();
            let content = t.renderable_content();
            let offset = content.display_offset as i32;
            for cell in content.display_iter {
                let (row, col) = (cell.point.line.0 + offset, cell.point.column.0);
                if row < 0 || row as usize >= rows || col >= cols {
                    continue;
                }
                let f = cell.flags;
                let bold = f.contains(Flags::BOLD);
                let mut fg = rgb(cell.fg, content.colors, bold);
                let mut bg = (cell.bg != Color::Named(NamedColor::Background)).then(|| rgb(cell.bg, content.colors, false));
                if f.contains(Flags::INVERSE) {
                    let back = bg.unwrap_or([BACKGROUND[0], BACKGROUND[1], BACKGROUND[2]]);
                    (fg, bg) = (back, Some(fg));
                }
                if content.selection.is_some_and(|s| s.contains(cell.point)) {
                    bg = Some([112, 82, 66]);
                }
                let alpha = if f.contains(Flags::HIDDEN) { 0 } else if f.contains(Flags::DIM) { 150 } else { 255 };
                grid[row as usize][col] = Shown { c: cell.c, fg: [fg[0], fg[1], fg[2], alpha], bg: bg.map(|b| [b[0], b[1], b[2], 255]), flags: f };
            }
            let at = content.cursor.point;
            (t.mode().contains(TermMode::SHOW_CURSOR) && offset == 0).then_some((at.line.0.max(0) as usize, at.column.0))
        };
        for (row, line) in grid.iter().enumerate() {
            let y = area.y + row as f32 * ch;
            let mut col = 0;
            while col < cols {
                let Some(bg) = line[col].bg else {
                    col += 1;
                    continue;
                };
                let end = (col..cols).find(|&k| line[k].bg != Some(bg)).unwrap_or(cols);
                c.fill_rrect(Rect::new(area.x + col as f32 * cw, y, (end - col) as f32 * cw + 0.5, ch), 0.0, bg);
                col = end;
            }
            let mut col = 0;
            while col < cols {
                let s = line[col];
                let x = area.x + col as f32 * cw;
                let face = Face::Mono;
                if s.c.is_ascii_graphic() {
                    // a run of the same look is drawn in one go
                    let mut run = String::new();
                    let mut k = col;
                    while k < cols && line[k].c.is_ascii() && !line[k].c.is_ascii_control() && line[k].fg == s.fg && line[k].flags == s.flags {
                        run.push(line[k].c);
                        k += 1;
                    }
                    let words = run.trim_end();
                    c.text_face(x, y + ch * 0.74, words, SIZE, face, s.fg);
                    if s.flags.contains(Flags::BOLD) {
                        c.text_face(x + 0.5, y + ch * 0.74, words, SIZE, face, s.fg);
                    }
                    if s.flags.intersects(Flags::ALL_UNDERLINES) {
                        c.fill_rrect(Rect::new(x, y + ch - 2.0, (k - col) as f32 * cw, 1.0), 0.0, s.fg);
                    }
                    if s.flags.contains(Flags::STRIKEOUT) {
                        c.fill_rrect(Rect::new(x, y + ch / 2.0, (k - col) as f32 * cw, 1.0), 0.0, s.fg);
                    }
                    col = k;
                    continue;
                }
                if s.c != ' ' && !s.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    let wide = if s.flags.contains(Flags::WIDE_CHAR) { 2.0 } else { 1.0 };
                    if !shape(c, s.c, Rect::new(x, y, cw * wide, ch), s.fg) {
                        c.text_face(x, y + ch * 0.74, &s.c.to_string(), SIZE, face, s.fg);
                    }
                }
                col += 1;
            }
        }
        if let Some((row, col)) = cursor.filter(|(r, k)| *r < rows && *k < cols) {
            let r = Rect::new(area.x + col as f32 * cw, area.y + row as f32 * ch, cw, ch);
            if focused {
                c.fill_rrect(r, 1.0, [240, 150, 110, 170]);
            } else {
                c.stroke_rrect(r.inset(0.5), 1.0, 1.0, [240, 150, 110, 200]);
            }
        }
    }
}
fn window(s: Size) -> WindowSize {
    WindowSize { num_lines: s.rows as u16, num_cols: s.cols as u16, cell_width: 8, cell_height: 17 }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A program that asks for the mouse is told where it was clicked; Shift keeps the click for selecting.
    #[test]
    fn clicks_reach_a_program_that_asks_for_the_mouse() {
        // asks for clicks and drags in the modern form, then shows what it is sent
        let script = "stty raw -echo; printf '\\033[?1002h\\033[?1006hready'; exec cat -v";
        let argv = ["sh".to_string(), "-c".into(), script.into()];
        let mut t = Terminal::spawn(&argv, &std::env::temp_dir(), &[], 80, 24).unwrap();
        let mut c = Canvas::new(700, 460);
        let wait = |t: &mut Terminal, has: &str| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !t.screen().contains(has) {
                assert!(std::time::Instant::now() < end, "no {has:?} in {:?}", t.screen());
                std::thread::sleep(std::time::Duration::from_millis(10));
                t.poll();
            }
        };
        wait(&mut t, "ready");
        t.draw(&mut c, Rect::new(0.0, 0.0, 700.0, 460.0), true);
        let (w, h) = t.cell;
        let at = |col: f32, row: f32| (w * (col + 0.5), h * (row + 0.5));
        let (x, y) = at(7.0, 3.0);
        assert!(t.pointer_down(x, y, Mods::default()));
        t.pointer_moved(x + 1.0, y);
        let (x2, y2) = at(9.0, 3.0);
        t.pointer_moved(x2, y2);
        t.pointer_up(x2, y2);
        t.wheel(1, x2, y2, Mods::default());
        // one report for the press, one for the new character, one for letting go, one for the wheel
        wait(&mut t, "^[[<0;8;4M^[[<32;10;4M^[[<0;10;4m^[[<65;10;4M");
        // no button held: this program did not ask for mere movement
        t.pointer_moved(x, y);
        assert!(!t.pointer_down(x, y, Mods { shift: true, ..Default::default() }), "Shift selects here");
        assert!(!t.screen().contains("^[[<35"));
    }
    #[test]
    fn keys_become_what_programs_expect() {
        let none = Mods::default();
        let ctrl = Mods { ctrl: true, ..none };
        let shift = Mods { shift: true, ..none };
        let e = |k, m| encode(k, m, false).unwrap();
        assert_eq!(e(Key::Char('é'), none), "é".as_bytes());
        assert_eq!(e(Key::Char('c'), ctrl), [3]);
        assert_eq!(e(Key::Enter, none), b"\r");
        assert_eq!(e(Key::Enter, shift), b"\x1b\r");
        assert_eq!(e(Key::Tab, shift), b"\x1b[Z");
        assert_eq!(e(Key::Up, none), b"\x1b[A");
        assert_eq!(encode(Key::Up, none, true).unwrap(), b"\x1bOA");
        assert_eq!(e(Key::Left, ctrl), b"\x1b[1;5D");
        assert_eq!(e(Key::Delete, none), b"\x1b[3~");
        assert_eq!(e(Key::F(1), none), b"\x1bOP");
        assert_eq!(e(Key::F(12), none), b"\x1b[24~");
        assert_eq!(e(Key::Char('b'), Mods { alt: true, ..none }), b"\x1bb");
        assert_eq!(mouse_report(Pointer::Press, 4, 9, none, true), b"\x1b[<0;5;10M");
        assert_eq!(mouse_report(Pointer::Release, 4, 9, none, true), b"\x1b[<0;5;10m");
        assert_eq!(mouse_report(Pointer::Drag, 0, 0, ctrl, true), b"\x1b[<48;1;1M");
        assert_eq!(mouse_report(Pointer::WheelDown, 0, 0, none, true), b"\x1b[<65;1;1M");
        assert_eq!(mouse_report(Pointer::Release, 0, 500, none, false), [0x1b, b'[', b'M', 35, 33, 255]);
        assert_eq!(indexed(196), [255, 0, 0]);
        assert_eq!(indexed(232), [8, 8, 8]);
    }
}
