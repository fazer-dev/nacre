use glass_app::{Button, Program, Request};
use glass_reader::{resolve, Reader, Target};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Settings};
use std::path::{Path, PathBuf};

fn folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("glass-reader-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("docs")).unwrap();
    let mut pm = tiny_skia::Pixmap::new(220, 70).unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(80, 150, 240, 255));
    pm.save_png(d.join("docs/banner.png")).unwrap();
    let filler: String = (1..=14).map(|i| format!("Paragraph {i}: the glass desktop keeps text calm and readable, with enough lines to scroll through.\n\n")).collect();
    std::fs::write(
        d.join("README.md"),
        format!("# Nacre Desktop\n\n<p align=\"center\"><img src=\"docs/banner.png\" width=\"220\"></p>\n\nA **desktop** with *glass*, [a guide](docs/guide.md#second-part), [the site](https://example.org), [a script](run.sh) and [nothing](missing.md).\n\n## Install\n\n```sh\ncargo build --release\n./target/release/glass-session\n```\n\n- [x] launcher\n- [ ] more glass\n\n| Key | Does |\n|-----|------|\n| `Super` | launcher |\n| `Super+S` | sticky note |\n\n> Notes: {{orange}}colours{{/}} work too.\n\n## Reading\n\n{filler}## The end\n\nLast glass line. [Back to top](#nacre-desktop)\n"),
    )
    .unwrap();
    std::fs::write(d.join("docs/guide.md"), "# Guide\n\nFirst part.\n\n".to_string() + &"filler line\n\n".repeat(30) + "## Second part\n\nHere it is.\n\n" + &"more\n\n".repeat(30)).unwrap();
    std::fs::write(d.join("run.sh"), "#!/bin/sh\necho no\n").unwrap();
    std::fs::set_permissions(d.join("run.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    d
}
struct View {
    r: Reader,
    c: Canvas,
}
impl View {
    fn new(prefs: Option<PathBuf>, w: u32, h: u32, dark: bool) -> View {
        let mut r = Reader::new(prefs);
        let mut s = Settings::default();
        s.theme = if dark { 1 } else { 0 };
        s.opaque = true;
        r.theme(&s);
        View { r, c: Canvas::new(w, h) }
    }
    fn draw(&mut self) {
        self.r.render(&mut self.c);
    }
    fn click(&mut self, x: f32, y: f32) {
        self.r.pointer_move(x, y);
        self.r.press(Button::Left, x, y, Mods::default());
        self.r.release(Button::Left, x, y);
        self.draw();
    }
    fn control(&mut self, name: &str) {
        let r = self.r.control(name).unwrap_or_else(|| panic!("no control {name}"));
        self.click(r.x + r.w / 2.0, r.y + r.h / 2.0);
    }
    fn link(&mut self, target: &str) {
        let d = self.r.document().unwrap();
        let r = d.links.iter().find(|l| l.1 == target).unwrap_or_else(|| panic!("no link {target}: {:?}", d.links)).0;
        let r = self.r.on_screen(r);
        self.click(r.x + 3.0, r.y + r.h / 2.0);
    }
    fn key(&mut self, k: Key, m: Mods) {
        self.r.key(k, m);
        self.draw();
    }
    fn typed(&mut self, s: &str) {
        for c in s.chars() {
            self.key(Key::Char(c), Mods::default());
        }
    }
    fn shot(&self, name: &str) {
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            self.c.save_png(&Path::new(&dir).join(name)).unwrap();
        }
    }
}
const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };

#[test]
fn a_readme_is_shown_formatted_with_contents_links_find_and_copy() {
    let d = folder("read");
    let prefs = d.join("reader.json");
    let mut v = View::new(Some(prefs.clone()), 1060, 720, true);
    v.draw();
    v.shot("80-reader-welcome-empty.png");
    v.r.open(&d.join("README.md"));
    v.draw();
    let doc = v.r.document().unwrap();
    let text = doc.lines().join("\n");
    assert!(text.contains("Nacre Desktop") && !text.contains("# Glass") && !text.contains("**"), "formatted, not raw: {text}");
    assert_eq!(doc.images(), 1, "the local picture is shown");
    let headings: Vec<_> = doc.headings.iter().map(|h| h.1.clone()).collect();
    assert_eq!(headings, ["Nacre Desktop", "Install", "Reading", "The end"]);
    assert!(v.r.control("heading:3").is_some(), "contents list");
    v.shot("81-reader-readme.png");
    // contents jump
    v.control("heading:3");
    assert!(v.r.scroll > 300.0, "{}", v.r.scroll);
    v.control("heading:0");
    // copy a code block
    let code = v.r.on_screen(v.r.document().unwrap().code[0].0);
    v.r.pointer_move(code.x + 40.0, code.y + 20.0);
    v.draw();
    v.control("copy:0");
    assert_eq!(v.r.requests(), vec![Request::Copy("cargo build --release\n./target/release/glass-session".into())]);
    v.shot("82-reader-copied.png");
    // links: web, program (refused), missing, another document at a heading, back and forward
    v.link("https://example.org");
    assert_eq!(v.r.requests(), vec![Request::Spawn(vec!["xdg-open".into(), "https://example.org".into()])]);
    v.link("run.sh");
    assert!(v.r.requests().is_empty() && v.r.status.as_ref().unwrap().0.contains("program"), "{:?}", v.r.status);
    v.link("missing.md");
    assert!(v.r.status.as_ref().unwrap().0.contains("does not exist"));
    v.link("docs/guide.md#second-part");
    assert_eq!(v.r.path, Some(d.join("docs/guide.md")));
    let at = v.r.document().unwrap().anchors.iter().find(|a| a.0 == "second-part").unwrap().1;
    assert!((v.r.scroll - at).abs() < 40.0, "scrolled to the heading: {} vs {at}", v.r.scroll);
    v.control("back");
    assert_eq!(v.r.path, Some(d.join("README.md")));
    v.control("forward");
    assert_eq!(v.r.path, Some(d.join("docs/guide.md")));
    v.key(Key::Left, Mods { alt: true, ..Default::default() });
    // find
    v.key(Key::Char('f'), CTRL);
    v.typed("glass");
    let (k, n) = v.r.found();
    assert!(n >= 10 && k >= 1, "{k} of {n}");
    let first = v.r.scroll;
    for _ in 0..n - 1 {
        v.key(Key::Enter, Mods::default());
    }
    assert!(v.r.scroll > first + 100.0, "later matches are scrolled to");
    v.shot("83-reader-find.png");
    v.key(Key::Enter, Mods { shift: true, ..Default::default() });
    v.typed("zzz");
    assert_eq!(v.r.found(), (0, 0));
    v.key(Key::Escape, Mods::default());
    assert!(v.r.control("find-close").is_none());
    // scrolling stays inside the document
    v.key(Key::End, Mods::default());
    let end = v.r.scroll;
    v.r.wheel(100.0, 0.0, Mods::default());
    assert_eq!(v.r.scroll, end);
    v.link("#nacre-desktop");
    assert!(v.r.scroll < 60.0);
    // text size is remembered, and so is the document
    let h = v.r.document().unwrap().height;
    v.key(Key::Char('='), CTRL);
    v.key(Key::Char('='), CTRL);
    assert!(v.r.document().unwrap().height > h * 1.1);
    let saved = std::fs::read_to_string(&prefs).unwrap();
    assert!(saved.contains("1.2") && saved.contains("README.md"), "{saved}");
    let mut again = View::new(Some(prefs), 1060, 720, true);
    again.draw();
    again.shot("84-reader-recent.png");
    again.control("recent:1");
    assert!(again.r.path.is_some());
}

#[test]
fn live_reload_plain_text_bad_files_narrow_and_light() {
    let d = folder("reload");
    let mut v = View::new(None, 1060, 720, false);
    v.r.open(&d.join("README.md"));
    v.draw();
    v.shot("85-reader-light.png");
    std::thread::sleep(std::time::Duration::from_millis(750));
    std::fs::write(d.join("README.md"), "# Changed\n").unwrap();
    assert!(v.r.tick().0, "the change is noticed");
    v.draw();
    assert_eq!(v.r.document().unwrap().headings[0].1, "Changed");
    // other text is shown as it is, even if it contains fences
    std::fs::write(d.join("notes.txt"), "# not a heading\n````\n**raw**\n").unwrap();
    v.r.open(&d.join("notes.txt"));
    v.draw();
    let doc = v.r.document().unwrap();
    assert!(doc.headings.is_empty() && doc.lines().iter().any(|l| l == "**raw**"), "{:?}", doc.lines());
    std::fs::write(d.join("bin.md"), [0u8, 1, 2, 3]).unwrap();
    v.r.open(&d.join("bin.md"));
    v.draw();
    assert!(v.r.error.as_ref().unwrap().contains("not a text file"));
    v.r.open(&d.join("absent.md"));
    v.draw();
    assert!(v.r.error.is_some());
    // narrow windows drop the contents list and still lay out
    let mut n = View::new(None, 420, 600, true);
    n.r.open(&d.join("docs/guide.md"));
    n.draw();
    assert!(n.r.control("heading:0").is_none() && n.r.document().is_some());
    n.shot("86-reader-narrow.png");
    // tiny windows must not crash
    for (w, h) in [(1, 1), (60, 40), (200, 90)] {
        let mut t = View::new(None, w, h, true);
        t.r.open(&d.join("docs/guide.md"));
        t.draw();
        t.r.key(Key::PageDown, Mods::default());
        t.r.key(Key::Char('f'), CTRL);
        t.draw();
    }
}

#[test]
fn where_links_lead() {
    let d = folder("links");
    let base = d.join("README.md");
    assert_eq!(resolve(&base, "#A-Heading"), Target::Anchor("a-heading".into()));
    assert_eq!(resolve(&base, "docs/guide.md"), Target::Document(d.join("docs/guide.md"), None));
    assert_eq!(resolve(&base, "./docs/guide.md?x=1#y"), Target::Document(d.join("./docs/guide.md"), Some("y".into())));
    assert_eq!(resolve(&d.join("docs/guide.md"), "/docs/guide.md"), Target::Document(d.join("docs/guide.md"), None), "from the project's folder");
    assert!(matches!(resolve(&base, "docs/banner.png"), Target::Open(_)));
    for bad in ["javascript:alert(1)", "ssh://host", "data:text/html,x", "run.sh", "nope.md", ""] {
        assert!(matches!(resolve(&base, bad), Target::Refused(_)), "{bad}: {:?}", resolve(&base, bad));
    }
    std::fs::write(d.join("a b.md"), "x").unwrap();
    assert_eq!(resolve(&base, "a%20b.md"), Target::Document(d.join("a b.md"), None));
}

#[test]
fn a_click_moves_the_cursor_in_the_find_box() {
    let d = folder("cursor");
    let mut v = View::new(None, 900, 600, true);
    v.r.open(&d.join("README.md"));
    v.draw();
    v.key(Key::Char('f'), Mods { ctrl: true, ..Default::default() });
    v.typed("gass");
    assert_eq!(v.r.found(), (0, 0));
    let r = v.r.control("find-box").unwrap();
    let x = r.x + v.c.text_width("g", 13.5, false);
    v.click(x, r.y + r.h / 2.0);
    v.typed("l");
    assert!(v.r.found().1 >= 10, "the letter went in where the click was: {:?}", v.r.found());
    // Home, Delete: "lass" still matches; the box keeps its keys while it is open
    v.key(Key::Home, Mods::default());
    v.key(Key::Delete, Mods::default());
    assert!(v.r.found().1 >= 10);
    let _ = std::fs::remove_dir_all(&d);
}
