//! Everything the editor can be asked to do, by name: the command palette, menus and shortcuts end up here.
use crate::{App, Ask, Dialog, Focus, Mode, Side};
use glass_app::{Program, Request};
use glass_ui::edit::{Key, Mods};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    New,
    Open,
    OpenFolder,
    Save,
    SaveAs,
    SaveAll,
    Print,
    Close,
    CloseOthers,
    CloseAll,
    ReopenClosed,
    Quit,
    NextTab,
    PrevTab,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    SelectLine,
    DeleteLine,
    ToggleComment,
    MoveUp,
    MoveDown,
    CopyUp,
    CopyDown,
    CursorAbove,
    CursorBelow,
    NextOccurrence,
    AllOccurrences,
    Indent,
    Outdent,
    TrimWhitespace,
    JumpBracket,
    Find,
    Replace,
    FindNext,
    FindPrevious,
    ReplaceOne,
    ReplaceAll,
    SelectMatches,
    ToggleCase,
    ToggleWord,
    ToggleRegex,
    SearchFiles,
    QuickOpen,
    Palette,
    GotoLine,
    ToggleSidebar,
    Explorer,
    ToggleWrap,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Spaces2,
    Spaces4,
    Tabs,
    ToggleEol,
    Language,
    Preview,
    Terminal,
    NewFile,
    NewFolder,
    Rename,
    Delete,
    CopyPath,
    RevealInFiles,
    CollapseFolders,
}

pub struct Command {
    pub cmd: Cmd,
    pub title: &'static str,
    pub keys: &'static str,
}
const fn c(cmd: Cmd, title: &'static str, keys: &'static str) -> Command {
    Command { cmd, title, keys }
}
pub static COMMANDS: [Command; 68] = [
    c(Cmd::New, "File: New File", "Ctrl+N"),
    c(Cmd::Open, "File: Open File…", "Ctrl+O"),
    c(Cmd::OpenFolder, "File: Open Folder…", "Ctrl+K O"),
    c(Cmd::Save, "File: Save", "Ctrl+S"),
    c(Cmd::SaveAs, "File: Save As…", "Ctrl+Shift+S"),
    c(Cmd::SaveAll, "File: Save All", "Ctrl+K S"),
    c(Cmd::Print, "File: Print…", ""),
    c(Cmd::Close, "View: Close Tab", "Ctrl+W"),
    c(Cmd::CloseOthers, "View: Close Other Tabs", ""),
    c(Cmd::CloseAll, "View: Close All Tabs", "Ctrl+K W"),
    c(Cmd::ReopenClosed, "View: Reopen Closed Tab", "Ctrl+Shift+T"),
    c(Cmd::Quit, "File: Quit", "Ctrl+Q"),
    c(Cmd::NextTab, "View: Next Tab", "Ctrl+Tab"),
    c(Cmd::PrevTab, "View: Previous Tab", "Ctrl+Shift+Tab"),
    c(Cmd::Undo, "Edit: Undo", "Ctrl+Z"),
    c(Cmd::Redo, "Edit: Redo", "Ctrl+Y"),
    c(Cmd::Cut, "Edit: Cut", "Ctrl+X"),
    c(Cmd::Copy, "Edit: Copy", "Ctrl+C"),
    c(Cmd::Paste, "Edit: Paste", "Ctrl+V"),
    c(Cmd::SelectAll, "Selection: Select All", "Ctrl+A"),
    c(Cmd::SelectLine, "Selection: Select Line", "Ctrl+L"),
    c(Cmd::DeleteLine, "Line: Delete", "Ctrl+Shift+K"),
    c(Cmd::ToggleComment, "Line: Toggle Comment", "Ctrl+/"),
    c(Cmd::MoveUp, "Line: Move Up", "Alt+Up"),
    c(Cmd::MoveDown, "Line: Move Down", "Alt+Down"),
    c(Cmd::CopyUp, "Line: Copy Up", "Shift+Alt+Up"),
    c(Cmd::CopyDown, "Line: Copy Down", "Shift+Alt+Down"),
    c(Cmd::CursorAbove, "Selection: Add Cursor Above", "Ctrl+Alt+Up"),
    c(Cmd::CursorBelow, "Selection: Add Cursor Below", "Ctrl+Alt+Down"),
    c(Cmd::NextOccurrence, "Selection: Add Next Occurrence", "Ctrl+D"),
    c(Cmd::AllOccurrences, "Selection: Select All Occurrences", "Ctrl+Shift+L"),
    c(Cmd::Indent, "Line: Indent", "Ctrl+]"),
    c(Cmd::Outdent, "Line: Outdent", "Ctrl+["),
    c(Cmd::TrimWhitespace, "Line: Trim Trailing Whitespace", ""),
    c(Cmd::JumpBracket, "Go to Bracket", "Ctrl+Shift+\\"),
    c(Cmd::Find, "Find", "Ctrl+F"),
    c(Cmd::Replace, "Find and Replace", "Ctrl+H"),
    c(Cmd::FindNext, "Find Next", "F3"),
    c(Cmd::FindPrevious, "Find Previous", "Shift+F3"),
    c(Cmd::ReplaceOne, "Replace Next", "Ctrl+Shift+1"),
    c(Cmd::ReplaceAll, "Replace All", "Ctrl+Alt+Enter"),
    c(Cmd::SelectMatches, "Select All Find Matches", "Alt+Enter"),
    c(Cmd::ToggleCase, "Find: Match Case", "Alt+C"),
    c(Cmd::ToggleWord, "Find: Whole Word", "Alt+W"),
    c(Cmd::ToggleRegex, "Find: Regular Expression", "Alt+R"),
    c(Cmd::SearchFiles, "Search: Find in Files", "Ctrl+Shift+F"),
    c(Cmd::QuickOpen, "Go to File…", "Ctrl+P"),
    c(Cmd::Palette, "Show All Commands", "Ctrl+Shift+P"),
    c(Cmd::GotoLine, "Go to Line…", "Ctrl+G"),
    c(Cmd::ToggleSidebar, "View: Toggle Side Bar", "Ctrl+B"),
    c(Cmd::Explorer, "View: Explorer", "Ctrl+Shift+E"),
    c(Cmd::ToggleWrap, "View: Toggle Word Wrap", "Alt+Z"),
    c(Cmd::ZoomIn, "View: Larger Text", "Ctrl+="),
    c(Cmd::ZoomOut, "View: Smaller Text", "Ctrl+-"),
    c(Cmd::ZoomReset, "View: Reset Text Size", "Ctrl+0"),
    c(Cmd::Spaces2, "Indent Using 2 Spaces", ""),
    c(Cmd::Spaces4, "Indent Using 4 Spaces", ""),
    c(Cmd::Tabs, "Indent Using Tabs", ""),
    c(Cmd::ToggleEol, "Change Line Endings (LF / CRLF)", ""),
    c(Cmd::Language, "Change Language Mode…", ""),
    c(Cmd::Preview, "Markdown: Open Preview", "Ctrl+Shift+V"),
    c(Cmd::Terminal, "Terminal: Open Here", "Ctrl+`"),
    c(Cmd::NewFile, "Explorer: New File…", ""),
    c(Cmd::NewFolder, "Explorer: New Folder…", ""),
    c(Cmd::Rename, "Explorer: Rename…", "F2"),
    c(Cmd::Delete, "Explorer: Move to Trash", "Delete"),
    c(Cmd::CopyPath, "File: Copy Path", ""),
    c(Cmd::RevealInFiles, "File: Show in Files", ""),
];
pub fn title(cmd: Cmd) -> (&'static str, &'static str) {
    COMMANDS.iter().find(|c| c.cmd == cmd).map_or(("Collapse All Folders", ""), |c| (c.title, c.keys))
}

/// The terminal to open: $TERMINAL, else the first of the usual ones installed.
fn terminal() -> Option<String> {
    if let Ok(t) = std::env::var("TERMINAL") {
        if !t.is_empty() {
            return Some(t);
        }
    }
    let path = std::env::var("PATH").unwrap_or_default();
    ["kitty", "foot", "alacritty", "wezterm", "ghostty", "konsole", "gnome-terminal", "xfce4-terminal", "xterm"].iter().find(|t| path.split(':').any(|d| PathBuf::from(d).join(t).is_file())).map(|t| t.to_string())
}

impl App {
    /// The path a file command is about: the menu's or the tree's selection, else the open file.
    fn subject(&self, target: Option<PathBuf>) -> Option<PathBuf> {
        target.or_else(|| self.tree_selected.clone().filter(|_| self.focus == Focus::Tree)).or_else(|| self.tab().and_then(|t| t.path.clone()))
    }
    /// Open the print window for the text in front: the file itself when saved, otherwise a copy of what is on screen.
    fn print(&mut self) {
        let Some(t) = self.tab() else { return };
        let file = match &t.path {
            Some(p) if !t.is_dirty() => p.clone(),
            _ => {
                let copy = glass_ui::settings::cache_dir().join("print").join(std::path::Path::new(&t.name()).file_name().unwrap_or_else(|| "document.txt".as_ref()));
                let written = std::fs::create_dir_all(copy.parent().unwrap_or(&copy)).and_then(|_| std::fs::write(&copy, t.ed.file_text()));
                if let Err(e) = written {
                    return self.say(&format!("Could not prepare printing: {e}"));
                }
                copy
            }
        };
        self.requests.push(Request::Spawn(vec![glass_ui::beside_program("glass-print"), file.display().to_string()]));
    }
    pub fn run(&mut self, cmd: Cmd) {
        self.run_on(cmd, None)
    }
    pub fn run_on(&mut self, cmd: Cmd, target: Option<PathBuf>) {
        let ctrl = Mods { ctrl: true, ..Default::default() };
        let id = self.tab().map(|t| t.id);
        // editing commands are the keys' commands
        let key = |k: Key, m: Mods| Some((k, m));
        let alt = Mods { alt: true, ..Default::default() };
        let editing = match cmd {
            Cmd::Undo => key(Key::Char('z'), ctrl),
            Cmd::Redo => key(Key::Char('y'), ctrl),
            Cmd::Cut => key(Key::Char('x'), ctrl),
            Cmd::Copy => key(Key::Char('c'), ctrl),
            Cmd::Paste => key(Key::Char('v'), ctrl),
            Cmd::SelectAll => key(Key::Char('a'), ctrl),
            Cmd::SelectLine => key(Key::Char('l'), ctrl),
            Cmd::DeleteLine => key(Key::Char('k'), Mods { shift: true, ..ctrl }),
            Cmd::ToggleComment => key(Key::Char('/'), ctrl),
            Cmd::MoveUp => key(Key::Up, alt),
            Cmd::MoveDown => key(Key::Down, alt),
            Cmd::CopyUp => key(Key::Up, Mods { shift: true, ..alt }),
            Cmd::CopyDown => key(Key::Down, Mods { shift: true, ..alt }),
            Cmd::CursorAbove => key(Key::Up, Mods { ctrl: true, ..alt }),
            Cmd::CursorBelow => key(Key::Down, Mods { ctrl: true, ..alt }),
            Cmd::NextOccurrence => key(Key::Char('d'), ctrl),
            Cmd::AllOccurrences => key(Key::Char('l'), Mods { shift: true, ..ctrl }),
            Cmd::Indent => key(Key::Char(']'), ctrl),
            Cmd::Outdent => key(Key::Char('['), ctrl),
            _ => None,
        };
        if let Some((k, m)) = editing {
            self.focus = Focus::Text;
            return self.text_key(k, m);
        }
        match cmd {
            Cmd::New => self.new_file(),
            Cmd::Open => self.choose_path(Mode::Open, false),
            Cmd::OpenFolder => self.choose_path(Mode::Open, true),
            Cmd::Print => self.print(),
            Cmd::Save => {
                if let Some(id) = id {
                    self.save(id);
                }
            }
            Cmd::SaveAs => {
                if let Some(id) = id {
                    self.choose_path(Mode::SaveAs(id), false);
                }
            }
            Cmd::SaveAll => self.save_all(),
            Cmd::Close => {
                let i = target.and_then(|p| self.tabs.iter().position(|t| t.path.as_ref() == Some(&p))).unwrap_or(self.active);
                if self.tabs.is_empty() {
                    self.requests.push(Request::Quit);
                } else {
                    self.close_tab(i);
                }
            }
            Cmd::CloseOthers | Cmd::CloseAll => {
                let keep = if cmd == Cmd::CloseOthers { target.and_then(|p| self.tabs.iter().find(|t| t.path.as_ref() == Some(&p)).map(|t| t.id)).or(id) } else { None };
                // saved tabs close; ones with unsaved work are asked about one at a time
                let mut i = 0;
                while i < self.tabs.len() {
                    if Some(self.tabs[i].id) == keep {
                        i += 1;
                        continue;
                    }
                    if self.tabs[i].is_dirty() {
                        self.close_tab(i);
                        break;
                    }
                    self.close_tab(i);
                }
            }
            Cmd::ReopenClosed => self.reopen_closed(),
            Cmd::Quit => {
                if Program::close(self) {
                    self.requests.push(Request::Quit);
                }
            }
            Cmd::NextTab | Cmd::PrevTab => {
                let n = self.tabs.len();
                if n > 0 {
                    self.activate((self.active + if cmd == Cmd::NextTab { 1 } else { n - 1 }) % n);
                }
            }
            Cmd::TrimWhitespace => {
                if let Some(t) = self.tab_mut().filter(|t| t.read_only.is_none()) {
                    t.ed.trim_line_ends();
                }
            }
            Cmd::JumpBracket => {
                if let Some(t) = self.tab_mut() {
                    if let Some((near, other)) = t.ed.matching_bracket(t.ed.head()) {
                        // after a closer, before an opener
                        let at = if other > near { other + 1 } else { other };
                        t.ed.select(at, at);
                        t.follow = true;
                    }
                }
            }
            Cmd::Find => self.open_find(false),
            Cmd::Replace => self.open_find(true),
            Cmd::FindNext => self.find_step(false),
            Cmd::FindPrevious => self.find_step(true),
            Cmd::ReplaceOne => self.replace_one(),
            Cmd::ReplaceAll => self.replace_all(),
            Cmd::SelectMatches => self.select_all_matches(),
            Cmd::ToggleCase | Cmd::ToggleWord | Cmd::ToggleRegex => {
                if self.focus == Focus::Search {
                    let s = &mut self.search;
                    let flag = match cmd {
                        Cmd::ToggleCase => &mut s.case,
                        Cmd::ToggleWord => &mut s.word,
                        _ => &mut s.regex,
                    };
                    *flag = !*flag;
                    self.run_search();
                } else if let Some(f) = self.find.as_mut() {
                    let flag = match cmd {
                        Cmd::ToggleCase => &mut f.case,
                        Cmd::ToggleWord => &mut f.word,
                        _ => &mut f.regex,
                    };
                    *flag = !*flag;
                    self.refresh_matches();
                }
            }
            Cmd::SearchFiles => self.open_search(),
            Cmd::QuickOpen => self.open_palette(Mode::Files),
            Cmd::Palette => self.open_commands(),
            Cmd::GotoLine => {
                self.open_palette(Mode::Files);
                self.set_input(":");
            }
            Cmd::ToggleSidebar => {
                self.prefs.sidebar = !self.prefs.sidebar;
                if !self.prefs.sidebar && matches!(self.focus, Focus::Tree | Focus::Search) {
                    self.focus = Focus::Text;
                }
                self.save_prefs();
            }
            Cmd::Explorer => {
                self.prefs.sidebar = true;
                self.side = Side::Explorer;
                if self.root.is_none() {
                    if let Some(b) = self.base() {
                        self.open_folder(&b);
                    }
                }
                self.focus = Focus::Tree;
            }
            Cmd::ToggleWrap => {
                self.prefs.wrap = !self.prefs.wrap;
                for t in &mut self.tabs {
                    t.follow = true;
                    t.scroll.0 = 0.0;
                }
                self.save_prefs();
            }
            Cmd::ZoomIn | Cmd::ZoomOut | Cmd::ZoomReset => {
                let z = match cmd {
                    Cmd::ZoomIn => self.prefs.zoom + 0.1,
                    Cmd::ZoomOut => self.prefs.zoom - 0.1,
                    _ => 1.0,
                };
                let z = (z * 10.0).round().clamp(6.0, 26.0) / 10.0;
                for t in &mut self.tabs {
                    t.scroll.1 *= z / self.prefs.zoom;
                }
                self.prefs.zoom = z;
                self.save_prefs();
            }
            Cmd::Spaces2 | Cmd::Spaces4 | Cmd::Tabs => {
                if let Some(t) = self.tab_mut() {
                    t.ed.hard_tabs = cmd == Cmd::Tabs;
                    t.ed.tab_width = if cmd == Cmd::Spaces2 { 2 } else { 4 };
                }
            }
            Cmd::ToggleEol => {
                if let Some(t) = self.tab_mut().filter(|t| t.read_only.is_none()) {
                    t.ed.toggle_line_ends();
                }
            }
            Cmd::Language => self.open_palette(Mode::Language),
            Cmd::Preview if self.md.is_some() => self.cycle_view(),
            Cmd::Preview => match self.tab().and_then(|t| t.path.clone()) {
                Some(p) => {
                    // the Reader follows the file as it is saved
                    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("glass-reader"))).filter(|e| e.exists());
                    let prog = beside.map_or_else(|| "glass-reader".to_string(), |e| e.display().to_string());
                    self.requests.push(Request::Spawn(vec![prog, p.display().to_string()]));
                    if self.tab().is_some_and(|t| t.is_dirty()) {
                        self.say("The preview shows the saved file; it follows each save");
                    }
                }
                None => self.say("Save the file first to preview it"),
            },
            Cmd::Terminal => {
                let dir = self.target_folder(target.as_deref()).unwrap_or_else(|| crate::expand("~"));
                match terminal() {
                    // every terminal starts in the directory it is started from
                    Some(t) => self.requests.push(Request::Spawn(vec!["sh".into(), "-c".into(), "cd -- \"$1\" && exec \"$2\"".into(), "sh".into(), dir.display().to_string(), t])),
                    None => self.say("No terminal program is installed"),
                }
            }
            Cmd::NewFile | Cmd::NewFolder => match self.target_folder(target.as_deref()) {
                Some(d) => self.open_palette(if cmd == Cmd::NewFile { Mode::NewFile(d) } else { Mode::NewFolder(d) }),
                None => self.say("Open a folder first"),
            },
            Cmd::Rename => {
                if let Some(p) = self.subject(target) {
                    self.open_palette(Mode::Rename(p));
                }
            }
            Cmd::Delete => {
                if let Some(p) = self.subject(target).filter(|p| Some(p) != self.root.as_ref()) {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.dialog = Some(Dialog { ask: Ask::Delete(p), title: format!("Move {name} to the Trash?"), detail: "You can restore it from the Trash in Files.".into(), buttons: vec!["Move to Trash", "Cancel"], focused: 0 });
                }
            }
            Cmd::CopyPath => {
                if let Some(p) = self.subject(target) {
                    self.requests.push(Request::Copy(p.display().to_string()));
                    self.say("Path copied");
                }
            }
            Cmd::RevealInFiles => {
                if let Some(p) = self.subject(target) {
                    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("glass-files"))).filter(|e| e.exists());
                    let prog = beside.map_or_else(|| "glass-files".to_string(), |e| e.display().to_string());
                    self.requests.push(Request::Spawn(vec![prog, "--select".into(), p.display().to_string()]));
                }
            }
            Cmd::CollapseFolders => {
                self.expanded.clear();
                self.refresh_tree();
            }
            _ => {}
        }
        self.refresh_matches();
    }
}
