//! Printing against a stand-in print service: nothing is sent to a real printer. Poppler and ghostscript, which draw
//! and cut PDF files, are the real ones.
use glass_app::{Button, Program, Request};
use glass_pkg::fake::Fake;
use glass_pkg::System;
use glass_print::cups::{self, Service};
use glass_print::doc::{Document, Layout, paper_size};
use glass_print::options::{Options, parse_range, ranges};
use glass_print::App;
use glass_ui::edit::{Key, Mods};
use glass_ui::Canvas;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Cups {
    fake: Fake,
    /// Every lp command, with the page count of the file it was given at that moment.
    printed: Mutex<Vec<(Vec<String>, usize)>>,
}
impl System for Cups {
    fn read(&self, argv: &[&str]) -> Result<String, String> {
        match argv[0] {
            "lp" => {
                let file = argv.last().unwrap();
                self.printed.lock().unwrap().push((argv.iter().map(|s| s.to_string()).collect(), pages_of(Path::new(file))));
                Ok("request id is Office-7 (1 file(s))\n".into())
            }
            // the real ghostscript, writing into the test's folder
            "gs" => glass_pkg::Real.read(argv),
            _ => self.fake.read(argv),
        }
    }
    fn has(&self, p: &str) -> bool {
        self.fake.has(p)
    }
}
fn pages_of(p: &Path) -> usize {
    let out = Command::new("pdfinfo").arg(p).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().find_map(|l| l.strip_prefix("Pages:")).map_or(0, |v| v.trim().parse().unwrap())
}
fn service() -> Fake {
    let mut f = Fake::default()
        .answer("lpstat -r", "scheduler is running\n")
        .answer("lpstat -e", "Office\nPhoto_Printer\n")
        .answer("lpstat -d", "system default destination: Office\n")
        .answer("lpstat -p", "printer Office is idle.  enabled since Sat\nprinter Photo_Printer disabled since Sat -\n\tout of paper\n")
        .answer("lpstat -v", "device for Office: ipp://office.local/ipp/print\ndevice for Photo_Printer: usb://Maker/Model\n")
        .answer("lpstat -o", "Office-6          someone          2048   Sat 28 Nov\n")
        .answer("lpoptions -p Office -l", "PageSize/Media Size: Letter *A4 Legal\nDuplex/2-Sided Printing: *None DuplexNoTumble DuplexTumble\nColorModel/Color Mode: *RGB Gray\nInputSlot/Media Source: *Auto Tray1 Tray2\n")
        .answer("lpoptions -p Photo_Printer -l", "PageSize/Media Size: *4x6 A4\n");
    f.programs = vec!["lpstat", "lp", "kitty"];
    f
}
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("glass-print-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    unsafe { std::env::set_var("GLASS_CACHE_DIR", d.join("cache")) };
    unsafe { std::env::set_var("GLASS_CONFIG_DIR", d.join("config")) };
    d
}
fn dark(pm: &tiny_skia::Pixmap) -> usize {
    pm.pixels().iter().filter(|p| p.red() < 120).count()
}

#[test]
fn choices_become_lp_options() {
    assert_eq!(parse_range("1-3, 5,5, 8-", 10).unwrap(), [1, 2, 3, 5, 8, 9, 10]);
    assert_eq!(parse_range("-2", 4).unwrap(), [1, 2]);
    for bad in ["", "0", "3-1", "a", "12", "1;2"] {
        assert!(parse_range(bad, 10).is_err(), "{bad}");
    }
    assert_eq!(ranges(&[1, 2, 3, 5, 7, 8]), "1-3,5,7-8");
    let mut o = Options { paper: "A4".into(), ..Default::default() };
    let v = o.lp("Office", "a.pdf", "/tmp/a.pdf", 3, false).unwrap();
    assert_eq!(v.join(" "), "lp -d Office -n 1 -t a.pdf -o media=A4 -o sides=one-sided -o print-color-mode=color -o print-quality=4 -o print-scaling=fit -- /tmp/a.pdf");
    o = Options { copies: 3, collate: false, which: 3, range: "2,3".into(), reverse: true, landscape: true, sides: 1, mono: true, quality: 2, per_sheet: 1, scaling: 1, ..o };
    o.extra.insert("InputSlot".into(), "Tray2".into());
    o.extra.insert("Bad".into(), "x y".into());
    let v = o.lp("Office", "t", "/f", 5, false).unwrap().join(" ");
    for want in ["-n 3", "orientation-requested=4", "sides=two-sided-long-edge", "monochrome", "print-quality=5", "number-up=2", "print-scaling=none", "collate=false", "page-ranges=2-3", "outputorder=reverse", "InputSlot=Tray2"] {
        assert!(v.contains(want), "{want} in {v}");
    }
    assert!(!v.contains("Bad"));
    assert!(!o.lp("Office", "t", "/f", 5, true).unwrap().join(" ").contains("orientation"), "a laid-out document is already turned");
    assert!(o.lp("-x", "t", "/f", 5, false).is_err());
}

#[test]
fn cups_answers_are_understood_and_changes_are_safe() {
    let f = service();
    let Service::Running(p) = cups::service(&f) else { panic!() };
    assert_eq!((p[0].name.as_str(), p[0].state.as_str(), p[0].default, p[0].device.as_str()), ("Office", "idle", true, "ipp://office.local/ipp/print"));
    assert_eq!(p[1].state, "paused");
    assert_eq!(cups::jobs(&f)[0].id, "Office-6");
    let o = cups::options(&f, "Office");
    assert_eq!((o[0].key.as_str(), o[0].choices[o[0].current].as_str()), ("PageSize", "A4"));
    assert_eq!(cups::service(&Fake::default()), Service::Missing);
    let found = cups::parse_found("network dnssd://Front%20Desk._ipp._tcp.local/?uuid=1\nnetwork http\ndirect usb://Maker/Model?serial=9\nnetwork ipp://x/;rm\n");
    assert_eq!(found.iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), ["Front Desk", "Maker"]);
    assert_eq!(cups::name_for("Front Desk (2nd)"), "Front_Desk_2nd");
    assert_eq!(cups::add("A", "ipp://p/ipp/print").unwrap().argv, ["pkexec", "lpadmin", "-p", "A", "-E", "-v", "ipp://p/ipp/print", "-m", "everywhere"]);
    for (name, uri) in [("a b", "ipp://p"), ("-x", "ipp://p"), ("A", "file:///etc/passwd"), ("A", "ipp://p $(id)"), ("A", "ipp://")] {
        assert!(cups::add(name, uri).is_err(), "{name} {uri}");
    }
}

#[test]
fn documents_are_laid_out_and_written_as_pdf() {
    let d = folder("doc");
    let text = d.join("letter.txt");
    std::fs::write(&text, (1..=150).map(|i| format!("Line {i}: the quick brown fox, ναί, 日本語\n")).collect::<String>()).unwrap();
    let doc = Document::load(&text).unwrap();
    let a4 = Layout { paper: paper_size("A4", false), margin: 40.0 };
    let n = doc.pages(a4);
    assert!(n >= 3, "{n} pages");
    assert!(doc.pages(Layout { paper: paper_size("A4", true), margin: 40.0 }) > n, "landscape holds fewer lines");
    let out = d.join("out.pdf");
    doc.write_pdf(a4, &[1, 2], &out).unwrap();
    assert_eq!(pages_of(&out), 2);
    let back = Document::load(&out).unwrap();
    assert_eq!(back.page_size(a4), (595.0, 842.0));
    let pm = back.render(1, a4, 72.0).unwrap();
    assert!(dark(&pm) > 200, "the text is on the page");
    // a long line wraps instead of running off
    std::fs::write(&text, "word ".repeat(600)).unwrap();
    assert_eq!(Document::load(&text).unwrap().pages(a4), 1);
    let bin = d.join("x.bin");
    std::fs::write(&bin, [0u8, 1, 2, 0]).unwrap();
    assert!(Document::load(&bin).is_err() && Document::load(&d).is_err() && Document::load(&d.join("missing")).is_err());
    let _ = std::fs::remove_dir_all(d);
}

struct T {
    a: App,
    c: Canvas,
}
impl T {
    fn settle(&mut self) {
        let end = Instant::now() + Duration::from_millis(900);
        while Instant::now() < end {
            self.a.tick();
            self.a.render(&mut self.c);
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    fn click(&mut self, name: &str) {
        self.a.render(&mut self.c);
        let r = self.a.control(name).unwrap_or_else(|| panic!("no control {name}"));
        self.a.press(Button::Left, r.x + r.w / 2.0, r.y + r.h / 2.0, Mods::default());
        self.settle();
    }
    fn shot(&mut self, name: &str) {
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            self.c.save_png(&Path::new(&shots).join(name)).unwrap();
        }
    }
}

#[test]
fn the_print_window() {
    let d = folder("window");
    let text = d.join("letter.txt");
    std::fs::write(&text, (1..=200).map(|i| format!("{i:3}  A line of the letter that is being printed.\n")).collect::<String>()).unwrap();
    let sys = Arc::new(Cups { fake: service(), printed: Default::default() });
    let mut a = App::new(sys.clone());
    a.save_dir = d.join("Documents");
    a.open(&text);
    let mut t = T { a, c: Canvas::new(920, 660) };
    t.settle();
    assert_eq!((t.a.destination().as_str(), t.a.opts.paper.as_str()), ("Office", "A4"), "the default printer and its paper");
    t.shot("150-print.png");
    let pages = t.a.page_count();
    assert!(pages >= 3);
    t.click("per+");
    assert_eq!(t.a.sheets().unwrap().len(), pages.div_ceil(2));
    t.click("colour+");
    t.click("copies+");
    t.click("sides+");
    t.click("next");
    assert_eq!(t.a.sheet, 1);
    t.shot("151-print-two-up.png");
    // the printer's own settings, further down
    t.a.pointer_move(800.0, 300.0);
    t.a.wheel(20.0, 0.0, Mods::default());
    t.settle();
    t.click("own:InputSlot+");
    t.a.wheel(-30.0, 0.0, Mods::default());
    // a range, typed
    t.click("which+");
    t.click("which+");
    t.click("which+");
    for ch in "2-3".chars() {
        t.a.key(Key::Char(ch), Mods::default());
    }
    t.settle();
    assert_eq!(t.a.sheets().unwrap(), [vec![2, 3]]);
    t.click("print");
    let (argv, got) = sys.printed.lock().unwrap()[0].clone();
    let line = argv.join(" ");
    for want in ["lp -d Office -n 2", "number-up=2", "monochrome", "two-sided-long-edge", "page-ranges=2-3", "InputSlot=Tray1", "media=A4"] {
        assert!(line.contains(want), "{want} in {line}");
    }
    assert_eq!(got, pages, "the whole laid-out document was handed over");
    assert!(!Path::new(argv.last().unwrap()).exists(), "the temporary file is gone");
    assert!(t.a.message.as_ref().is_some_and(|m| m.1 && m.0.contains("Office-7")), "{:?}", t.a.message);
    t.shot("152-print-sent.png");
    // a paused printer is pointed out; its paper is taken
    t.click("printer+");
    assert_eq!((t.a.destination().as_str(), t.a.opts.paper.as_str()), ("Photo_Printer", "4x6"));
    // save as PDF, only the chosen pages, twice without overwriting
    t.click("printer+");
    assert_eq!(t.a.destination(), "Save as PDF");
    t.a.opts.paper = "A4".into();
    t.click("print");
    let saved = d.join("Documents/letter.pdf");
    assert_eq!(pages_of(&saved), 2);
    t.click("print");
    assert!(d.join("Documents/letter (2).pdf").exists());
    t.shot("153-print-save.png");
    // a PDF: some pages of it are cut out
    t.a.open(&saved);
    t.settle();
    t.a.opts.which = 3;
    t.a.opts.range = "2".into();
    t.click("print");
    assert_eq!(pages_of(&d.join("Documents/letter (3).pdf")), 1);
    // bad ranges are said
    t.a.opts.range = "9".into();
    t.settle();
    t.click("print");
    assert!(t.a.message.as_ref().is_some_and(|m| !m.1 && m.0.contains("only 2 pages")), "{:?}", t.a.message);
    assert_eq!(sys.printed.lock().unwrap().len(), 1);
    for (w, h) in [(460, 380), (1600, 1000)] {
        t.c = Canvas::new(w, h);
        t.settle();
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn without_cups_and_adding_a_printer() {
    let d = folder("none");
    let pic = d.join("picture.png");
    let mut pm = tiny_skia::Pixmap::new(400, 300).unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(40, 120, 200, 255));
    pm.save_png(&pic).unwrap();
    let sys = Arc::new(Cups { fake: Fake { programs: vec!["kitty"], ..Default::default() }, printed: Default::default() });
    let mut a = App::new(sys.clone());
    a.open(&pic);
    let mut t = T { a, c: Canvas::new(920, 660) };
    t.settle();
    assert_eq!(t.a.destinations(), ["Save as PDF"]);
    t.shot("154-print-no-cups.png");
    t.click("setup");
    let r = t.a.requests();
    assert!(r.iter().any(|r| matches!(r, Request::Spawn(v) if v[0] == "kitty" && v.iter().any(|a| a.contains("pacman -S --needed cups")))), "{r:?}");
    // adding a printer by its address
    t.a.add_mode();
    t.settle();
    for ch in "ipp://10.0.0.5/ipp/print".chars() {
        t.a.key(Key::Char(ch), Mods::default());
    }
    t.click("add");
    let r = t.a.requests();
    assert!(r.iter().any(|r| matches!(r, Request::Spawn(v) if v.ends_with(&["-p", "10_0_0_5", "-E", "-v", "ipp://10.0.0.5/ipp/print", "-m", "everywhere"].map(String::from)))), "{r:?}");
    t.shot("155-add-printer.png");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_file_to_print_is_chosen_in_the_picker() {
    use std::os::unix::fs::PermissionsExt;
    let d = folder("browse");
    let text = d.join("note.txt");
    std::fs::write(&text, "A note.\n").unwrap();
    let picker = d.join("picker");
    std::fs::write(&picker, format!("#!/bin/sh\necho '{{\"uris\":[\"{}\"],\"filter\":0}}'\n", glass_ui::mime::uri_of(&text))).unwrap();
    std::fs::set_permissions(&picker, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut a = App::new(Arc::new(Cups { fake: service(), printed: Default::default() }));
    a.browse.program = picker;
    let mut t = T { a, c: Canvas::new(920, 660) };
    t.settle();
    t.click("browse");
    assert_eq!(t.a.path, Some(text));
    let _ = std::fs::remove_dir_all(&d);
}
