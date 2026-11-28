//! The app driven like a person would, and the command line working on the same file.
use glass_app::{Button, Program};
use glass_feedback::store::{Book, Status};
use glass_feedback::{listing, App, Filter};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Settings};

const NONE: Mods = Mods { ctrl: false, shift: false, alt: false };
const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };

struct T {
    a: App,
    c: Canvas,
}
impl T {
    fn typed(&mut self, s: &str) {
        for ch in s.chars() {
            self.a.key(if ch == '\n' { Key::Enter } else { Key::Char(ch) }, NONE);
        }
        self.a.render(&mut self.c);
    }
    fn click(&mut self, name: &str) {
        let r = self.a.control(name).unwrap_or_else(|| panic!("no control {name}"));
        self.a.press(Button::Left, r.x + r.w / 2.0, r.y + r.h / 2.0, NONE);
        self.a.release(Button::Left, 0.0, 0.0);
        self.a.render(&mut self.c);
    }
}

#[test]
fn writing_editing_finishing_and_sharing_the_file() {
    let dir = std::env::temp_dir().join(format!("glass-feedback-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let book = Book { file: dir.join("feedback.json") };
    let mut a = App::new(book.clone());
    let mut s = Settings::default();
    s.theme = 1;
    s.opaque = true;
    a.theme(&s);
    let mut t = T { a, c: Canvas::new(720, 640) };
    t.a.render(&mut t.c);
    t.typed("The clock is too small\nand the colour is wrong");
    t.a.key(Key::Enter, CTRL);
    t.a.render(&mut t.c);
    assert_eq!(book.read().unwrap()[0].text, "The clock is too small\nand the colour is wrong");
    assert_eq!(t.a.input.text(), "");
    t.typed("Files forgets the sort order");
    t.click("add");
    assert_eq!(t.a.items.len(), 2);
    t.click("edit:2");
    t.typed(" after closing");
    t.click("add");
    assert_eq!(book.read().unwrap()[1].text, "Files forgets the sort order after closing");
    // the command line marks one fixed; the app notices and keeps both changes
    assert!(book.set_status(1, Status::Done, Some("Made the clock larger")).unwrap());
    assert!(!book.set_status(9, Status::Done, None).unwrap());
    std::thread::sleep(std::time::Duration::from_millis(950));
    t.a.tick();
    t.a.render(&mut t.c);
    assert_eq!(t.a.items[0].status, Status::Done);
    let open = listing(&t.a.items, false);
    assert!(open.contains("#2 [open]") && !open.contains("#1"), "{open}");
    assert!(listing(&t.a.items, true).contains("note: Made the clock larger"));
    t.click("filter:all");
    if let Ok(shots) = std::env::var("GLASS_SHOTS") {
        std::fs::create_dir_all(&shots).unwrap();
        t.c.save_png(&std::path::Path::new(&shots).join("130-feedback.png")).unwrap();
    }
    // deleting asks first
    t.click("delete:2");
    assert_eq!(t.a.items.len(), 2);
    t.click("really:2");
    assert_eq!(book.read().unwrap().len(), 1);
    t.click("done:1");
    assert_eq!(book.read().unwrap()[0].status, Status::Open);
    assert_eq!(t.a.filter, Filter::All);
    // a damaged file is kept, not overwritten
    std::fs::write(&book.file, "not json").unwrap();
    assert!(book.read().unwrap_err().contains("broken-"));
    assert!(std::fs::read_dir(&dir).unwrap().any(|f| std::fs::read_to_string(f.unwrap().path()).is_ok_and(|s| s == "not json")));
    for (w, h) in [(1, 1), (200, 150)] {
        let mut c = Canvas::new(w, h);
        t.a.render(&mut c);
    }
    let _ = std::fs::remove_dir_all(dir);
}
