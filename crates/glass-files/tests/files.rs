//! Files without a window: browsing, selection, every file operation, the Trash, archives, search, menus and drawing.
//! Everything happens in temporary folders with their own Trash and settings.
use glass_files::dialogs::Dialog;
use glass_files::menu::Item;
use glass_files::model::*;
use glass_files::*;
use glass_ui::apps::DesktopApp;
use glass_ui::{a11y::contrast, Canvas, Settings, Tokens};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The tests share environment variables (home, Trash, settings), so they take turns.
static TURN: Mutex<()> = Mutex::new(());

struct Fix {
    root: PathBuf,
    _turn: MutexGuard<'static, ()>,
}
impl Drop for Fix {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
impl std::ops::Deref for Fix {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.root
    }
}
fn put(p: PathBuf, text: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}
fn fixture(tag: &str) -> Fix {
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("glass-files-test-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("home");
    for d in ["Documents/Reports", "Pictures", "Music", "zeta-folder", "Alpha"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    put(root.join("Documents/a.txt"), b"alpha");
    put(root.join("Documents/Reports/q1.md"), b"# q1");
    put(root.join("readme.txt"), b"Hello from the fixture.\n");
    put(root.join("Beta.bin"), &vec![0u8; 2500]);
    put(root.join(".hidden-file"), b"x");
    std::fs::create_dir_all(root.join(".hidden-dir")).unwrap();
    unsafe {
        std::env::set_var("GLASS_FILES_HOME", &root);
        std::env::set_var("HOME", &root);
        std::env::set_var("XDG_DATA_HOME", base.join("data"));
        std::env::set_var("XDG_CONFIG_HOME", base.join("config"));
        std::env::set_var("XDG_CONFIG_DIRS", base.join("none"));
        std::env::set_var("XDG_DATA_DIRS", base.join("none"));
        std::env::set_var("GLASS_CONFIG_DIR", base.join("glass"));
        std::env::set_var("GLASS_CACHE_DIR", base.join("cache"));
    }
    Fix { root, _turn: turn }
}

type Log = Rc<RefCell<Vec<Vec<String>>>>;
/// A Files window; programs it starts are recorded instead of run.
fn app(root: &Path) -> (Files, Log) {
    let log: Log = Default::default();
    let l2 = log.clone();
    let mut f = Files::new(root.to_path_buf(), Tokens::from_settings(&Settings::default()), (1000.0, 640.0), Box::new(move |p| {
        l2.borrow_mut().push(vec!["xdg-open".into(), p.display().to_string()]);
        Ok(())
    }));
    let l3 = log.clone();
    f.runner = Box::new(move |a| {
        l3.borrow_mut().push(a.to_vec());
        Ok(())
    });
    f.synchronous = true;
    draw(&mut f);
    (f, log)
}
fn draw(f: &mut Files) -> Canvas {
    let mut c = Canvas::new(f.w as u32, f.h as u32);
    f.render(&mut c);
    c
}
fn shot(f: &mut Files, name: &str) {
    let c = draw(f);
    if let Ok(dir) = std::env::var("GLASS_FILES_OUT") {
        std::fs::create_dir_all(&dir).ok();
        c.save_png(&Path::new(&dir).join(name)).unwrap();
    }
}
/// Run background work until it is finished (or a question comes up).
fn settle(f: &mut Files) {
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        f.tick();
        let asking = matches!(f.dialog, Some(Dialog::Conflict { .. } | Dialog::Password { .. }));
        if asking || (f.jobs.is_empty() && !f.tabs.iter().any(|t| t.searching)) {
            break;
        }
        assert!(Instant::now() < until, "work never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
    draw(f);
}
fn names(f: &Files) -> Vec<String> {
    f.b().visible().iter().map(|e| e.name.clone()).collect()
}
fn selected(f: &Files) -> Vec<String> {
    f.b().selection().iter().map(|e| e.name.clone()).collect()
}
fn k(f: &mut Files, key: Key) {
    f.key(key, Mods::default());
    draw(f);
}
fn ctrl(f: &mut Files, c: &str) {
    f.key(Key::Char(c.into()), Mods { ctrl: true, ..Default::default() });
    draw(f);
}
fn ch(f: &mut Files, s: &str) {
    for c in s.chars() {
        f.key(Key::Char(c.to_string()), Mods::default());
    }
    draw(f);
}
fn index(f: &Files, name: &str) -> usize {
    names(f).iter().position(|n| n == name).unwrap_or_else(|| panic!("no {name} in {:?}", names(f)))
}
fn pick(f: &mut Files, name: &str) {
    let i = index(f, name);
    f.b_mut().select(i);
    draw(f);
}
fn center(f: &Files, label: &str) -> (f32, f32) {
    let r = f.hit(label).unwrap_or_else(|| panic!("no control {label}: {:?}", f.hits.iter().map(|h| &h.0).collect::<Vec<_>>()));
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}
fn press(f: &mut Files, label: &str) {
    draw(f);
    let (x, y) = center(f, label);
    f.click(x, y, 100_000.0);
    draw(f);
}
fn row_point(f: &Files, name: &str) -> (f32, f32) {
    let r = f.row_rect(index(f, name));
    (r.x + 60.0, r.y + r.h / 2.0)
}
fn menu_labels(f: &Files) -> Vec<String> {
    f.menu.as_ref().expect("a menu").items.iter().filter(|i| !i.label.is_empty()).map(|i| i.label.clone()).collect()
}
fn choose(f: &mut Files, label: &str) {
    let i = f.menu.as_ref().expect("a menu").items.iter().position(|i: &Item| i.label == label && i.cmd.is_some()).unwrap_or_else(|| panic!("no menu item {label}: {:?}", menu_labels(f)));
    let r = f.menu_item_rect(i).unwrap();
    f.click(r.x + 20.0, r.y + r.h / 2.0, 200_000.0);
    draw(f);
}
/// Type a new value into the open name dialog and confirm.
fn answer_name(f: &mut Files, text: &str) {
    assert!(matches!(f.dialog, Some(Dialog::Name { .. })), "no name dialog");
    ctrl(f, "a");
    ch(f, text);
    k(f, Key::Enter);
}
type Tree = BTreeMap<PathBuf, (u64, std::time::SystemTime)>;
fn snapshot(dir: &Path, out: &mut Tree) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let md = e.path().symlink_metadata().unwrap();
        out.insert(e.path(), (md.len(), md.modified().unwrap()));
        if md.is_dir() {
            snapshot(&e.path(), out);
        }
    }
}
fn read(p: PathBuf) -> String {
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn listing_sorting_types_and_places() {
    let root = fixture("list");
    let v = list_dir(&root, false).unwrap();
    assert_eq!(v.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Alpha", "Documents", "Music", "Pictures", "zeta-folder", "Beta.bin", "readme.txt"], "folders first, case-insensitive");
    assert_eq!(v.iter().find(|e| e.name == "Beta.bin").unwrap().size, 2500);
    let all = list_dir(&root, true).unwrap();
    assert!(all.iter().any(|e| e.name == ".hidden-file") && all.iter().any(|e| e.name == ".hidden-dir"));
    assert_eq!(list_dir(&root.join("nope"), false).unwrap_err(), "Folder not found");
    // numbers sort by value
    let mut n = vec!["file10", "File2", "file1", "file2b", "a"];
    n.sort_by(|a, b| natural(a, b));
    assert_eq!(n, ["a", "file1", "File2", "file2b", "file10"]);
    // a broken link is listed (and never followed)
    std::os::unix::fs::symlink("/nonexistent/x", root.join("broken")).unwrap();
    assert!(list_dir(&root, false).unwrap().iter().any(|e| e.name == "broken" && e.is_link && !e.is_dir));
    let t = |name: &str| type_name(&Entry { name: name.into(), path: name.into(), ..Default::default() });
    assert_eq!((t("a.png"), t("b.tar.gz"), t("c.pdf"), t("d.txt"), t("noext")), ("PNG image".into(), "TAR.GZ archive".into(), "PDF document".into(), "Text document".into(), "File".into()));
    assert_eq!((human_size(999).as_str(), human_size(2500).as_str(), human_size(3_400_000).as_str()), ("999 B", "2.5 KB", "3.4 MB"));
    let c = crumbs(&root.join("Documents/Reports"), &root);
    assert_eq!(c.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["Home", "Documents", "Reports"]);
    assert_eq!(crumbs(Path::new("/usr/share"), &root).iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["/", "usr", "share"]);
    assert_eq!(places(&root).iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Home", "Documents", "Music", "Pictures"], "only folders that exist");
}

#[test]
fn browsing_selection_history_address_tabs_and_never_writing() {
    let root = fixture("browse");
    let mut before = Tree::new();
    snapshot(&root, &mut before);
    let (mut f, log) = app(&root);
    k(&mut f, Key::Down);
    assert_eq!(selected(&f), ["Alpha"], "the first press selects the first item");
    k(&mut f, Key::Down);
    f.key(Key::Down, Mods { shift: true, ..Default::default() });
    assert_eq!(selected(&f), ["Documents", "Music"]);
    ctrl(&mut f, "a");
    assert_eq!(selected(&f).len(), 7);
    k(&mut f, Key::Escape);
    assert!(selected(&f).is_empty());
    // typing filters; Enter opens the first match
    ch(&mut f, "docu");
    assert_eq!(names(&f), ["Documents"]);
    k(&mut f, Key::Enter);
    assert_eq!(f.b().dir, root.join("Documents"));
    k(&mut f, Key::Backspace);
    assert!(f.b().dir == *root && selected(&f) == ["Documents"], "going up keeps your place: {:?}", selected(&f));
    f.key(Key::Left, Mods { alt: true, ..Default::default() });
    assert_eq!(f.b().dir, root.join("Documents"));
    f.key(Key::Right, Mods { alt: true, ..Default::default() });
    assert_eq!(f.b().dir, *root);
    // the address bar: a typed path, completion and a file
    ctrl(&mut f, "l");
    assert_eq!(f.focus, Focus::Address);
    ch(&mut f, "~/Docu");
    k(&mut f, Key::Tab);
    assert_eq!(f.address.text, "~/Documents/");
    ch(&mut f, "a.txt");
    k(&mut f, Key::Enter);
    assert!(f.b().dir == root.join("Documents") && selected(&f) == ["a.txt"] && f.focus == Focus::List);
    ctrl(&mut f, "l");
    ch(&mut f, "/no/such/place");
    k(&mut f, Key::Enter);
    assert!(f.status.as_deref().is_some_and(|s| s.contains("nothing at")) && f.b().dir == root.join("Documents"));
    // crumbs, places and tabs
    k(&mut f, Key::Escape);
    press(&mut f, &format!("crumb:{}", root.display()));
    assert_eq!(f.b().dir, *root);
    press(&mut f, &format!("place:{}", root.join("Music").display()));
    assert_eq!(f.b().dir, root.join("Music"));
    ctrl(&mut f, "t");
    assert!(f.tabs.len() == 2 && f.tab == 1 && f.hit("tab:1").is_some());
    press(&mut f, "tab:0");
    assert_eq!(f.tab, 0);
    ctrl(&mut f, "w");
    assert_eq!(f.tabs.len(), 1);
    // middle click opens a folder behind
    f.navigate(root.to_path_buf());
    draw(&mut f);
    let (x, y) = row_point(&f, "Alpha");
    f.middle_click(x, y);
    assert!(f.tabs.len() == 2 && f.tab == 0 && f.tabs[1].b.dir == root.join("Alpha"));
    // hidden files, sorting by size
    ctrl(&mut f, "h");
    assert!(names(&f).contains(&".hidden-file".to_string()));
    ctrl(&mut f, "h");
    f.run(Cmd::SortBy(SortKey::Size));
    draw(&mut f);
    assert_eq!(names(&f)[5], "Beta.bin", "biggest first after the folders");
    f.run(Cmd::SortBy(SortKey::Name));
    // opening files
    pick(&mut f, "readme.txt");
    k(&mut f, Key::Enter);
    assert_eq!(log.borrow().last().unwrap(), &vec!["xdg-open".to_string(), root.join("readme.txt").display().to_string()]);
    ctrl(&mut f, "n");
    assert_eq!(f.new_windows.len(), 1);
    f.run(Cmd::Terminal);
    assert!(log.borrow().last().unwrap()[0] == "sh" || f.status.as_deref() == Some("No terminal is installed"));
    let mut after = Tree::new();
    snapshot(&root, &mut after);
    after.remove(&root.join("broken"));
    assert_eq!(before, after, "looking around changes nothing");
}

#[test]
fn mouse_selection_rubber_band_and_scrolling() {
    let root = fixture("mouse");
    for i in 0..80 {
        put(root.join(format!("many/item{i:02}.txt")), b"x");
    }
    let (mut f, _) = app(&root.join("many"));
    let (x, y) = row_point(&f, "item02.txt");
    f.click(x, y, 1000.0);
    assert_eq!(selected(&f), ["item02.txt"]);
    let (x4, y4) = row_point(&f, "item05.txt");
    f.press(x4, y4, 5000.0, Mods { shift: true, ..Default::default() });
    f.release(x4, y4, Mods::default());
    assert_eq!(selected(&f).len(), 4);
    f.press(x, y, 9000.0, Mods { ctrl: true, ..Default::default() });
    f.release(x, y, Mods::default());
    assert_eq!(selected(&f), ["item03.txt", "item04.txt", "item05.txt"]);
    // dragging from beside the names draws a selection rectangle (from the names it drags the files)
    let l = f.list_rect();
    let top = f.row_rect(6);
    f.press(l.right() - 30.0, top.y + 4.0, 12_000.0, Mods::default());
    assert!(selected(&f).len() <= 1);
    f.mouse_move(l.x + 40.0, top.y + 3.0 * ROW_H);
    f.release(l.x + 40.0, top.y + 3.0 * ROW_H, Mods::default());
    assert!(selected(&f).len() >= 3, "{:?}", selected(&f));
    // wheel and the scroll bar
    f.wheel(100.0);
    draw(&mut f);
    let end = f.t().scroll;
    assert!(end > 1000.0);
    f.press(l.right() - 6.0, l.y + 2.0, 20_000.0, Mods::default());
    f.mouse_move(l.right() - 6.0, l.y + 2.0);
    f.release(l.right() - 6.0, l.y + 2.0, Mods::default());
    assert_eq!(f.t().scroll, 0.0, "the bar can be dragged back to the top");
    k(&mut f, Key::End);
    assert!(f.t().scroll == end && selected(&f) == ["item79.txt"]);
    // the icon view moves across and down
    ctrl(&mut f, "2");
    k(&mut f, Key::Home);
    k(&mut f, Key::Right);
    k(&mut f, Key::Down);
    assert_eq!(f.b().sel, 1 + f.columns());
    let (gx, gy) = row_point(&f, &names(&f)[f.b().sel]);
    f.click(gx, gy, 30_000.0);
    assert_eq!(selected(&f).len(), 1);
    shot(&mut f, "files-grid.png");
}

#[test]
fn create_rename_batch_rename_duplicate_and_undo() {
    let root = fixture("create");
    let (mut f, _) = app(&root);
    f.key(Key::Char("N".into()), Mods { ctrl: true, shift: true, ..Default::default() });
    shot(&mut f, "files-new-folder.png");
    answer_name(&mut f, "Projects");
    assert!(root.join("Projects").is_dir() && selected(&f) == ["Projects"]);
    // a name that exists or is not allowed is explained, not forced
    f.run(Cmd::NewFolder);
    answer_name(&mut f, "Projects");
    assert!(matches!(&f.dialog, Some(Dialog::Name { error: Some(e), .. }) if e.contains("already")));
    ctrl(&mut f, "a");
    ch(&mut f, "a/b");
    k(&mut f, Key::Enter);
    assert!(matches!(&f.dialog, Some(Dialog::Name { error: Some(_), .. })));
    k(&mut f, Key::Escape);
    assert!(f.dialog.is_none() && !root.join("a").exists());
    f.run(Cmd::NewScript);
    answer_name(&mut f, "go.sh");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(root.join("go.sh")).unwrap().permissions().mode() & 0o111, 0o111);
    // renaming selects the name without its ending
    pick(&mut f, "readme.txt");
    k(&mut f, Key::F2);
    ch(&mut f, "notes");
    k(&mut f, Key::Enter);
    assert!(root.join("notes.txt").exists() && !root.join("readme.txt").exists() && selected(&f) == ["notes.txt"]);
    // renaming onto another file is refused
    k(&mut f, Key::F2);
    answer_name(&mut f, "Beta.bin");
    assert!(matches!(&f.dialog, Some(Dialog::Name { error: Some(e), .. }) if e.contains("already")));
    k(&mut f, Key::Escape);
    ctrl(&mut f, "z");
    assert!(root.join("readme.txt").exists() && !root.join("notes.txt").exists(), "{:?}", f.status);
    // several at once
    for n in ["p1.jpg", "p2.jpg", "p3.png"] {
        put(root.join("Pictures").join(n), n.as_bytes());
    }
    f.navigate(root.join("Pictures"));
    ctrl(&mut f, "a");
    k(&mut f, Key::F2);
    answer_name(&mut f, "Holiday");
    assert_eq!(names(&f), ["Holiday 1.jpg", "Holiday 2.jpg", "Holiday 3.png"]);
    ctrl(&mut f, "z");
    assert_eq!(names(&f), ["p1.jpg", "p2.jpg", "p3.png"]);
    pick(&mut f, "p1.jpg");
    f.run(Cmd::Duplicate);
    settle(&mut f);
    assert!(names(&f).contains(&"p1 (2).jpg".to_string()) && read(root.join("Pictures/p1 (2).jpg")) == "p1.jpg");
    ctrl(&mut f, "z");
    assert!(!root.join("Pictures/p1 (2).jpg").exists(), "undoing a copy puts it in the Trash");
    pick(&mut f, "p1.jpg");
    f.run(Cmd::MakeLink);
    assert!(root.join("Pictures").read_dir().unwrap().flatten().any(|e| e.path().symlink_metadata().unwrap().file_type().is_symlink()));
}

#[test]
fn copy_cut_paste_and_conflicts_never_overwrite_without_asking() {
    let root = fixture("paste");
    let (mut f, _) = app(&root);
    pick(&mut f, "readme.txt");
    ctrl(&mut f, "c");
    assert!(f.clipboard.has_files());
    f.navigate(root.join("Documents"));
    ctrl(&mut f, "v");
    settle(&mut f);
    assert!(read(root.join("Documents/readme.txt")).starts_with("Hello") && root.join("readme.txt").exists() && selected(&f) == ["readme.txt"]);
    // pasting again asks
    put(root.join("Documents/readme.txt"), b"mine");
    ctrl(&mut f, "v");
    settle(&mut f);
    assert!(matches!(f.dialog, Some(Dialog::Conflict { .. })), "a question, not an overwrite");
    shot(&mut f, "files-conflict.png");
    assert_eq!(read(root.join("Documents/readme.txt")), "mine");
    // Enter keeps both
    k(&mut f, Key::Enter);
    settle(&mut f);
    assert!(read(root.join("Documents/readme.txt")) == "mine" && read(root.join("Documents/readme (2).txt")).starts_with("Hello"));
    ctrl(&mut f, "v");
    settle(&mut f);
    press(&mut f, "dialog:Skip");
    settle(&mut f);
    assert!(f.status.as_deref().is_some_and(|s| s.contains("1 skipped")), "{:?}", f.status);
    ctrl(&mut f, "v");
    settle(&mut f);
    press(&mut f, "dialog:Replace");
    settle(&mut f);
    assert!(read(root.join("Documents/readme.txt")).starts_with("Hello"));
    // folders merge: files only in the old one stay
    put(root.join("Alpha/Reports/new.md"), b"new");
    put(root.join("Alpha/Reports/q1.md"), b"newer q1");
    f.navigate(root.join("Alpha"));
    pick(&mut f, "Reports");
    ctrl(&mut f, "x");
    f.navigate(root.join("Documents"));
    ctrl(&mut f, "v");
    settle(&mut f);
    press(&mut f, "dialog:Merge");
    settle(&mut f);
    // the next question is about the file inside
    assert!(matches!(&f.dialog, Some(Dialog::Conflict { target, .. }) if target.ends_with("q1.md")), "asks about each file");
    press(&mut f, "dialog:all");
    press(&mut f, "dialog:Skip");
    settle(&mut f);
    assert_eq!((read(root.join("Documents/Reports/q1.md")), read(root.join("Documents/Reports/new.md"))), ("# q1".into(), "new".into()));
    assert!(root.join("Alpha/Reports/q1.md").exists(), "what was skipped was not removed from the source");
    assert!(!f.clipboard.has_files(), "a cut is pasted once");
    // cancel leaves things alone
    pick(&mut f, "a.txt");
    ctrl(&mut f, "c");
    put(root.join("Music/a.txt"), b"keep");
    f.navigate(root.join("Music"));
    ctrl(&mut f, "v");
    settle(&mut f);
    k(&mut f, Key::Escape);
    settle(&mut f);
    assert_eq!(read(root.join("Music/a.txt")), "keep");
    // a folder cannot go inside itself
    f.navigate(root.to_path_buf());
    pick(&mut f, "Documents");
    ctrl(&mut f, "c");
    f.navigate(root.join("Documents/Reports"));
    ctrl(&mut f, "v");
    settle(&mut f);
    assert!(f.status.as_deref().is_some_and(|s| s.contains("inside itself")) && !root.join("Documents/Reports/Documents").exists());
    // moving, and undoing it
    f.navigate(root.to_path_buf());
    pick(&mut f, "Beta.bin");
    ctrl(&mut f, "x");
    f.navigate(root.join("zeta-folder"));
    ctrl(&mut f, "v");
    settle(&mut f);
    assert!(root.join("zeta-folder/Beta.bin").exists() && !root.join("Beta.bin").exists());
    ctrl(&mut f, "z");
    assert!(root.join("Beta.bin").exists() && !root.join("zeta-folder/Beta.bin").exists());
    // permissions and times survive a copy; links stay links
    use std::os::unix::fs::PermissionsExt;
    put(root.join("Alpha/tool"), b"#!/bin/sh\n");
    std::fs::set_permissions(root.join("Alpha/tool"), std::fs::Permissions::from_mode(0o750)).unwrap();
    std::os::unix::fs::symlink("tool", root.join("Alpha/alias")).unwrap();
    f.navigate(root.to_path_buf());
    pick(&mut f, "Alpha");
    ctrl(&mut f, "c");
    f.navigate(root.join("Music"));
    ctrl(&mut f, "v");
    settle(&mut f);
    let m = std::fs::metadata(root.join("Music/Alpha/tool")).unwrap();
    assert_eq!(m.permissions().mode() & 0o777, 0o750);
    assert_eq!(m.modified().unwrap(), std::fs::metadata(root.join("Alpha/tool")).unwrap().modified().unwrap());
    assert_eq!(std::fs::read_link(root.join("Music/Alpha/alias")).unwrap(), Path::new("tool"));
    assert!(!root.join("Music").read_dir().unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("glass-part")));
}

#[test]
fn drag_and_drop_moves_copies_and_trashes() {
    let root = fixture("drag");
    let (mut f, _) = app(&root);
    let drag = |f: &mut Files, from: (f32, f32), to: (f32, f32), m: Mods| {
        f.press(from.0, from.1, 1_000_000.0, Mods::default());
        f.mouse_move(from.0 + 20.0, from.1);
        f.mouse_move(to.0, to.1);
        draw(f);
        f.release(to.0, to.1, m);
        settle(f);
    };
    let from = row_point(&f, "readme.txt");
    let to = row_point(&f, "Alpha");
    drag(&mut f, from, to, Mods::default());
    assert!(root.join("Alpha/readme.txt").exists() && !root.join("readme.txt").exists());
    // Ctrl copies, onto a sidebar place
    let from = row_point(&f, "Beta.bin");
    let to = center(&f, &format!("place:{}", root.join("Music").display()));
    drag(&mut f, from, to, Mods { ctrl: true, ..Default::default() });
    assert!(root.join("Music/Beta.bin").exists() && root.join("Beta.bin").exists());
    // several at once, onto the Trash
    pick(&mut f, "Beta.bin");
    let i = index(&f, "zeta-folder");
    f.b_mut().toggle(i);
    draw(&mut f);
    let from = row_point(&f, "Beta.bin");
    let to = center(&f, "trash");
    drag(&mut f, from, to, Mods::default());
    assert!(!root.join("Beta.bin").exists() && !root.join("zeta-folder").exists());
    assert_eq!(glass_files::trash::list().len(), 2);
    // dropping on nothing in particular does nothing
    let from = row_point(&f, "Music");
    drag(&mut f, from, (600.0, 600.0), Mods::default());
    assert!(root.join("Music").exists());
    // a click on one of several selected items selects only it
    ctrl(&mut f, "a");
    let (x, y) = row_point(&f, "Music");
    f.click(x, y, 2_000_000.0);
    assert_eq!(selected(&f), ["Music"]);
}

#[test]
fn trash_restore_purge_empty_and_protection() {
    let root = fixture("trash");
    let (mut f, _) = app(&root);
    pick(&mut f, "readme.txt");
    // moving to the Trash asks first, and Escape keeps the file
    k(&mut f, Key::Delete);
    assert!(matches!(f.dialog, Some(Dialog::Confirm { .. })));
    shot(&mut f, "files-confirm-trash.png");
    k(&mut f, Key::Escape);
    settle(&mut f);
    assert!(root.join("readme.txt").exists() && f.dialog.is_none());
    k(&mut f, Key::Delete);
    press(&mut f, "dialog:Yes");
    settle(&mut f);
    assert!(!root.join("readme.txt").exists());
    // the freedesktop layout other desktops read
    let bin = glass_files::trash::home_bin();
    let info = read(bin.join("info/readme.txt.trashinfo"));
    assert!(info.starts_with("[Trash Info]\nPath=") && info.contains("DeletionDate="), "{info}");
    assert_eq!(read(bin.join("files/readme.txt")), "Hello from the fixture.\n");
    ctrl(&mut f, "z");
    assert!(root.join("readme.txt").exists() && glass_files::trash::list().is_empty());
    // the same name twice
    pick(&mut f, "readme.txt");
    k(&mut f, Key::Delete);
    press(&mut f, "dialog:Yes");
    settle(&mut f);
    put(root.join("readme.txt"), b"second");
    f.run(Cmd::Refresh);
    pick(&mut f, "readme.txt");
    k(&mut f, Key::Delete);
    press(&mut f, "dialog:Yes");
    settle(&mut f);
    assert_eq!(glass_files::trash::list().len(), 2);
    // names with odd characters come back exactly
    put(root.join("we ird %20 é.txt"), b"odd");
    f.run(Cmd::Refresh);
    pick(&mut f, "we ird %20 é.txt");
    k(&mut f, Key::Delete);
    press(&mut f, "dialog:Yes");
    settle(&mut f);
    press(&mut f, "trash");
    assert_eq!((f.b().kind.clone(), names(&f).len()), (Kind::Trash, 3));
    shot(&mut f, "files-trash.png");
    pick(&mut f, "we ird %20 é.txt");
    let (x, y) = row_point(&f, "we ird %20 é.txt");
    f.right_click(x, y);
    draw(&mut f);
    assert_eq!(menu_labels(&f), ["Restore", "Delete for good", "Properties"]);
    choose(&mut f, "Restore");
    settle(&mut f);
    assert_eq!(read(root.join("we ird %20 é.txt")), "odd");
    // restoring where something else is now asks first
    put(root.join("readme.txt"), b"current");
    pick(&mut f, "readme.txt");
    f.run(Cmd::Restore);
    settle(&mut f);
    assert!(matches!(f.dialog, Some(Dialog::Conflict { .. })));
    press(&mut f, "dialog:Keep both");
    settle(&mut f);
    assert!(read(root.join("readme.txt")) == "current" && root.join("readme (2).txt").exists());
    // delete for good asks
    pick(&mut f, "readme.txt");
    k(&mut f, Key::Delete);
    assert!(matches!(f.dialog, Some(Dialog::Confirm { .. })));
    k(&mut f, Key::Escape);
    assert_eq!(glass_files::trash::list().len(), 1);
    k(&mut f, Key::Delete);
    press(&mut f, "dialog:Yes");
    settle(&mut f);
    assert!(glass_files::trash::list().is_empty());
    // empty, including a read-only folder
    put(root.join("Alpha/locked/inner.txt"), b"x");
    std::fs::set_permissions(root.join("Alpha/locked"), std::os::unix::fs::PermissionsExt::from_mode(0o500)).unwrap();
    f.navigate(root.to_path_buf());
    pick(&mut f, "Alpha");
    k(&mut f, Key::Delete);
    press(&mut f, "dialog:Yes");
    settle(&mut f);
    press(&mut f, "trash");
    press(&mut f, "cmd:Empty Trash");
    press(&mut f, "dialog:Yes");
    settle(&mut f);
    assert!(glass_files::trash::list().is_empty() && !bin.join("files/Alpha").exists(), "{:?}", f.status);
    // Shift+Delete skips the Trash, after asking
    f.navigate(root.to_path_buf());
    pick(&mut f, "Music");
    f.key(Key::Delete, Mods { shift: true, ..Default::default() });
    assert!(root.join("Music").exists());
    press(&mut f, "dialog:Yes");
    settle(&mut f);
    assert!(!root.join("Music").exists() && glass_files::trash::list().is_empty());
    // the home folder itself is protected
    let (_, report) = glass_files::trash::trash(&[root.to_path_buf()], &mut glass_files::ops::Fixed(glass_files::ops::Resolve::Skip));
    assert!(report.errors[0].contains("protected") && root.exists());
}

#[test]
fn archives_compress_extract_passwords_and_stay_inside_their_folder() {
    let root = fixture("archive");
    put(root.join("Documents/Reports/data.csv"), b"a,b\n1,2\n");
    let (mut f, _) = app(&root);
    for (format, ending) in [("ZIP", ".zip"), ("tar.gz", ".tar.gz"), ("tar.zst", ".tar.zst"), ("7-Zip", ".7z"), ("tar.xz", ".tar.xz")] {
        pick(&mut f, "Documents");
        f.run(Cmd::Compress);
        if format == "ZIP" {
            shot(&mut f, "files-compress.png");
        }
        press(&mut f, &format!("dialog:{format}"));
        answer_name(&mut f, "docs");
        settle(&mut f);
        let a = root.join(format!("docs{ending}"));
        assert!(a.is_file(), "{ending}: {:?}", f.status);
        // unpacking: a single top folder is not nested again, and the name does not collide
        pick(&mut f, &format!("docs{ending}"));
        assert!(f.hit("cmd:Extract all").is_some());
        press(&mut f, "cmd:Extract all");
        settle(&mut f);
        let out = root.join("Documents (2)");
        assert_eq!(read(out.join("Reports/data.csv")), "a,b\n1,2\n", "{ending}: {:?}", f.status);
        assert_eq!(selected(&f), ["Documents (2)"]);
        std::fs::remove_dir_all(out).unwrap();
        std::fs::remove_file(a).unwrap();
        f.run(Cmd::Refresh);
    }
    // several files go into a folder named after the archive; opening an archive unpacks it
    pick(&mut f, "readme.txt");
    let i = index(&f, "Beta.bin");
    f.b_mut().toggle(i);
    f.run(Cmd::Compress);
    answer_name(&mut f, "pair");
    settle(&mut f);
    pick(&mut f, "pair.zip");
    k(&mut f, Key::Enter);
    settle(&mut f);
    assert!(root.join("pair/readme.txt").exists() && root.join("pair/Beta.bin").exists());
    // a password
    let ok = std::process::Command::new("7z").current_dir(&*root).args(["a", "-psecret", "-mem=AES256", "locked.zip", "readme.txt"]).output().is_ok_and(|o| o.status.success());
    if ok {
        std::fs::create_dir_all(root.join("zeta-folder")).unwrap();
        std::fs::rename(root.join("locked.zip"), root.join("zeta-folder/locked.zip")).unwrap();
        f.navigate(root.join("zeta-folder"));
        pick(&mut f, "locked.zip");
        f.run(Cmd::ExtractHere);
        settle(&mut f);
        assert!(matches!(f.dialog, Some(Dialog::Password { wrong: false, .. })), "{:?}", f.status);
        ch(&mut f, "nope");
        k(&mut f, Key::Enter);
        settle(&mut f);
        assert!(matches!(f.dialog, Some(Dialog::Password { wrong: true, .. })), "{:?}", f.status);
        ch(&mut f, "secret");
        shot(&mut f, "files-password.png");
        k(&mut f, Key::Enter);
        settle(&mut f);
        assert!(f.dialog.is_none() && read(root.join("zeta-folder/readme.txt")).starts_with("Hello"), "{:?}", f.status);
        assert_eq!(names(&f), ["locked.zip", "readme.txt"], "no leftover folders");
    }
    // an archive trying to write outside its folder cannot
    put(root.join("evil/inner/x.txt"), b"x");
    put(root.join("evil/escaped.txt"), b"pwned");
    let made = std::process::Command::new("zip").current_dir(root.join("evil/inner")).args(["-q", "bad.zip", "x.txt", "../escaped.txt"]).status().is_ok_and(|s| s.success());
    if made {
        let place = root.join("Pictures/in");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::rename(root.join("evil/inner/bad.zip"), place.join("bad.zip")).unwrap();
        f.navigate(place.clone());
        pick(&mut f, "bad.zip");
        f.run(Cmd::ExtractHere);
        settle(&mut f);
        assert!(!root.join("Pictures/escaped.txt").exists() && !place.join("../escaped.txt").exists(), "nothing outside the folder");
    }
    // a broken archive is reported and leaves nothing
    put(root.join("Alpha/broken.zip"), b"this is not a zip");
    f.navigate(root.join("Alpha"));
    pick(&mut f, "broken.zip");
    f.run(Cmd::ExtractHere);
    settle(&mut f);
    assert!(f.status.is_some() && names(&f) == ["broken.zip"], "{:?} {:?}", f.status, names(&f));
}

#[test]
fn search_looks_below_and_filters_here() {
    let root = fixture("search");
    put(root.join("Documents/Reports/deep/Quarterly Report.pdf"), b"%PDF");
    put(root.join(".hidden-dir/report-secret.txt"), b"x");
    let (mut f, _) = app(&root);
    ctrl(&mut f, "f");
    ch(&mut f, "report");
    assert!(names(&f).is_empty(), "typing filters this folder only");
    k(&mut f, Key::Enter);
    settle(&mut f);
    assert!(matches!(f.b().kind, Kind::Search(_)));
    assert_eq!(names(&f), ["Reports", "Quarterly Report.pdf"]);
    shot(&mut f, "files-search.png");
    pick(&mut f, "Quarterly Report.pdf");
    f.run(Cmd::ShowInFolder);
    assert!(f.b().dir == root.join("Documents/Reports/deep") && selected(&f) == ["Quarterly Report.pdf"] && f.b().kind == Kind::Folder);
    f.key(Key::Left, Mods { alt: true, ..Default::default() });
    settle(&mut f);
    assert!(matches!(f.b().kind, Kind::Search(_)), "back returns to the results");
    k(&mut f, Key::Escape);
    assert!(f.b().kind == Kind::Folder && f.b().dir == *root);
}

#[test]
fn menus_open_with_properties_and_programs() {
    let root = fixture("menus");
    put(root.join("clip.mp4"), b"x");
    put(root.join("doc.pdf"), b"%PDF-1.7");
    put(root.join("tool.sh"), b"#!/bin/sh\necho hi\n");
    std::fs::set_permissions(root.join("tool.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let (mut f, log) = app(&root);
    let da = |id: &str, name: &str, mimes: &[&str], browser: bool| DesktopApp { id: id.into(), name: name.into(), argv: vec![id.trim_end_matches(".desktop").into()], mime: mimes.iter().map(|s| s.to_string()).collect(), browser, ..Default::default() };
    f.apps = vec![da("editor.desktop", "Editor", &["text/plain"], false), da("firefox.desktop", "Firefox", &["text/html"], true), da("mpv.desktop", "mpv", &["video/mp4"], false), da("vlc.desktop", "VLC", &["video/mp4"], false)];
    let last = |log: &Log| log.borrow().last().unwrap().clone();
    for (file, want) in [("clip.mp4", "vlc"), ("doc.pdf", "firefox"), ("readme.txt", "editor")] {
        pick(&mut f, file);
        k(&mut f, Key::Enter);
        assert_eq!(last(&log), vec![want.to_string(), root.join(file).display().to_string()], "{file}");
    }
    let (x, y) = row_point(&f, "clip.mp4");
    f.right_click(x, y);
    draw(&mut f);
    let m = menu_labels(&f);
    for want in ["Open with VLC", "Open with mpv", "Open with another application…", "Always open .mp4 files with…", "Compress…", "Cut", "Copy", "Copy path", "Rename", "Move to Trash", "Delete for good", "Properties"] {
        assert!(m.iter().any(|x| x == want), "missing {want}: {m:?}");
    }
    shot(&mut f, "files-open-with.png");
    choose(&mut f, "Open with mpv");
    assert_eq!(last(&log)[0], "mpv");
    f.right_click(x, y);
    draw(&mut f);
    choose(&mut f, "Always open .mp4 files with…");
    ch(&mut f, "mpv");
    k(&mut f, Key::Enter);
    assert!(read(glass_ui::mime::glass_list()).contains("video/mp4=mpv.desktop;"));
    // folder menu, pinning, the empty-space menu
    let (x, y) = row_point(&f, "Alpha");
    f.right_click(x, y);
    draw(&mut f);
    assert!(menu_labels(&f).iter().any(|l| l == "Open in terminal"));
    choose(&mut f, "Pin to sidebar");
    assert!(f.hit(&format!("pin:{}", root.join("Alpha").display())).is_some() && read(glass_ui::settings::config_dir().join("files-pins.txt")).contains("Alpha"));
    let (px, py) = center(&f, &format!("pin:{}", root.join("Alpha").display()));
    f.right_click(px, py);
    draw(&mut f);
    choose(&mut f, "Unpin from sidebar");
    assert!(f.pins.is_empty());
    let l = f.list_rect();
    f.right_click(l.x + 300.0, l.bottom() - 40.0);
    draw(&mut f);
    assert!(menu_labels(&f).iter().any(|l| l == "New folder") && f.b().selected.is_empty());
    shot(&mut f, "files-space-menu.png");
    choose(&mut f, "Sort by…");
    choose(&mut f, "Sort by size");
    assert_eq!(f.b().sort.key, SortKey::Size);
    f.run(Cmd::SortBy(SortKey::Name));
    // the command bar's drop-downs
    press(&mut f, "cmd:New");
    choose(&mut f, "New text file");
    answer_name(&mut f, "fresh.txt");
    assert!(root.join("fresh.txt").exists());
    press(&mut f, "cmd:View");
    choose(&mut f, "Preview pane");
    pick(&mut f, "readme.txt");
    assert!(f.preview && f.preview_w() > 0.0);
    shot(&mut f, "files-preview.png");
    // programs ask before running
    pick(&mut f, "tool.sh");
    k(&mut f, Key::Enter);
    assert!(matches!(f.dialog, Some(Dialog::Confirm { .. })));
    press(&mut f, "dialog:Open");
    assert_eq!(last(&log)[0], "editor");
    pick(&mut f, "tool.sh");
    k(&mut f, Key::Enter);
    press(&mut f, "dialog:Yes");
    assert!(last(&log)[0] == "sh" && last(&log).last().unwrap().ends_with("tool.sh"));
    // properties: sizes, permissions
    pick(&mut f, "Documents");
    f.key(Key::Enter, Mods { alt: true, ..Default::default() });
    draw(&mut f);
    let Some(Dialog::Props(p)) = &f.dialog else { panic!("no properties") };
    let measured = {
        let m = p.size.lock().unwrap();
        (m.bytes, m.items)
    };
    assert_eq!(measured, (9, 4));
    shot(&mut f, "files-properties.png");
    k(&mut f, Key::Escape);
    pick(&mut f, "readme.txt");
    f.run(Cmd::Properties);
    draw(&mut f);
    press(&mut f, "dialog:tab:1");
    press(&mut f, "dialog:bit4");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(root.join("readme.txt")).unwrap().permissions().mode() & 0o004, 0, "others can no longer read");
    press(&mut f, "dialog:run");
    assert!(std::fs::metadata(root.join("readme.txt")).unwrap().permissions().mode() & 0o100 != 0);
    press(&mut f, "dialog:Close");
    assert!(f.dialog.is_none());
}

#[test]
fn a_stopped_copy_leaves_no_half_files_and_changes_show_up() {
    let root = fixture("stop");
    put(root.join("big/blob"), &vec![7u8; 40 << 20]);
    struct StopAfter(u64, u64);
    impl glass_files::ops::Observer for StopAfter {
        fn conflict(&mut self, _: &Path, _: &Path) -> glass_files::ops::Answer {
            unreachable!()
        }
        fn progress(&mut self, p: &glass_files::ops::Progress) {
            self.1 = p.done_bytes;
        }
        fn cancelled(&self) -> bool {
            self.1 > self.0
        }
    }
    // stop as soon as some of it was copied
    let mut stop = StopAfter(1 << 20, 0);
    let started = Instant::now();
    let (done, report) = glass_files::ops::copy(&[root.join("big/blob")], &root.join("Alpha"), &mut stop);
    if report.cancelled {
        assert_eq!(done, glass_files::ops::Done::Created(vec![]));
        assert_eq!(std::fs::read_dir(root.join("Alpha")).unwrap().count(), 0, "no partial file ({:?})", started.elapsed());
    }
    // another program changing the folder is noticed
    let (mut f, _) = app(&root.join("Alpha"));
    std::thread::sleep(Duration::from_millis(950));
    put(root.join("Alpha/appeared.txt"), b"x");
    f.tick();
    std::thread::sleep(Duration::from_millis(950));
    f.tick();
    assert!(names(&f).contains(&"appeared.txt".to_string()), "{:?}", names(&f));
}

#[test]
fn drawing_every_size_empty_states_and_contrast() {
    let root = fixture("draw");
    let (mut f, _) = app(&root);
    for (w, h) in [(220.0, 160.0), (420.0, 300.0), (640.0, 400.0), (900.0, 560.0), (1600.0, 900.0)] {
        f.resize(w, h);
        draw(&mut f);
        ctrl(&mut f, "2");
        ctrl(&mut f, "1");
    }
    f.resize(1000.0, 640.0);
    shot(&mut f, "files-home.png");
    f.run(Cmd::NewTab);
    f.navigate(root.join("Pictures"));
    shot(&mut f, "files-empty-folder-tabs.png");
    f.navigate(root.join("missing"));
    assert!(f.b().error.is_some());
    shot(&mut f, "files-missing.png");
    let t = Tokens::from_settings(&Settings::default());
    let dim = [t.text_dim[0], t.text_dim[1], t.text_dim[2]];
    assert!(contrast(dim, [22, 26, 38]) >= 4.5, "dim text on the panel");
}

mod fake_bluetooth {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue};
    pub struct Device(pub &'static str, pub bool);
    #[zbus::interface(name = "org.bluez.Device1")]
    impl Device {
        #[zbus(property)]
        fn alias(&self) -> String {
            self.0.into()
        }
        #[zbus(property)]
        fn address(&self) -> String {
            format!("AA:BB:CC:DD:EE:{:02}", self.0.len())
        }
        #[zbus(property)]
        fn paired(&self) -> bool {
            true
        }
        #[zbus(property, name = "UUIDs")]
        fn uuids(&self) -> Vec<String> {
            if self.1 { vec!["00001105-0000-1000-8000-00805f9b34fb".into()] } else { vec![] }
        }
    }
    pub struct Client(pub Arc<Mutex<Vec<String>>>);
    #[zbus::interface(name = "org.bluez.obex.Client1")]
    impl Client {
        fn create_session(&self, to: String, args: HashMap<String, OwnedValue>) -> OwnedObjectPath {
            self.0.lock().unwrap().push(format!("session {to} {}", args.contains_key("Target")));
            ObjectPath::try_from("/org/bluez/obex/client/session0").unwrap().into()
        }
        fn remove_session(&self, _s: ObjectPath<'_>) {
            self.0.lock().unwrap().push("closed".into());
        }
    }
    pub struct Push(pub Arc<Mutex<Vec<String>>>);
    #[zbus::interface(name = "org.bluez.obex.ObjectPush1")]
    impl Push {
        fn send_file(&self, file: String) -> (OwnedObjectPath, HashMap<String, OwnedValue>) {
            self.0.lock().unwrap().push(format!("send {}", file.rsplit('/').next().unwrap()));
            (ObjectPath::try_from("/org/bluez/obex/client/session0/transfer0").unwrap().into(), HashMap::new())
        }
    }
    pub struct Transfer;
    #[zbus::interface(name = "org.bluez.obex.Transfer1")]
    impl Transfer {
        #[zbus(property)]
        fn status(&self) -> String {
            "complete".into()
        }
        #[zbus(property)]
        fn transferred(&self) -> u64 {
            5
        }
    }
}

#[test]
fn send_with_bluetooth_from_the_file_menu() {
    use fake_bluetooth::*;
    let root = fixture("bluetooth");
    let mut daemon = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(std::process::Stdio::piped()).spawn().expect("dbus-daemon");
    let mut addr = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(daemon.stdout.take().unwrap()), &mut addr).unwrap();
    let addr = addr.trim().to_string();
    let log: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let connect = || zbus::blocking::connection::Builder::address(addr.as_str()).unwrap();
    let _bluez = connect().serve_at("/", zbus::fdo::ObjectManager).unwrap().serve_at("/org/bluez/hci0/dev_1", Device("My Phone", true)).unwrap().serve_at("/org/bluez/hci0/dev_2", Device("Speaker", false)).unwrap().name("org.bluez").unwrap().build().unwrap();
    let _obex = connect().serve_at("/org/bluez/obex", Client(log.clone())).unwrap().serve_at("/org/bluez/obex/client/session0", Push(log.clone())).unwrap().serve_at("/org/bluez/obex/client/session0/transfer0", Transfer).unwrap().name("org.bluez.obex").unwrap().build().unwrap();
    unsafe {
        std::env::set_var("GLASS_BLUEZ_BUS", &addr);
        std::env::set_var("GLASS_OBEX_BUS", &addr);
    }
    let (mut f, _) = app(&root);
    f.bluetooth = true;
    pick(&mut f, "readme.txt");
    let (x, y) = row_point(&f, "readme.txt");
    f.right_click(x, y);
    draw(&mut f);
    choose(&mut f, "Send with Bluetooth…");
    assert_eq!(menu_labels(&f), ["Send to My Phone"], "only devices that accept files");
    choose(&mut f, "Send to My Phone");
    settle(&mut f);
    assert_eq!(*log.lock().unwrap(), ["session AA:BB:CC:DD:EE:08 true", "send readme.txt", "closed"]);
    assert!(f.status.as_deref().is_some_and(|s| s.starts_with("Sent 1 item to My Phone")), "{:?}", f.status);
    unsafe {
        std::env::remove_var("GLASS_BLUEZ_BUS");
        std::env::remove_var("GLASS_OBEX_BUS");
    }
    let _ = daemon.kill();
    let _ = daemon.wait();
}

/// Needs a Wayland session with data control: run inside `glass-session --headless --spawn <this test> --ignored`.
#[test]
#[ignore = "needs a Wayland session (see docs/FILES.md)"]
fn system_clipboard_round_trip() {
    use glass_files::clip::{Clipboard, Files as Copied, System};
    assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
    let mut c = System;
    for cut in [false, true] {
        let files = Copied { paths: vec!["/tmp/a b.txt".into(), "/tmp/é#1".into()], cut };
        c.set(&files).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(c.has_files());
        assert_eq!(c.get(), Some(files));
        if let Ok(o) = std::process::Command::new("wl-paste").args(["-n", "-t", "text/uri-list"]).output() {
            assert_eq!(String::from_utf8_lossy(&o.stdout).trim_end(), "file:///tmp/a%20b.txt\r\nfile:///tmp/%C3%A9%231", "what other programs read");
        }
    }
    c.set_text("just text").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(!c.has_files() && c.get().is_none());
    println!("system clipboard ok");
}

#[test]
fn properties_window_renames_sets_permissions_default_app_and_checks_sums() {
    use std::os::unix::fs::PermissionsExt;
    let root = fixture("props");
    let (mut f, _) = app(&root);
    let editor = |id: &str, name: &str| glass_ui::apps::DesktopApp { id: id.into(), name: name.into(), mime: vec!["text/plain".into()], argv: vec![id.into()], ..Default::default() };
    f.apps = vec![editor("one.desktop", "Editor One"), editor("two.desktop", "Editor Two")];
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o7777;
    pick(&mut f, "readme.txt");
    let (x, y) = row_point(&f, "readme.txt");
    f.right_click(x, y);
    draw(&mut f);
    choose(&mut f, "Properties");
    draw(&mut f);
    let props = |f: &Files| match &f.dialog {
        Some(Dialog::Props(p)) => (p.info.clone(), p.default_app.clone(), p.notice.clone()),
        _ => panic!("no properties"),
    };
    let labels: Vec<&str> = props(&f).0.iter().map(|i| i.0).collect();
    for want in ["Type", "Location", "Created", "Modified", "Opened", "Changed", "Disk", "Free space"] {
        assert!(labels.contains(&want), "{want} in {labels:?}");
    }
    shot(&mut f, "files-props-general.png");
    // rename from the window
    press(&mut f, "dialog:name");
    ch(&mut f, "hello");
    assert!(matches!(&f.dialog, Some(Dialog::Props(p)) if p.renamed()));
    k(&mut f, Key::Enter);
    assert!(root.join("hello.txt").exists() && !root.join("readme.txt").exists(), "the ending is kept");
    // a name that is taken is refused, and said
    press(&mut f, "dialog:name");
    k(&mut f, Key::End);
    for _ in 0..20 {
        k(&mut f, Key::Backspace);
    }
    ch(&mut f, "Beta.bin");
    press(&mut f, "dialog:Rename");
    assert!(root.join("hello.txt").exists() && props(&f).2.is_some_and(|n| n.1));
    k(&mut f, Key::Escape);
    // permissions, including the special bits
    press(&mut f, "dialog:tab:1");
    let before = mode(&root.join("hello.txt"));
    press(&mut f, "dialog:bit2");
    assert_eq!(mode(&root.join("hello.txt")), before ^ 0o002);
    press(&mut f, "dialog:bit2000");
    assert!(mode(&root.join("hello.txt")) & 0o2000 != 0);
    press(&mut f, "dialog:bit2000");
    shot(&mut f, "files-props-permissions.png");
    // the group list offers your groups
    if matches!(&f.dialog, Some(Dialog::Props(p)) if p.groups.len() > 1) {
        let (gid, other) = match &f.dialog {
            Some(Dialog::Props(p)) => (p.group, p.groups.iter().find(|g| g.0 != p.group).unwrap().0),
            _ => unreachable!(),
        };
        press(&mut f, "dialog:group");
        shot(&mut f, "files-props-group.png");
        press(&mut f, &format!("dialog:gid:{other}"));
        use std::os::unix::fs::MetadataExt;
        assert_eq!(std::fs::metadata(root.join("hello.txt")).unwrap().gid(), other);
        press(&mut f, "dialog:group");
        press(&mut f, &format!("dialog:gid:{gid}"));
        assert_eq!(std::fs::metadata(root.join("hello.txt")).unwrap().gid(), gid);
    }
    // the default application
    press(&mut f, "dialog:tab:2");
    let was = props(&f).1.expect("a default");
    let other = if was == "one.desktop" { 1 } else { 0 };
    press(&mut f, &format!("dialog:app:{other}"));
    assert_ne!(props(&f).1, Some(was));
    assert!(read(base_of(&root).join("config/glass-mimeapps.list")).contains("text/plain="));
    shot(&mut f, "files-props-open-with.png");
    // checksums: calculated on request, and a pasted one is checked
    press(&mut f, "dialog:tab:3");
    press(&mut f, "dialog:sum:2");
    f.tick();
    draw(&mut f);
    let sum = match &f.dialog {
        Some(Dialog::Props(p)) => match &p.sums[2] {
            glass_files::props::Sum::Done(v) => v.clone(),
            _ => panic!("no SHA-256"),
        },
        _ => unreachable!(),
    };
    assert_eq!(sum.len(), 64);
    press(&mut f, "dialog:copysum:2");
    press(&mut f, "dialog:compare");
    ctrl(&mut f, "v");
    let verdict = |f: &Files| match &f.dialog {
        Some(Dialog::Props(p)) => p.verdict(),
        _ => None,
    };
    assert!(verdict(&f).is_some_and(|v| v.1 && v.0.contains("Matches the SHA-256")), "{:?}", verdict(&f));
    shot(&mut f, "files-props-checksums.png");
    k(&mut f, Key::Backspace);
    ch(&mut f, if sum.ends_with('0') { "1" } else { "0" });
    assert!(verdict(&f).is_some_and(|v| !v.1 && v.0.contains("NOT")));
    press(&mut f, "dialog:Close");
    assert!(f.dialog.is_none());
    // a folder: apply to everything inside, after a second click; programs stay programs
    put(root.join("Alpha/in/run.sh"), b"#!/bin/sh\n");
    put(root.join("Alpha/in/data"), b"x");
    std::fs::set_permissions(root.join("Alpha/in/run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    f.run(Cmd::Refresh);
    pick(&mut f, "Alpha");
    f.run(Cmd::Properties);
    draw(&mut f);
    press(&mut f, "dialog:tab:1");
    press(&mut f, "dialog:bit40");
    press(&mut f, "dialog:bit4");
    let want = mode(&root.join("Alpha"));
    assert_eq!(want & 0o044, 0, "{want:o}");
    press(&mut f, "dialog:recursive");
    assert_ne!(mode(&root.join("Alpha/in/data")) & 0o044, 0, "nothing happens on the first click");
    shot(&mut f, "files-props-folder.png");
    press(&mut f, "dialog:recursive");
    settle(&mut f);
    assert_eq!(mode(&root.join("Alpha/in/data")) & 0o177, 0o000 | (want & 0o066), "{:o}", mode(&root.join("Alpha/in/data")));
    assert!(mode(&root.join("Alpha/in/run.sh")) & 0o100 != 0);
    assert!(mode(&root.join("Alpha/in")) & 0o500 == 0o500);
    k(&mut f, Key::Escape);
    // several items at once
    ctrl(&mut f, "a");
    f.run(Cmd::Properties);
    draw(&mut f);
    assert!(matches!(&f.dialog, Some(Dialog::Props(p)) if p.entries.len() > 3 && p.tabs() == [0, 1]));
    shot(&mut f, "files-props-many.png");
    k(&mut f, Key::Escape);
    assert!(f.dialog.is_none());
}

#[test]
fn sort_by_button_and_trash_question_in_narrow_windows() {
    let root = fixture("sortby");
    let (mut f, _) = app(&root);
    press(&mut f, "cmd:Sort");
    assert!(menu_labels(&f).iter().any(|l| l == "Sort by size"));
    shot(&mut f, "files-sort-by.png");
    choose(&mut f, "Sort by size");
    press(&mut f, "cmd:Sort");
    choose(&mut f, "Ascending");
    assert!(f.b().sort.key == SortKey::Size && !f.b().sort.descending);
    // still there when the window is narrow
    for w in [560.0, 420.0, 340.0] {
        f.resize(w, 500.0);
        draw(&mut f);
        press(&mut f, "cmd:Sort");
        assert!(f.menu.is_some(), "width {w}");
        k(&mut f, Key::Escape);
        shot(&mut f, &format!("files-sort-{}.png", w as u32));
    }
    f.resize(1000.0, 640.0);
    // the command bar's Delete asks, and Cancel keeps everything
    pick(&mut f, "Music");
    press(&mut f, "cmd:Delete");
    press(&mut f, "dialog:Cancel");
    assert!(root.join("Music").exists() && f.dialog.is_none());
    // tiny windows still draw the Properties window
    f.run(Cmd::Properties);
    for (w, h) in [(300.0, 240.0), (90.0, 60.0), (1.0, 1.0)] {
        f.resize(w, h);
        for tab in 0..2 {
            draw(&mut f);
            let _ = tab;
            k(&mut f, Key::Tab);
        }
    }
}
fn base_of(root: &Path) -> std::path::PathBuf {
    root.parent().unwrap().to_path_buf()
}

/// `cargo test --release -p glass-files --test files -- --ignored draw_time --nocapture`
#[test]
#[ignore = "timing"]
fn draw_time_at_large_sizes() {
    let fx = fixture("timing");
    let (mut f, _) = app(&fx.root);
    for (w, h) in [(1008u32, 682u32), (3440, 1390)] {
        f.resize(w as f32, h as f32);
        let mut c = Canvas::new(w, h);
        f.render(&mut c);
        let t = std::time::Instant::now();
        for _ in 0..20 {
            c.resize(w, h);
            f.render(&mut c);
        }
        println!("{w}x{h}: {:.1} ms per draw", t.elapsed().as_secs_f64() * 1000.0 / 20.0);
    }
}

#[test]
fn the_side_buttons_go_through_the_folders_visited() {
    let fx = fixture("sidebuttons");
    let (mut a, _) = app(&fx.root);
    draw(&mut a);
    let start = a.b().dir.clone();
    let sub = start.join("sidebutton-folder");
    std::fs::create_dir_all(&sub).unwrap();
    a.navigate(sub.clone());
    a.side_button(false);
    assert_eq!(a.b().dir, start);
    a.side_button(true);
    assert_eq!(a.b().dir, sub);
    a.run(Cmd::Properties);
    a.side_button(false);
    assert!(a.dialog.is_none() && a.b().dir == sub, "back closes the dialog first");
}

#[test]
fn folders_and_files_take_chosen_icons_that_follow_renames() {
    let fx = fixture("icons");
    let (mut a, _) = app(&fx.root);
    draw(&mut a);
    let start = a.b().dir.clone();
    let folder = start.join("icon-folder");
    std::fs::create_dir_all(&folder).unwrap();
    a.reveal(std::slice::from_ref(&folder));
    draw(&mut a);
    a.run(Cmd::ChangeIcon);
    draw(&mut a);
    a.dialog_button("icon:music");
    a.dialog_button("color:pink");
    draw(&mut a);
    shot(&mut a, "files-change-icon.png");
    a.dialog_button("Done");
    assert!(a.dialog.is_none());
    assert_eq!(glass_ui::glyphs::chosen(&folder.display().to_string()).as_deref(), Some("music:pink"));
    draw(&mut a);
    shot(&mut a, "files-custom-icon.png");
    let renamed = glass_files::ops::rename(&folder, "songs").unwrap();
    assert_eq!(glass_ui::glyphs::chosen(&renamed.display().to_string()).as_deref(), Some("music:pink"));
    a.run(Cmd::Refresh);
    a.reveal(std::slice::from_ref(&renamed));
    a.run(Cmd::ChangeIcon);
    a.dialog_button("Default");
    a.dialog_button("Done");
    assert_eq!(glass_ui::glyphs::chosen(&renamed.display().to_string()), None);
}

#[test]
fn files_is_the_file_picker() {
    use glass_ui::picker::{Answer, Filter, Mode, Request};
    let root = fixture("pick");
    put(root.join("photo.PNG"), b"png");
    let shot = |f: &mut Files, name: &str| {
        let mut c = Canvas::new(f.w as u32, f.h as u32);
        c.start_audit();
        f.render(&mut c);
        assert!(c.text_faults().is_empty(), "{name} {}x{}: {:?}", f.w, f.h, c.text_faults());
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            c.save_png(&Path::new(&dir).join(format!("pick-{name}.png"))).unwrap();
        }
    };
    let names = |f: &Files| f.b().visible().iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    let click = |f: &mut Files, name: &str, at: f64| {
        let i = f.b().visible().iter().position(|e| e.name == name).unwrap_or_else(|| panic!("{name} not listed: {:?}", f.b().visible().len()));
        let r = f.row_rect(i);
        f.click(r.x + 40.0, r.y + r.h / 2.0, at);
        draw(f);
    };
    let press = |f: &mut Files, hit: &str| {
        draw(f);
        let r = f.hit(hit).unwrap_or_else(|| panic!("{hit} not drawn"));
        f.click(r.x + r.w / 2.0, r.y + r.h / 2.0, 90_000.0);
        draw(f);
    };
    let answer = |f: &Files| f.choosing.as_ref().unwrap().done.clone().expect("answered");

    // opening: only the chosen kind (and folders) is shown; a second kind shows the rest
    let (mut f, log) = app(&root);
    f.choose(Request { title: "Pick a picture".into(), filters: vec![Filter::new("Pictures", &["*.png"]), Filter::new("All files", &["*"])], ..Default::default() });
    draw(&mut f);
    assert_eq!(f.title(), "Pick a picture");
    assert!(names(&f).contains(&"photo.PNG".to_string()) && !names(&f).contains(&"readme.txt".to_string()) && names(&f).contains(&"Documents".to_string()), "{:?}", names(&f));
    shot(&mut f, "open");
    // nothing chosen yet: Open says so and stays
    press(&mut f, "choose-accept");
    assert!(!f.quit && f.status.is_some());
    press(&mut f, "choose-filter");
    assert!(names(&f).contains(&"readme.txt".to_string()));
    // a double click answers, and nothing is launched
    click(&mut f, "readme.txt", 1000.0);
    click(&mut f, "readme.txt", 1100.0);
    assert!(f.quit && answer(&f) == Some(Answer::of(&[root.join("readme.txt")], 1)), "{:?}", answer(&f));
    assert!(log.borrow().is_empty());

    // folders are entered, the filter stays, Enter accepts several
    let (mut f, _) = app(&root);
    f.choose(Request { multiple: true, accept: "_Upload".into(), ..Default::default() });
    assert_eq!(f.accept_label(), "Upload");
    draw(&mut f);
    click(&mut f, "Documents", 1000.0);
    click(&mut f, "Documents", 1100.0);
    assert!(f.b().dir == root.join("Documents") && !f.quit);
    f.navigate(root.to_path_buf());
    draw(&mut f);
    click(&mut f, "Beta.bin", 5000.0);
    f.key(Key::Down, Mods { shift: true, ..Default::default() });
    f.key(Key::Enter, Mods::default());
    assert_eq!(answer(&f).unwrap().paths().len(), 2);

    // saving: the name is offered, typed over, and an existing file is only replaced on a second yes
    let (mut f, _) = app(&root);
    f.choose(Request { mode: Mode::Save, name: "report.txt".into(), dir: Some(root.join("Documents")), filters: vec![Filter::new("Text", &["*.txt"])], ..Default::default() });
    draw(&mut f);
    assert!(f.focus == Focus::Name && f.b().dir == root.join("Documents"));
    shot(&mut f, "save");
    // only the stem is selected, so typing keeps ".txt"
    for ch in "a".chars() {
        f.key(Key::Char(ch.to_string()), Mods::default());
    }
    f.key(Key::Enter, Mods::default());
    assert!(!f.quit && f.accept_label() == "Replace", "{:?}", f.status);
    shot(&mut f, "save-replace");
    press(&mut f, "choose-accept");
    assert_eq!(answer(&f).unwrap().paths(), [root.join("Documents/a.txt")]);
    let (mut f, _) = app(&root);
    f.choose(Request { mode: Mode::Save, name: "new.txt".into(), ..Default::default() });
    f.key(Key::Enter, Mods::default());
    assert_eq!(answer(&f).unwrap().paths(), [root.join("new.txt")]);
    assert!(!root.join("new.txt").exists(), "the picker writes nothing itself");

    // a folder: files are not offered; with nothing selected, the folder shown is the answer
    let (mut f, _) = app(&root);
    f.choose(Request { mode: Mode::Folder, ..Default::default() });
    draw(&mut f);
    assert!(names(&f).iter().all(|n| root.join(n).is_dir()), "{:?}", names(&f));
    shot(&mut f, "folder");
    press(&mut f, "choose-accept");
    assert_eq!(answer(&f).unwrap().paths(), [root.to_path_buf()]);

    // Escape and Cancel say no; narrow windows still have both buttons inside them
    let (mut f, _) = app(&root);
    f.choose(Request { mode: Mode::Save, name: "x".into(), filters: vec![Filter::new("A very long name for one kind of file", &["*"])], ..Default::default() });
    f.resize(520.0, 360.0);
    shot(&mut f, "narrow");
    for hit in ["choose-accept", "choose-cancel", "choose-name"] {
        let r = f.hit(hit).unwrap();
        assert!(r.x >= 0.0 && r.right() <= 520.0 && r.bottom() <= 360.0, "{hit} {r:?}");
    }
    f.key(Key::Escape, Mods::default());
    assert_eq!(answer(&f), None);
}

#[test]
fn clicking_in_a_text_box_moves_the_cursor_there() {
    use glass_ui::picker::{Mode, Request};
    let fix = fixture("boxes");
    let root = fix.root.as_path();
    // where the boundary after `before` is, in a box whose words start 12 in from its left
    let at = |f: &mut Files, hit: &str, before: &str| {
        let mut c = draw(f);
        let r = f.hit(hit).unwrap_or_else(|| panic!("no control {hit}"));
        (r.x + 12.0 + c.text_width(before, 14.0, false), r.y + r.h / 2.0)
    };
    // saving: the name box
    let (mut f, _) = app(root);
    f.choose(Request { mode: Mode::Save, name: "report.txt".into(), dir: Some(root.join("Documents")), ..Default::default() });
    let (x, y) = at(&mut f, "choose-name", "rep");
    f.click(x, y, 1000.0);
    ch(&mut f, "X");
    assert_eq!(f.choosing.as_ref().unwrap().name.text, "repXort.txt");
    // a drag selects; typing replaces what was selected
    let (a, y) = at(&mut f, "choose-name", "");
    let (b, _) = at(&mut f, "choose-name", "repX");
    f.press(a, y, 9000.0, Mods::default());
    f.mouse_move(b, y);
    f.release(b, y, Mods::default());
    ch(&mut f, "My ");
    assert_eq!(f.choosing.as_ref().unwrap().name.text, "My ort.txt");
    // the path bar: the first click selects all of it, the next one places the cursor
    let (mut f, _) = app(root);
    press(&mut f, "address");
    let path = root.display().to_string();
    assert_eq!(f.address.text, path);
    // the end of a long path is in view; typing at the end of the cursor's place goes there
    f.key(Key::Home, Mods::default());
    let (x, y) = at(&mut f, "address", "/tm");
    f.click(x, y, 20_000.0);
    ch(&mut f, "Q");
    assert_eq!(f.address.text, format!("/tmQ{}", &path[3..]));
    k(&mut f, Key::Escape);
    // search
    press(&mut f, "search");
    ch(&mut f, "abcd");
    let (x, y) = at(&mut f, "search", "ab");
    f.click(x, y, 30_000.0);
    ch(&mut f, "Z");
    assert_eq!(f.search_text.text, "abZcd");
    k(&mut f, Key::Escape);
    // renaming
    let (mut f, _) = app(root);
    f.navigate(root.to_path_buf());
    draw(&mut f);
    pick(&mut f, "Alpha");
    k(&mut f, Key::F2);
    draw(&mut f);
    let (x, y) = at(&mut f, "dialog:field", "Al");
    f.click(x, y, 40_000.0);
    ch(&mut f, "-");
    k(&mut f, Key::Enter);
    assert!(root.join("Al-pha").is_dir(), "{:?}", names(&f));
}
