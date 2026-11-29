use glass_app::{Button, Program, Request};
use glass_editor::{App, Ask, Cmd, Focus, MdView, Mode, Side};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Settings};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const NONE: Mods = Mods { ctrl: false, shift: false, alt: false };
const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };
const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false };
const ALT: Mods = Mods { ctrl: false, shift: false, alt: true };
const CTRL_SHIFT: Mods = Mods { ctrl: true, shift: true, alt: false };

/// Tests that change the environment (the Trash location) take turns.
static ENV: Mutex<()> = Mutex::new(());

fn project(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("glass-editor-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let root = d.join("hello");
    for (f, text) in [
        ("src/main.rs", "//! A small program.\nuse std::collections::HashMap;\n\n/// Counts words.\nfn count(text: &str) -> HashMap<&str, usize> {\n    let mut map = HashMap::new();\n    for word in text.split_whitespace() {\n        *map.entry(word).or_insert(0) += 1;\n    }\n    map\n}\n\nfn main() {\n    let text = \"glass and more glass\";\n    for (word, n) in count(text) {\n        println!(\"{word}: {n}\"); // 42\n    }\n}\n"),
        ("src/menu.rs", "pub struct Menu {\n    pub items: Vec<String>,\n}\n"),
        ("README.md", "# Hello\n\nA **glass** project.\n"),
        ("Cargo.toml", "[package]\nname = \"hello\"\nversion = \"0.1.0\"\n"),
        ("target/junk.rs", "glass glass glass\n"),
    ] {
        let p = root.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    d
}

struct Ed {
    a: App,
    c: Canvas,
    root: PathBuf,
    base: PathBuf,
}
impl Ed {
    fn new(tag: &str) -> Ed {
        Ed::sized(tag, 1120, 740)
    }
    fn sized(tag: &str, w: u32, h: u32) -> Ed {
        let base = project(tag);
        let root = base.join("hello");
        let mut a = App::new(Some(base.join("editor.json")), Some(base.join("backups")));
        a.synchronous = true;
        let mut s = Settings::default();
        s.theme = 1;
        s.opaque = true;
        a.theme(&s);
        let mut e = Ed { a, c: Canvas::new(w, h), root, base };
        e.draw();
        e
    }
    fn draw(&mut self) {
        self.a.render(&mut self.c);
    }
    fn key(&mut self, k: Key, m: Mods) {
        self.a.key(k, m);
        self.draw();
    }
    fn ctrl(&mut self, c: char) {
        self.key(Key::Char(c), CTRL);
    }
    fn typed(&mut self, s: &str) {
        for c in s.chars() {
            self.key(if c == '\n' { Key::Enter } else { Key::Char(c) }, NONE);
        }
    }
    fn click_at(&mut self, x: f32, y: f32, button: Button, m: Mods) {
        self.a.pointer_move(x, y);
        self.draw();
        self.a.press(button, x, y, m);
        self.a.release(button, x, y);
        self.draw();
    }
    fn click(&mut self, name: &str) {
        let r = self.a.control(name).unwrap_or_else(|| panic!("no control {name}"));
        self.click_at(r.x + r.w / 2.0, r.y + r.h / 2.0, Button::Left, NONE);
    }
    fn node(&self, rel: &str) -> String {
        let p = self.root.join(rel);
        let i = self.a.tree.iter().position(|r| r.path == p).unwrap_or_else(|| panic!("{rel} not in the tree"));
        format!("node:{i}")
    }
    fn text(&self) -> &str {
        self.a.tab().unwrap().ed.text()
    }
    fn name(&self) -> String {
        self.a.tab().unwrap().name()
    }
    fn disk(&self, rel: &str) -> String {
        std::fs::read_to_string(self.root.join(rel)).unwrap()
    }
    fn offset(&self, needle: &str) -> usize {
        self.text().find(needle).unwrap_or_else(|| panic!("{needle} not in the text"))
    }
    fn shot(&self, name: &str) {
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            self.c.save_png(&Path::new(&dir).join(name)).unwrap();
        }
    }
}

#[test]
fn tree_tabs_editing_and_saving() {
    let mut e = Ed::new("basic");
    e.shot("90-editor-empty.png");
    let root = e.root.clone();
    e.a.open(&root);
    e.draw();
    // folders first, build output and .git not special-cased away in the tree
    let names: Vec<String> = e.a.tree.iter().map(|r| r.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["src", "target", "Cargo.toml", "README.md"]);
    let src = e.node("src");
    e.click(&src);
    let main = e.node("src/main.rs");
    e.click(&main);
    assert_eq!(e.name(), "main.rs");
    assert_eq!(e.a.tab().unwrap().lang.name, "Rust");
    assert_eq!(e.a.title(), "main.rs — Editor");
    e.shot("91-editor-rust.png");
    // click into the text and type
    let at = e.offset("fn main() {") + "fn main() {".len();
    let (x, y) = e.a.point_of(at);
    e.click_at(x + 1.0, y, Button::Left, NONE);
    assert_eq!(e.a.tab().unwrap().ed.head(), at);
    e.typed("\nlet shout = \"hi\";");
    assert!(e.text().contains("fn main() {\n    let shout = \"hi\";\n"), "{}", e.text());
    assert!(e.a.title().starts_with("● "));
    assert!(!e.disk("src/main.rs").contains("shout"));
    e.ctrl('s');
    assert!(e.disk("src/main.rs").contains("shout") && !e.a.tab().unwrap().is_dirty());
    // double click selects a word; the margin selects lines
    let w = e.offset("println");
    let (x, y) = e.a.point_of(w + 2);
    e.click_at(x, y, Button::Left, NONE);
    e.click_at(x, y, Button::Left, NONE);
    assert_eq!(&e.text()[e.a.tab().unwrap().ed.primary().range()], "println");
    let area = e.a.editor_area();
    e.click_at(area.x + 8.0, y, Button::Left, NONE);
    assert!(e.text()[e.a.tab().unwrap().ed.primary().range()].trim_start().starts_with("println"));
    // a second tab; switching and closing
    let menu = e.node("src/menu.rs");
    e.click(&menu);
    assert_eq!(e.a.tabs.len(), 2);
    e.key(Key::Tab, CTRL);
    assert_eq!(e.name(), "main.rs");
    e.key(Key::Char('2'), ALT);
    assert_eq!(e.name(), "menu.rs");
    e.ctrl('w');
    assert_eq!((e.a.tabs.len(), e.name()), (1, "main.rs".to_string()));
    e.key(Key::Char('T'), CTRL_SHIFT);
    assert_eq!(e.name(), "menu.rs", "reopened");
    // closing unsaved work asks
    e.key(Key::End, CTRL);
    e.typed("// more\n");
    e.ctrl('w');
    assert!(matches!(e.a.dialog.as_ref().map(|d| &d.ask), Some(Ask::Close(_))));
    e.shot("92-editor-save-question.png");
    e.key(Key::Escape, NONE);
    assert!(e.a.dialog.is_none() && e.a.tabs.len() == 2);
    assert!(!e.a.close(), "the window does not close over unsaved work");
    e.key(Key::Escape, NONE);
    e.ctrl('w');
    e.click("dlg:Don't Save");
    assert_eq!(e.a.tabs.len(), 1);
    assert!(!e.disk("src/menu.rs").contains("more"));
    // Ctrl+Z reaches back to the saved text
    e.key(Key::End, CTRL);
    e.typed("x");
    e.ctrl('z');
    assert!(!e.a.tab().unwrap().is_dirty());
    assert!(e.a.close(), "nothing unsaved: closes");
}

#[test]
fn quick_open_palette_find_replace_and_search() {
    let mut e = Ed::new("find");
    let root = e.root.clone();
    e.a.open(&root);
    e.draw();
    e.ctrl('p');
    assert!(e.a.palette.as_ref().is_some_and(|p| p.mode == Mode::Files));
    e.typed("main");
    let first = &e.a.palette.as_ref().unwrap().items[0];
    assert_eq!((first.label.as_str(), first.detail.as_str()), ("main.rs", "src"));
    assert!(!e.a.palette.as_ref().unwrap().items.iter().any(|i| i.detail.contains("target")), "build output is not offered");
    e.shot("93-editor-quick-open.png");
    e.key(Key::Enter, NONE);
    assert!(e.a.palette.is_none() && e.name() == "main.rs");
    // go to line
    e.ctrl('g');
    e.typed("14:5");
    e.key(Key::Enter, NONE);
    assert_eq!(e.a.tab().unwrap().ed.position(e.a.tab().unwrap().ed.head()), (13, 4));
    // command palette
    e.key(Key::Char('P'), CTRL_SHIFT);
    e.typed("word wrap");
    assert_eq!(e.a.palette.as_ref().unwrap().items[0].label, "View: Toggle Word Wrap");
    e.shot("94-editor-commands.png");
    e.key(Key::Enter, NONE);
    assert!(e.a.prefs.wrap);
    e.key(Key::Char('z'), ALT);
    assert!(!e.a.prefs.wrap);
    // multiple cursors: select the next occurrences and type over them
    let at = e.offset("map = ");
    e.a.tab_mut().unwrap().ed.select(at, at);
    for _ in 0..3 {
        e.ctrl('d');
    }
    assert_eq!(e.a.tab().unwrap().ed.selections().len(), 3);
    e.typed("words");
    assert!(e.text().contains("let mut words = ") && e.text().contains("*words.entry") && e.text().contains("\n    words\n"), "{}", e.text());
    e.shot("95-editor-multi-cursor.png");
    e.key(Key::Escape, NONE);
    e.ctrl('z');
    assert!(!e.text().contains("words ="));
    // find: starts from the selection, counts, steps and wraps
    e.a.tab_mut().unwrap().ed.select(0, 0);
    e.ctrl('f');
    assert_eq!(e.a.focus, Focus::Find);
    e.typed("word");
    assert_eq!(e.a.find.as_ref().unwrap().matches.len(), 5);
    assert_eq!(e.a.current_match(), Some(0));
    e.key(Key::Enter, NONE);
    assert_eq!(e.a.current_match(), Some(1));
    e.key(Key::Enter, SHIFT);
    e.key(Key::Enter, SHIFT);
    assert_eq!(e.a.current_match(), Some(4), "wraps backwards");
    e.key(Key::Char('w'), ALT);
    assert_eq!(e.a.find.as_ref().unwrap().matches.len(), 4, "whole words leave out `words`");
    // replace, with a pattern
    e.ctrl('h');
    assert!(e.a.find.as_ref().unwrap().replacing);
    e.key(Key::Char('r'), ALT);
    e.a.find.as_mut().unwrap().what = glass_editor::field(r"\b(w)ord\b");
    e.a.find.as_mut().unwrap().with = glass_editor::field("${1}");
    e.draw();
    e.shot("96-editor-replace.png");
    e.click("find:all");
    assert!(e.text().contains("for w in text.split_whitespace()") && !e.text().contains(" word "), "{}", e.text());
    e.key(Key::Escape, NONE);
    e.a.focus = Focus::Text;
    e.key(Key::Escape, NONE);
    e.ctrl('z');
    assert!(!e.a.tab().unwrap().is_dirty(), "replace all is one undo step");
    // search in files
    e.key(Key::Char('F'), CTRL_SHIFT);
    assert_eq!((e.a.side, e.a.focus), (Side::Search, Focus::Search));
    e.a.search.what = glass_editor::field("");
    e.typed("glass");
    e.key(Key::Enter, NONE);
    let files: Vec<String> = e.a.search.results.iter().map(|f| f.path.strip_prefix(&e.root).unwrap().display().to_string()).collect();
    assert_eq!(files, ["README.md", "src/main.rs"], "not the build output");
    e.shot("97-editor-search.png");
    e.click("shit:0:0");
    assert_eq!(e.name(), "README.md");
    assert_eq!(&e.text()[e.a.tab().unwrap().ed.primary().range()], "glass");
    e.click("sfile:0");
    assert!(e.a.control("shit:0:0").is_none(), "folded");
    // Ctrl+B hides the side bar
    e.a.focus = Focus::Text;
    let wide = e.a.editor_area().w;
    e.ctrl('b');
    assert!(e.a.editor_area().w > wide && e.a.control("sidebar").is_some());
    e.click("sidebar");
    assert_eq!(e.a.editor_area().w, wide);
}

#[test]
fn naming_files_and_changes_from_outside() {
    let _env = ENV.lock().unwrap_or_else(|p| p.into_inner());
    let mut e = Ed::new("files");
    unsafe { std::env::set_var("XDG_DATA_HOME", e.base.join("data")) };
    let root = e.root.clone();
    e.a.open(&root);
    e.draw();
    // a new untitled file is named when first saved
    e.ctrl('n');
    e.typed("print('hi')\n");
    e.ctrl('s');
    assert!(e.a.palette.as_ref().is_some_and(|p| matches!(p.mode, Mode::SaveAs(_))));
    let target = e.root.join("scripts/hi.py");
    e.a.palette.as_mut().unwrap().input = glass_editor::field(&target.display().to_string());
    let end = target.display().to_string().len();
    e.a.palette.as_mut().unwrap().input.select(end, end);
    e.a.refresh_palette();
    e.key(Key::Enter, NONE);
    assert_eq!(e.disk("scripts/hi.py"), "print('hi')\n");
    assert_eq!((e.name().as_str(), e.a.tab().unwrap().lang.name), ("hi.py", "Python"));
    // open by path, with completion
    e.ctrl('o');
    let typed = format!("{}/READ", e.root.display());
    e.a.palette.as_mut().unwrap().input = glass_editor::field(&typed);
    e.a.palette.as_mut().unwrap().input.select(typed.len(), typed.len());
    e.a.refresh_palette();
    e.draw();
    e.shot("98-editor-open-path.png");
    e.key(Key::Enter, NONE);
    assert_eq!(e.name(), "README.md");
    // another program changes the open file: reloaded when there is nothing unsaved
    std::thread::sleep(std::time::Duration::from_millis(30));
    std::fs::write(e.root.join("README.md"), "# Changed elsewhere\n").unwrap();
    e.a.focus(true);
    assert_eq!(e.text(), "# Changed elsewhere\n");
    assert!(!e.a.tab().unwrap().is_dirty());
    // with unsaved changes it is a conflict, and saving asks first
    e.typed("mine ");
    std::fs::write(e.root.join("README.md"), "# Theirs, longer than before\n").unwrap();
    e.a.focus(true);
    assert!(e.a.tab().unwrap().conflict && e.text().contains("mine"));
    e.ctrl('s');
    assert!(matches!(e.a.dialog.as_ref().map(|d| &d.ask), Some(Ask::Overwrite(_))));
    e.key(Key::Enter, NONE);
    assert_eq!(e.disk("README.md"), "# Theirs, longer than before\n", "Cancel is the default");
    e.ctrl('s');
    e.click("dlg:Overwrite");
    assert!(e.disk("README.md").starts_with("mine "));
    // line endings are kept, and changing them is a change
    std::fs::write(e.root.join("dos.txt"), "a\r\nb\r\n").unwrap();
    let dos = e.root.join("dos.txt");
    e.a.open(&dos);
    e.draw();
    e.key(Key::End, NONE);
    e.typed("!");
    e.ctrl('s');
    assert_eq!(e.disk("dos.txt"), "a!\r\nb\r\n");
    e.click("st:eol");
    assert!(e.a.tab().unwrap().is_dirty());
    e.ctrl('s');
    assert_eq!(e.disk("dos.txt"), "a!\nb\n");
    // binary files are refused; non-UTF-8 files open for reading only
    std::fs::write(e.root.join("blob.bin"), [0u8, 1, 2]).unwrap();
    std::fs::write(e.root.join("latin.txt"), [b'c', b'a', 0xe9, b'\n']).unwrap();
    let before = e.a.tabs.len();
    let (blob, latin) = (e.root.join("blob.bin"), e.root.join("latin.txt"));
    e.a.open(&blob);
    assert_eq!(e.a.tabs.len(), before);
    e.a.open(&latin);
    e.draw();
    e.typed("zz");
    e.ctrl('v');
    e.a.paste(Some("pasted".into()));
    e.ctrl('s');
    assert!(!e.a.tab().unwrap().is_dirty());
    assert_eq!(std::fs::read(&latin).unwrap(), [b'c', b'a', 0xe9, b'\n'], "untouched");
    // the tree: new file, rename, delete to the Trash
    e.a.run_on(Cmd::NewFile, Some(e.root.join("src")));
    e.draw();
    e.typed("util/math.rs");
    e.key(Key::Enter, NONE);
    assert_eq!(e.name(), "math.rs");
    e.typed("pub fn one() {}");
    e.ctrl('s');
    e.a.run_on(Cmd::Rename, Some(e.root.join("src/util/math.rs")));
    e.draw();
    e.typed("numbers");
    e.key(Key::Enter, NONE);
    assert_eq!(e.name(), "numbers.rs", "the open tab follows the rename");
    assert!(e.root.join("src/util/numbers.rs").exists());
    e.a.run_on(Cmd::NewFile, Some(e.root.clone()));
    e.typed("../escape");
    e.key(Key::Enter, NONE);
    assert!(!e.base.join("escape").exists(), "names stay inside the folder");
    let row = e.node("src/util/numbers.rs");
    let r = e.a.control(&row).unwrap();
    e.click_at(r.x + 40.0, r.y + 8.0, Button::Right, NONE);
    e.shot("99-editor-tree-menu.png");
    let delete = e.a.menu.as_ref().unwrap().items.iter().position(|&c| c == Cmd::Delete).unwrap();
    e.click(&format!("menu:{delete}"));
    assert!(matches!(e.a.dialog.as_ref().map(|d| &d.ask), Some(Ask::Delete(_))));
    e.key(Key::Enter, NONE);
    assert!(!e.root.join("src/util/numbers.rs").exists());
    assert!(e.base.join("data/Trash/files/numbers.rs").exists(), "it is in the Trash");
    assert!(!e.a.tabs.iter().any(|t| t.name() == "numbers.rs"));
}

#[test]
fn unsaved_text_survives_a_crash() {
    let mut e = Ed::new("backup");
    let main = e.root.join("src/main.rs");
    e.a.open(&main);
    e.draw();
    e.typed("// unsaved work\n");
    e.ctrl('n');
    e.typed("scratch");
    e.a.write_backups();
    let dir = e.base.join("backups");
    let files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).collect();
    assert_eq!(files.len(), 2);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o077, 0, "private");
    // an editor still running keeps its backups to itself
    let live = App::new(None, Some(dir.clone())).restore_backups();
    assert_eq!(live, 2, "our own process id counts as restorable");
    // as if that editor had died: another one brings the text back
    e.a.write_backups();
    for (k, f) in std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).enumerate() {
        std::fs::rename(&f, dir.join(format!("999999999-{k}.json"))).unwrap();
    }
    let mut next = App::new(None, Some(dir.clone()));
    assert_eq!(next.restore_backups(), 2);
    let texts: Vec<(String, String, bool)> = next.tabs.iter().map(|t| (t.name(), t.ed.text().to_string(), t.is_dirty())).collect();
    assert!(texts.iter().any(|t| t.0 == "main.rs" && t.1.starts_with("// unsaved work") && t.2), "{texts:?}");
    assert!(texts.iter().any(|t| t.0 == "Untitled-1" && t.1 == "scratch"), "{texts:?}");
    // undo returns to what is on disk
    let i = next.tabs.iter().position(|t| t.name() == "main.rs").unwrap();
    next.tabs[i].ed.undo();
    assert!(!next.tabs[i].is_dirty() && next.tabs[i].ed.text().starts_with("//! A small program."));
    // discarding on quit removes them
    assert!(!next.close());
    next.answer("Don't Save");
    assert!(next.requests().contains(&Request::Quit));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn clipboard_wrap_zoom_light_and_small_windows() {
    let mut e = Ed::new("misc");
    let long = e.root.join("long.md");
    std::fs::write(&long, format!("# Wrapping\n\n{}\n\n漢字 and\ttabs\n", "A long line of prose that has to wrap when asked. ".repeat(8))).unwrap();
    let root = e.root.clone();
    e.a.open(&root);
    e.a.open(&long);
    e.draw();
    // copy a whole line, paste it above itself
    e.ctrl('c');
    let copied = e.a.requests();
    assert_eq!(copied, vec![Request::Copy("# Wrapping\n".into())]);
    e.ctrl('v');
    assert_eq!(e.a.requests(), vec![Request::Paste]);
    e.a.paste(Some("# Wrapping\n".into()));
    assert!(e.text().starts_with("# Wrapping\n# Wrapping\n"));
    e.ctrl('z');
    e.key(Key::Char('z'), ALT);
    assert!(e.a.tab().unwrap().row_count() > e.a.tab().unwrap().ed.line_count());
    let mut s = Settings::default();
    s.theme = 0;
    s.opaque = true;
    e.a.theme(&s);
    e.draw();
    e.shot("100-editor-light-wrap.png");
    for _ in 0..4 {
        e.ctrl('=');
    }
    assert!((e.a.prefs.zoom - 1.4).abs() < 0.01);
    e.ctrl('0');
    // Markdown preview goes to the Reader
    e.a.requests();
    e.key(Key::Char('V'), CTRL_SHIFT);
    assert!(matches!(e.a.requests().as_slice(), [Request::Spawn(a)] if a[0].ends_with("glass-reader") && a[1].ends_with("long.md")));
    // very small windows draw and accept input
    for (w, h) in [(1, 1), (90, 60), (300, 200), (700, 420)] {
        let mut s = Ed::sized(&format!("small{w}"), w, h);
        let r = s.root.clone();
        s.a.open(&r);
        s.a.open(&r.join("src/main.rs"));
        for m in [Cmd::Find, Cmd::Replace, Cmd::Palette] {
            s.a.run(m);
            s.draw();
            s.a.wheel(3.0, 0.0, NONE);
        }
        if w == 700 {
            s.shot("101-editor-narrow.png");
        }
    }
}

/// Random keys and pointer input must never panic or lose the undo history's consistency.
#[test]
fn random_input_does_not_break_anything() {
    let _env = ENV.lock().unwrap_or_else(|p| p.into_inner());
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut e = Ed::sized("random", 900, 560);
    unsafe { std::env::set_var("XDG_DATA_HOME", e.base.join("data")) };
    let root = e.root.clone();
    e.a.open(&root);
    e.a.open(&root.join("src/main.rs"));
    let keys = [Key::Up, Key::Down, Key::Left, Key::Right, Key::Home, Key::End, Key::PageUp, Key::PageDown, Key::Enter, Key::Backspace, Key::Delete, Key::Escape, Key::Tab, Key::F(1), Key::F(2), Key::F(3)];
    let chars: Vec<char> = "abcdefghklmnopstuvwxyz0123456789 =-+(){}[]\"'/\\|`:>é漢".chars().collect();
    for step in 0..9000 {
        match rnd(12) {
            0..=3 => {
                let m = Mods { ctrl: rnd(4) == 0, shift: rnd(4) == 0, alt: rnd(6) == 0 };
                e.a.key(keys[rnd(keys.len())], m);
            }
            4..=7 => {
                let m = Mods { ctrl: rnd(5) == 0, shift: rnd(5) == 0, alt: rnd(8) == 0 };
                let c = chars[rnd(chars.len())];
                // saving over fixtures is fine; writing elsewhere on this computer is not
                if !(m.ctrl && matches!(c, 'o' | 's')) {
                    e.a.key(Key::Char(c), m);
                }
            }
            8 | 9 => {
                let (x, y) = (rnd(900) as f32, rnd(560) as f32);
                let b = [Button::Left, Button::Left, Button::Left, Button::Right, Button::Middle][rnd(5)];
                e.a.pointer_move(x, y);
                e.a.press(b, x, y, Mods { shift: rnd(5) == 0, alt: rnd(7) == 0, ctrl: false });
                if rnd(2) == 0 {
                    e.a.pointer_move(rnd(1000) as f32 - 50.0, rnd(700) as f32 - 50.0);
                }
                e.a.release(b, x, y);
            }
            10 => e.a.wheel(rnd(9) as f32 - 4.0, rnd(5) as f32 - 2.0, Mods { ctrl: rnd(10) == 0, ..NONE }),
            _ => e.a.paste(Some(["x", "two\nlines\n", "", "\t漢 "][rnd(4)].into())),
        }
        // never let a dialog or box write outside the fixture folder
        if e.a.palette.as_ref().is_some_and(|p| matches!(p.mode, Mode::SaveAs(_) | Mode::Open)) {
            e.a.palette = None;
        }
        if e.a.tabs.is_empty() {
            e.a.open(&root.join("src/menu.rs"));
        }
        e.a.requests();
        if step % 7 == 0 {
            e.draw();
        }
        if step % 500 == 0 {
            e.a.write_backups();
        }
    }
    e.draw();
}

#[test]
fn the_markdown_editor_formats_previews_and_saves() {
    let base = project("markdown");
    let root = base.join("hello");
    let mut a = App::new(None, Some(base.join("md-backups")));
    a.markdown_mode();
    a.prefs.sidebar = false;
    a.prefs.wrap = true;
    let mut s = Settings::default();
    s.theme = 1;
    s.opaque = true;
    a.theme(&s);
    let mut e = Ed { a, c: Canvas::new(1120, 740), root: root.clone(), base: base.clone() };
    assert_eq!(e.a.app_id(), "glass-markdown");
    e.a.open(&root.join("README.md"));
    e.draw();
    assert_eq!(e.a.title(), "README.md — Markdown Editor");
    assert!(e.a.preview().unwrap().headings[0].1 == "Hello");
    let (editor, preview) = (e.a.editor_area(), e.a.preview_area());
    assert!(editor.w > 400.0 && preview.w > 400.0 && (editor.right() - preview.x).abs() < 1.0);
    // toolbar and keys format the text, and the preview follows
    e.key(Key::End, CTRL);
    e.typed("\nShopping");
    e.key(Key::Home, SHIFT);
    e.click("md:heading");
    e.key(Key::End, NONE);
    e.typed("\nmilk");
    e.key(Key::Home, SHIFT);
    e.click("md:check");
    e.key(Key::End, NONE);
    e.typed("\nbread");
    e.typed("\n\nvery ");
    e.ctrl('b');
    e.typed("fresh");
    e.key(Key::End, NONE);
    e.typed(" and ");
    e.click("md:color:0");
    e.typed("hot");
    e.draw();
    assert!(e.text().contains("## Shopping\n- [ ] milk\n- [ ] bread\n\nvery **fresh** and {red}hot{/}"), "{:?}", e.text());
    let p = e.a.preview().unwrap();
    assert!(p.headings.iter().any(|h| h.1 == "Shopping") && p.tasks.len() == 2);
    assert!(p.face_of("fresh") == Some(glass_ui::Face::Bold) && p.color_of("hot").is_some_and(|c| c[0] > c[2]));
    e.shot("102-markdown-split.png");
    // a check box in the preview changes the text
    let area = e.a.preview_area();
    let r = e.a.preview().unwrap().tasks[0].0;
    let column = (area.w - 44.0).clamp(60.0, 820.0);
    e.click_at(area.x + ((area.w - column) / 2.0).round() + r.x + r.w / 2.0, area.y + 22.0 + r.y + r.h / 2.0, Button::Left, NONE);
    assert!(e.text().contains("- [x] milk"), "{:?}", e.text());
    e.click("md:table");
    assert!(e.text().contains("| Column | Column |"));
    // the three views
    e.click("view:preview");
    assert!(e.a.editor_area().w == 0.0 && e.a.preview_area().w > 1000.0);
    let before = e.text().to_string();
    e.typed("not typed");
    assert_eq!(e.text(), before, "reading does not type");
    e.shot("103-markdown-preview.png");
    e.key(Key::Char('V'), CTRL_SHIFT);
    assert_eq!(e.a.md.as_ref().unwrap().view, MdView::Write);
    assert!(e.a.preview_area().w == 0.0);
    // saving, and a new document is Markdown from the start
    e.ctrl('s');
    assert!(e.disk("README.md").contains("- [x] milk"));
    e.ctrl('n');
    assert_eq!((e.name().ends_with(".md"), e.a.tab().unwrap().lang.name), (true, "Markdown"));
    e.click("view:split");
    e.shot("104-markdown-new.png");
    // narrow windows show the text, with the preview one click away
    e.c = Canvas::new(460, 520);
    e.draw();
    assert!(e.a.preview_area().w == 0.0 && e.a.editor_area().w > 400.0);
    e.click("view:preview");
    assert!(e.a.preview_area().w > 400.0);
    e.shot("105-markdown-narrow.png");
    for (w, h) in [(1, 1), (120, 90)] {
        e.c = Canvas::new(w, h);
        for _ in 0..3 {
            e.a.cycle_view();
            e.draw();
        }
    }
}

#[test]
fn the_side_buttons_go_back_to_where_the_cursor_was() {
    let mut e = Ed::new("sidebuttons");
    let main = e.root.join("src/main.rs");
    let long = e.base.join("long.txt");
    std::fs::write(&long, "line\n".repeat(200)).unwrap();
    e.a.open(&main);
    e.draw();
    e.a.open(&long);
    e.draw();
    e.key(Key::End, CTRL);
    let line = |e: &Ed| { let t = &e.a.tab().unwrap().ed; t.line_of(t.head()) };
    assert_eq!(line(&e), 200);
    e.click_at(500.0, 300.0, Button::Back, NONE);
    assert_eq!(line(&e), 0, "back to the top, where the jump started");
    e.click_at(500.0, 300.0, Button::Back, NONE);
    assert_eq!(e.a.tab().unwrap().path.as_deref(), Some(main.as_path()), "then to the other file");
    e.click_at(500.0, 300.0, Button::Forward, NONE);
    e.key(Key::Right, Mods { alt: true, ..NONE });
    assert_eq!(line(&e), 200, "forward (button or Alt+Right) goes ahead again");
}

#[test]
fn boxes_take_clicks_and_files_are_chosen_in_the_picker() {
    use std::os::unix::fs::PermissionsExt;
    let mut e = Ed::new("boxes");
    let x_in = |e: &mut Ed, name: &str, before: &str| {
        e.draw();
        let r = e.a.control(name).unwrap_or_else(|| panic!("no control {name}"));
        (r.x + 8.0 + e.c.text_width(before, 13.0, false), r.y + r.h / 2.0)
    };
    // find: the cursor goes where the click lands; a drag selects
    e.a.open(&e.root.join("README.md"));
    e.draw();
    e.ctrl('f');
    e.typed("abcdef");
    let (x, y) = x_in(&mut e, "find:what", "abc");
    e.click_at(x, y, Button::Left, NONE);
    e.typed("X");
    assert_eq!(e.a.find.as_ref().unwrap().what.text(), "abcXdef");
    let (a, y) = x_in(&mut e, "find:what", "a");
    let (b, _) = x_in(&mut e, "find:what", "abcX");
    e.a.press(Button::Left, a, y, NONE);
    e.a.pointer_move(b, y);
    e.a.release(Button::Left, b, y);
    e.typed("-");
    assert_eq!(e.a.find.as_ref().unwrap().what.text(), "a-def");
    e.key(Key::Escape, NONE);
    // the palette's own box
    e.ctrl('p');
    e.typed("main");
    let (x, y) = x_in(&mut e, "palette:input", "ma");
    e.click_at(x, y, Button::Left, NONE);
    e.typed("Q");
    assert_eq!(e.a.palette.as_ref().unwrap().input.text(), "maQin");
    e.key(Key::Escape, NONE);
    // with a picker, Open, Open Folder and Save As use it
    let answer = e.base.join("answer");
    let asked = e.base.join("asked");
    let picker = e.base.join("picker");
    std::fs::write(&picker, format!("#!/bin/sh\necho \"$@\" >> '{}'\nprintf '{{\"uris\":[\"file://%s\"],\"filter\":0}}\\n' \"$(cat '{}')\"\n", asked.display(), answer.display())).unwrap();
    std::fs::set_permissions(&picker, std::fs::Permissions::from_mode(0o755)).unwrap();
    e.a.picker = Some(picker);
    let wait = |e: &mut Ed, what: &str, done: &dyn Fn(&App) -> bool| {
        for _ in 0..1000 {
            e.a.tick();
            if done(&e.a) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("timed out: {what}");
    };
    let menu = e.root.join("src/menu.rs");
    std::fs::write(&answer, menu.display().to_string()).unwrap();
    e.ctrl('o');
    assert!(e.a.palette.is_none(), "no typed path when there is a picker");
    wait(&mut e, "open", &|a| a.tab().is_some_and(|t| t.path.as_ref() == Some(&menu)));
    let copy = e.root.join("src/copy.rs");
    std::fs::write(&answer, copy.display().to_string()).unwrap();
    e.key(Key::Char('s'), CTRL_SHIFT);
    wait(&mut e, "save as", &|a| a.tab().is_some_and(|t| t.path.as_ref() == Some(&copy)));
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), std::fs::read_to_string(&menu).unwrap());
    std::fs::write(&answer, e.root.join("src").display().to_string()).unwrap();
    let src = e.root.join("src");
    e.ctrl('k');
    e.key(Key::Char('o'), NONE);
    wait(&mut e, "folder", &|a| a.root.as_ref() == Some(&src));
    let asked = std::fs::read_to_string(&asked).unwrap();
    let kinds: Vec<&str> = asked.lines().map(|l| l.split(' ').nth(1).unwrap_or("")).collect();
    assert_eq!(kinds, ["open", "save", "folder"], "{asked}");
    assert!(asked.contains("--name menu.rs"));
}
