use glass_files::model::*;
use glass_files::*;
use glass_ui::{a11y::contrast, Canvas, Settings, Tokens};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn fixture(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("glass-files-test-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["Documents/Reports", "Pictures", "Music", "zeta-folder", "Alpha"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("Documents/a.txt"), "alpha").unwrap();
    std::fs::write(root.join("Documents/Reports/q1.md"), "# q1").unwrap();
    std::fs::write(root.join("readme.txt"), "Hello from the fixture.\n").unwrap();
    std::fs::write(root.join("Beta.bin"), vec![0u8; 2500]).unwrap();
    std::fs::write(root.join(".hidden-file"), "x").unwrap();
    std::fs::create_dir_all(root.join(".hidden-dir")).unwrap();
    root
}

type Log = Rc<RefCell<Vec<PathBuf>>>;
fn app(root: &Path, size: (f32, f32)) -> (Files, Log) {
    unsafe { std::env::set_var("GLASS_FILES_HOME", root) };
    let log: Log = Rc::new(RefCell::new(vec![]));
    let l2 = log.clone();
    let f = Files::new(root.to_path_buf(), Tokens::from_settings(&Settings::default()), size, Box::new(move |p| {
        l2.borrow_mut().push(p.to_path_buf());
        Ok(())
    }));
    (f, log)
}
fn names(f: &Files) -> Vec<String> {
    f.b.visible().iter().map(|e| e.name.clone()).collect()
}
fn k(f: &mut Files, key: Key) {
    f.key(key, Mods::default());
}
fn ch(f: &mut Files, s: &str) {
    for c in s.chars() {
        f.key(Key::Char(c.to_string()), Mods::default());
    }
}
type Tree = BTreeMap<PathBuf, (u64, std::time::SystemTime)>;
fn snapshot(dir: &Path, out: &mut Tree) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let md = e.metadata().unwrap();
        out.insert(e.path(), (md.len(), md.modified().unwrap()));
        if md.is_dir() {
            snapshot(&e.path(), out);
        }
    }
}

#[test]
fn listing_is_sorted_and_hides_dotfiles() {
    let root = fixture("list");
    let v = list_dir(&root, false).unwrap();
    assert_eq!(v.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Alpha", "Documents", "Music", "Pictures", "zeta-folder", "Beta.bin", "readme.txt"], "folders first, case-insensitive");
    assert_eq!(v.iter().find(|e| e.name == "Beta.bin").unwrap().size, 2500);
    let all = list_dir(&root, true).unwrap();
    assert!(all.iter().any(|e| e.name == ".hidden-file") && all.iter().any(|e| e.name == ".hidden-dir"));
    assert_eq!(list_dir(&root.join("nope"), false).unwrap_err(), "Folder not found");
    assert_eq!(human_size(999), "999 B");
    assert_eq!(human_size(2500), "2.5 KB");
    assert_eq!(human_size(3_400_000), "3.4 MB");
}

#[test]
fn breadcrumbs_and_places() {
    let root = fixture("crumbs");
    let c = crumbs(&root.join("Documents/Reports"), &root);
    assert_eq!(c.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["Home", "Documents", "Reports"]);
    assert_eq!(c[1].1, root.join("Documents"));
    let outside = crumbs(Path::new("/usr/share"), &root);
    assert_eq!(outside.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["/", "usr", "share"]);
    let p = places(&root);
    assert_eq!(p.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Home", "Documents", "Music", "Pictures", "Root"], "only folders that exist");
}

#[test]
fn keyboard_navigation_history_and_filter() {
    let root = fixture("keys");
    let (mut f, log) = app(&root, (900.0, 600.0));
    k(&mut f, Key::Down);
    k(&mut f, Key::Down);
    assert_eq!(f.b.selected().unwrap().name, "Music");
    k(&mut f, Key::Up);
    assert_eq!(f.b.selected().unwrap().name, "Documents");
    k(&mut f, Key::Enter);
    assert_eq!(f.b.dir, root.join("Documents"));
    assert_eq!(names(&f), ["Reports", "a.txt"]);
    k(&mut f, Key::Backspace);
    assert_eq!(f.b.dir, root);
    assert_eq!(f.b.selected().unwrap().name, "Documents", "going up reselects the folder you left");
    f.key(Key::Left, Mods { alt: true, ..Default::default() });
    assert_eq!(f.b.dir, root.join("Documents"), "Alt+Left goes back");
    f.key(Key::Right, Mods { alt: true, ..Default::default() });
    assert_eq!(f.b.dir, root, "Alt+Right goes forward");
    f.key(Key::Up, Mods { alt: true, ..Default::default() });
    assert_eq!(f.b.dir, root.parent().unwrap());
    f.key(Key::Left, Mods { alt: true, ..Default::default() });
    assert_eq!(f.b.dir, root);
    // typing filters; Backspace edits the filter before it goes up; Esc clears
    ch(&mut f, "re");
    assert_eq!(names(&f), ["Pictures", "readme.txt"], "substring match, case-insensitive");
    ch(&mut f, "a");
    assert_eq!(names(&f), ["readme.txt"]);
    k(&mut f, Key::Backspace);
    assert_eq!(f.b.filter, "re");
    assert_eq!(f.b.dir, root, "Backspace with a filter edits it, it does not leave the folder");
    k(&mut f, Key::Escape);
    assert_eq!(names(&f).len(), 7);
    // files go to the opener, folders are entered
    ch(&mut f, "readme");
    k(&mut f, Key::Enter);
    assert_eq!(*log.borrow(), vec![root.join("readme.txt")]);
    assert!(f.status.as_deref().unwrap().starts_with("Opened readme.txt"));
    // hidden files
    k(&mut f, Key::Escape);
    f.key(Key::Char("h".into()), Mods { ctrl: true, ..Default::default() });
    assert!(names(&f).contains(&".hidden-file".to_string()) && f.b.show_hidden);
    f.key(Key::Char("H".into()), Mods { ctrl: true, ..Default::default() });
    assert!(!names(&f).contains(&".hidden-file".to_string()));
    // Home/End/PageDown clamp
    k(&mut f, Key::End);
    assert_eq!(f.b.selected().unwrap().name, "readme.txt");
    k(&mut f, Key::Home);
    assert_eq!(f.b.sel, 0);
    k(&mut f, Key::PageDown);
    assert!(f.b.sel <= f.b.visible().len() - 1);
}

#[test]
fn mouse_places_breadcrumbs_buttons_and_double_click() {
    let root = fixture("mouse");
    let (mut f, log) = app(&root, (900.0, 600.0));
    let mut c = Canvas::new(900, 600);
    f.render(&mut c); // lays out breadcrumb hit areas
    // sidebar: Documents
    let place = f.places.iter().position(|p| p.name == "Documents").unwrap();
    let r = place_rect(place);
    f.click(r.x + 20.0, r.y + 10.0, 0.0);
    assert_eq!(f.b.dir, root.join("Documents"));
    f.render(&mut c);
    // single click selects, double click enters
    let row = f.row_rect(0);
    f.click(row.x + 60.0, row.y + 10.0, 1000.0);
    assert_eq!(f.b.sel, 0);
    assert_eq!(f.b.dir, root.join("Documents"));
    f.click(row.x + 60.0, row.y + 10.0, 1200.0);
    assert_eq!(f.b.dir, root.join("Documents/Reports"), "double-click opens the folder");
    f.render(&mut c);
    // two slow clicks are not a double click
    let row = f.row_rect(0);
    f.click(row.x + 60.0, row.y + 10.0, 5000.0);
    f.click(row.x + 60.0, row.y + 10.0, 5600.0);
    assert!(log.borrow().is_empty(), "slow clicks must not open the file");
    f.click(row.x + 60.0, row.y + 10.0, 5800.0);
    assert_eq!(*log.borrow(), vec![root.join("Documents/Reports/q1.md")]);
    // breadcrumb: click "Documents"
    f.render(&mut c);
    let hit = f.b.dir.clone();
    assert_eq!(hit, root.join("Documents/Reports"));
    let docs_crumb = {
        // find it by clicking along the bar until the directory changes
        let mut found = None;
        for x in (134..420).step_by(4) {
            let (mut g, _) = app(&root, (900.0, 600.0));
            g.b.go(root.join("Documents/Reports"));
            g.render(&mut c);
            g.click(x as f32, 25.0, 0.0);
            if g.b.dir == root.join("Documents") {
                found = Some(x);
                break;
            }
        }
        found
    };
    assert!(docs_crumb.is_some(), "a breadcrumb click must navigate");
    // toolbar buttons
    f.click(back_rect().x + 5.0, back_rect().y + 5.0, 0.0);
    assert_eq!(f.b.dir, root.join("Documents"));
    f.click(forward_rect().x + 5.0, forward_rect().y + 5.0, 0.0);
    assert_eq!(f.b.dir, root.join("Documents/Reports"));
    f.click(up_rect().x + 5.0, up_rect().y + 5.0, 0.0);
    assert_eq!(f.b.dir, root.join("Documents"));
    // the filter's clear button
    ch(&mut f, "a");
    f.render(&mut c);
    let fr = f.filter_rect();
    f.click(fr.right() - 10.0, fr.y + 10.0, 0.0);
    assert!(f.b.filter.is_empty());
}

#[test]
fn wheel_scrolling_and_keeping_the_selection_visible() {
    let root = fixture("scroll");
    for i in 0..80 {
        std::fs::write(root.join(format!("file-{i:03}.txt")), "x").unwrap();
    }
    let (mut f, _) = app(&root, (900.0, 400.0));
    let n = f.b.visible().len();
    f.wheel(3.0);
    assert!(f.scroll > 0.0);
    f.wheel(-100.0);
    assert_eq!(f.scroll, 0.0, "cannot scroll above the top");
    f.wheel(10_000.0);
    let max = n as f32 * ROW_H - f.list_rect().h;
    assert!((f.scroll - max).abs() < 0.5, "cannot scroll past the end: {} vs {max}", f.scroll);
    k(&mut f, Key::Home);
    assert_eq!(f.scroll, 0.0, "Home brings the selection into view");
    for _ in 0..30 {
        k(&mut f, Key::Down);
    }
    let r = f.row_rect(f.b.sel);
    assert!(r.y >= f.list_rect().y - 1.0 && r.bottom() <= f.list_rect().bottom() + 1.0, "selected row must stay on screen");
    let mut c = Canvas::new(900, 400);
    f.render(&mut c);
}

#[test]
fn browsing_never_writes_to_disk() {
    let root = fixture("readonly");
    let mut before = Tree::new();
    snapshot(&root, &mut before);
    let (mut f, log) = app(&root, (900.0, 600.0));
    let mut c = Canvas::new(900, 600);
    for key in [Key::Down, Key::Enter, Key::Down, Key::Enter, Key::Backspace, Key::Backspace, Key::End, Key::Enter] {
        k(&mut f, key);
        f.render(&mut c);
    }
    f.key(Key::Char("h".into()), Mods { ctrl: true, ..Default::default() });
    ch(&mut f, "zzz");
    k(&mut f, Key::F5);
    let mut after = Tree::new();
    snapshot(&root, &mut after);
    assert_eq!(before, after, "Files must not create, change or delete anything");
    let _ = log;
}

#[test]
fn errors_and_empty_states_render() {
    let root = fixture("errors");
    let (mut f, _) = app(&root, (900.0, 600.0));
    let mut c = Canvas::new(900, 600);
    f.b.go(root.join("Pictures"));
    f.render(&mut c); // "This folder is empty"
    assert!(f.b.visible().is_empty() && f.b.error.is_none());
    f.b.go(root.join("does-not-exist"));
    f.render(&mut c);
    assert_eq!(f.b.error.as_deref(), Some("Folder not found"));
    f.b.go(root.clone());
    ch(&mut f, "qqqq");
    f.render(&mut c); // "No matches"
    // tiny and huge windows never panic
    for (w, h) in [(200.0, 120.0), (400.0, 300.0), (3840.0, 2160.0)] {
        f.resize(w, h);
        let mut c = Canvas::new(w as u32, h as u32);
        f.render(&mut c);
    }
}

#[test]
fn screenshot_and_text_contrast() {
    let root = fixture("shot");
    let (mut f, _) = app(&root, (960.0, 620.0));
    f.b.go(root.join("Documents"));
    k(&mut f, Key::Down);
    f.mouse_move(500.0, 200.0);
    let mut c = Canvas::new(960, 620);
    f.render(&mut c);
    if let Ok(dir) = std::env::var("GLASS_FILES_OUT") {
        std::fs::create_dir_all(&dir).ok();
        c.save_png(&Path::new(&dir).join("files-documents.png")).unwrap();
        let (mut g, _) = app(&root, (960.0, 620.0));
        g.mouse_move(400.0, 120.0);
        let mut c2 = Canvas::new(960, 620);
        g.render(&mut c2);
        c2.save_png(&Path::new(&dir).join("files-home.png")).unwrap();
    }
    // dim text on the panel and on the selected row both meet WCAG AA
    let t = Tokens::from_settings(&Settings::default());
    let dim = [t.text_dim[0], t.text_dim[1], t.text_dim[2]];
    assert!(contrast(dim, [22, 26, 38]) >= 4.5, "dim text on the panel");
    let sel = [(22.0 * 0.725 + t.accent[0] as f32 * 0.275) as u8, (26.0 * 0.725 + t.accent[1] as f32 * 0.275) as u8, (38.0 * 0.725 + t.accent[2] as f32 * 0.275) as u8];
    assert!(contrast([t.text[0], t.text[1], t.text[2]], sel) >= 4.5, "text on the selected row");
}

#[test]
fn right_click_opens_with_the_default_another_app_or_changes_the_default() {
    use glass_files::menu::Action;
    use glass_ui::apps::DesktopApp;
    let root = fixture("openwith");
    std::fs::write(root.join("clip.mp4"), "x").unwrap();
    std::fs::write(root.join("doc.pdf"), "%PDF-1.7").unwrap();
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", root.join(".cfg"));
        std::env::set_var("XDG_CONFIG_DIRS", root.join(".none"));
        std::env::set_var("XDG_DATA_DIRS", root.join(".none"));
    }
    let (mut f, opened) = app(&root, (960.0, 620.0));
    let da = |id: &str, name: &str, mimes: &[&str], browser: bool| DesktopApp { id: id.into(), name: name.into(), argv: vec![id.trim_end_matches(".desktop").into()], mime: mimes.iter().map(|s| s.to_string()).collect(), browser, ..Default::default() };
    f.apps = vec![da("editor.desktop", "Editor", &["text/plain"], false), da("firefox.desktop", "Firefox", &["text/html"], true), da("mpv.desktop", "mpv", &["video/mp4"], false), da("vlc.desktop", "VLC", &["video/mp4"], false)];
    let ran: Rc<RefCell<Vec<Vec<String>>>> = Default::default();
    let r2 = ran.clone();
    f.runner = Box::new(move |a| {
        r2.borrow_mut().push(a.to_vec());
        Ok(())
    });
    let mut c = Canvas::new(960, 620);
    let row = |f: &Files, name: &str| {
        let i = names(f).iter().position(|n| n == name).unwrap();
        f.row_rect(i)
    };
    let items = |f: &Files| f.menu.as_ref().unwrap().items.iter().map(|i| (i.label.clone(), i.checked)).collect::<Vec<_>>();
    let click_item = |f: &mut Files, label: &str| {
        let i = f.menu.as_ref().unwrap().items.iter().position(|i| i.label == label && i.action.is_some()).unwrap_or_else(|| panic!("no menu item {label}"));
        let r = f.menu_item_rect(i).unwrap();
        f.click(r.x + 20.0, r.y + 10.0, 0.0);
    };
    // double-click / Enter: video plays in VLC, PDF goes to the browser, text to the editor
    for (file, want) in [("clip.mp4", "vlc"), ("doc.pdf", "firefox"), ("readme.txt", "editor")] {
        let i = names(&f).iter().position(|n| n == file).unwrap();
        f.b.select(i);
        k(&mut f, Key::Enter);
        assert_eq!(ran.borrow().last().unwrap(), &vec![want.to_string(), root.join(file).to_string_lossy().into_owned()], "{file}");
    }
    assert!(opened.borrow().is_empty(), "xdg-open is only the fallback");
    // the menu
    let r = row(&f, "clip.mp4");
    f.right_click(r.x + 100.0, r.y + 10.0);
    f.render(&mut c);
    assert_eq!(items(&f), vec![("Open with VLC".into(), false), ("Open with".into(), false), ("VLC".into(), true), ("mpv".into(), false), ("Another application…".into(), false), ("Always open .mp4 files with…".into(), false)]);
    assert!(f.b.selected().unwrap().name == "clip.mp4", "right click selects the row");
    if let Ok(dir) = std::env::var("GLASS_FILES_OUT") {
        std::fs::create_dir_all(&dir).ok();
        c.save_png(&Path::new(&dir).join("files-open-with.png")).unwrap();
    }
    click_item(&mut f, "mpv");
    assert!(f.menu.is_none() && ran.borrow().last().unwrap()[0] == "mpv" && f.status.as_deref() == Some("Opened clip.mp4 with mpv"), "{:?}", f.status);
    // another application, once: type to search, Enter
    f.right_click(r.x + 100.0, r.y + 10.0);
    click_item(&mut f, "Another application…");
    f.render(&mut c);
    ch(&mut f, "edit");
    f.render(&mut c);
    k(&mut f, Key::Enter);
    f.render(&mut c);
    assert_eq!(ran.borrow().last().unwrap()[0], "editor");
    assert!(f.picker.is_none() && !glass_ui::mime::glass_list().exists(), "once does not change the default");
    // always
    f.right_click(r.x + 100.0, r.y + 10.0);
    click_item(&mut f, "Always open .mp4 files with…");
    f.render(&mut c);
    ch(&mut f, "mpv");
    f.render(&mut c);
    if let Ok(dir) = std::env::var("GLASS_FILES_OUT") {
        c.save_png(&Path::new(&dir).join("files-always-with.png")).unwrap();
    }
    k(&mut f, Key::Enter);
    f.render(&mut c);
    assert!(std::fs::read_to_string(glass_ui::mime::glass_list()).unwrap().contains("video/mp4=mpv.desktop;"));
    let i = names(&f).iter().position(|n| n == "clip.mp4").unwrap();
    f.b.select(i);
    k(&mut f, Key::Enter);
    assert_eq!(ran.borrow().last().unwrap()[0], "mpv", "now it is the default");
    // the keyboard, Escape and clicking elsewhere
    k(&mut f, Key::Menu);
    assert!(f.menu.is_some());
    k(&mut f, Key::Down);
    k(&mut f, Key::Escape);
    assert!(f.menu.is_none() && f.b.filter.is_empty());
    f.right_click(r.x + 100.0, r.y + 10.0);
    let before = ran.borrow().len();
    f.click(900.0, 590.0, 0.0);
    assert!(f.menu.is_none() && ran.borrow().len() == before);
    // folders: open in place, or with another application
    let d = row(&f, "Documents");
    f.right_click(d.x + 100.0, d.y + 10.0);
    assert!(f.menu.as_ref().unwrap().items.iter().all(|i| i.action != Some(Action::Always)));
    click_item(&mut f, "Open");
    assert_eq!(f.b.dir, root.join("Documents"));
    // empty space has no menu
    f.right_click(400.0, 580.0);
    assert!(f.menu.is_none());
}
