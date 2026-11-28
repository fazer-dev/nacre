//! Cloud Sync against temporary folders, with stand-ins for rclone, systemctl and the file picker. Nothing of this
//! computer's settings, schedules or accounts is touched.
use glass_app::{Button, Program};
use glass_sync::app::App;
use glass_sync::engine::{Report, Tools, aside, count, rclone_args, run};
use glass_sync::model::{Book, Direction, Every, Task, Where, last_outcome};
use glass_sync::schedule::Scheduler;
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Settings};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

static TURN: Mutex<()> = Mutex::new(());
struct Fix(PathBuf, #[allow(dead_code)] MutexGuard<'static, ()>);
impl Drop for Fix {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn fixture(tag: &str) -> Fix {
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("nacre-sync-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for d in ["home/Photos/trip", "home/Drive", "config", "cache", "units"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
    }
    // SAFETY: the tests take turns
    unsafe { std::env::set_var("HOME", base.join("home")) };
    Fix(base, turn)
}
fn put(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}
fn script(path: &Path, text: &str) -> PathBuf {
    std::fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_path_buf()
}
fn local_task(base: &Path) -> Task {
    Task { id: 1, name: "Photos".into(), local: "~/Photos".into(), place: Where::Folder, remote: base.join("home/Drive/Photos").display().to_string(), ..Default::default() }
}
fn all(dir: &Path) -> Vec<String> {
    let mut out = vec![];
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                todo.push(e.path());
            } else {
                out.push(e.path().strip_prefix(dir).unwrap().display().to_string());
            }
        }
    }
    out.sort();
    out
}

#[test]
fn folders_are_copied_and_mirrored_without_losing_anything() {
    let f = fixture("folders");
    let base = &f.0;
    let (photos, there) = (base.join("home/Photos"), base.join("home/Drive/Photos"));
    put(&photos.join("a.jpg"), "one");
    put(&photos.join("trip/b.jpg"), "two");
    std::os::unix::fs::symlink("/etc/hostname", photos.join("link")).unwrap();
    let tools = Tools { rclone: base.join("no-rclone") };
    let go = |t: &Task, dry: bool| run(&tools, t, &base.join("config"), dry, &mut |_| {});
    let mut t = local_task(base);
    assert_eq!(go(&t, true).unwrap(), Report { copied: 2, ..Default::default() });
    assert!(!there.exists(), "looking changes nothing");
    assert_eq!(go(&t, false).unwrap().copied, 2);
    assert_eq!(all(&there), ["a.jpg", "trip/b.jpg"]);
    assert_eq!(go(&t, false).unwrap(), Report::default(), "the times are kept, so nothing is copied again");
    // a change travels; copying never removes
    put(&photos.join("a.jpg"), "one, edited");
    std::fs::remove_file(photos.join("trip/b.jpg")).unwrap();
    put(&there.join("only-there.txt"), "kept");
    assert_eq!(go(&t, false).unwrap(), Report { copied: 1, ..Default::default() });
    assert_eq!(all(&there), ["a.jpg", "only-there.txt", "trip/b.jpg"]);
    // mirroring moves what goes, and what is replaced, aside
    t.mirror = true;
    put(&photos.join("a.jpg"), "edited a second time");
    let r = go(&t, false).unwrap();
    assert_eq!(r, Report { copied: 1, removed: 2, failed: 0 });
    assert_eq!(all(&there), ["a.jpg"]);
    let kept = all(&base.join("home/Drive/Photos.removed-files"));
    assert!(kept.len() == 3 && ["a.jpg", "only-there.txt", "trip/b.jpg"].iter().all(|n| kept.iter().any(|k| k.ends_with(n))), "{kept:?}");
    // an emptied or missing source never empties the destination
    std::fs::remove_file(photos.join("a.jpg")).unwrap();
    std::fs::remove_file(photos.join("link")).unwrap();
    std::fs::remove_dir_all(photos.join("trip")).unwrap();
    assert!(go(&t, false).unwrap_err().contains("empty"));
    std::fs::remove_dir(&photos).unwrap();
    assert!(go(&t, false).unwrap_err().contains("not there"));
    assert_eq!(all(&there), ["a.jpg"]);
    // downloading goes the other way; a destination on a missing disk is not made up
    t.direction = Direction::Down;
    t.mirror = false;
    assert_eq!(go(&t, false).unwrap().copied, 1);
    assert_eq!(all(&photos), ["a.jpg"]);
    t.direction = Direction::Up;
    t.remote = "/definitely/not/mounted/here".into();
    assert!(go(&t, false).unwrap_err().contains("not there"));
}

#[test]
fn dangerous_choices_are_refused() {
    let f = fixture("refuse");
    let base = &f.0;
    let good = local_task(base);
    assert_eq!(good.problem(), None);
    for (local, remote) in [("~", "/tmp/x"), ("/", "/tmp/x"), ("relative", "/tmp/x"), ("~/Photos", "~"), ("~/Photos", "/"), ("~/Photos", "~/Photos"), ("~/Photos", "~/Photos/trip"), ("~/Photos/trip", "~/Photos"), ("~/Photos", "")] {
        let t = Task { local: local.into(), remote: remote.into(), ..good.clone() };
        assert!(t.problem().is_some(), "{local} → {remote}");
    }
    let drive = Task { place: Where::Drive, remote: "".into(), ..good.clone() };
    assert!(drive.problem().is_some());
    assert!(Task { remote: "a/../b".into(), ..drive.clone() }.problem().is_some());
    assert_eq!(Task { remote: "/Backups/Photos/".into(), ..drive }.there(), "nacre-drive:Backups/Photos");
}

#[test]
fn google_drive_goes_through_rclone() {
    let f = fixture("rclone");
    let base = &f.0;
    put(&base.join("home/Photos/a.jpg"), "one");
    let t = Task { id: 4, name: "Photos".into(), local: "~/Photos".into(), place: Where::Drive, remote: "Backups/Photos".into(), ..Default::default() };
    let local = base.join("home/Photos").display().to_string();
    assert_eq!(rclone_args(&t, "S", false, false)[..3], ["copy".to_string(), local.clone(), "nacre-drive:Backups/Photos".into()]);
    let mirror = Task { mirror: true, ..t.clone() };
    let a = rclone_args(&mirror, "S", true, false);
    assert!(a[0] == "sync" && a.contains(&"--dry-run".to_string()) && a.windows(2).any(|w| w == ["--backup-dir", "nacre-drive:Nacre Sync removed files/Backups - Photos/S"]), "{a:?}");
    assert_eq!(aside("/x/y/", "S"), "/x/y.removed-files/S");
    let down = Task { direction: Direction::Down, ..t.clone() };
    assert_eq!(rclone_args(&down, "S", false, false)[1..3], ["nacre-drive:Backups/Photos".to_string(), local]);
    // two-way: joined on the first run only; what either side loses is kept
    let both = Task { direction: Direction::Both, ..t.clone() };
    let a = rclone_args(&both, "S", false, false);
    assert!(a.windows(2).any(|w| w[0] == "--backup-dir1" && w[1].ends_with("Photos.removed-files/S")) && a.windows(2).any(|w| w == ["--backup-dir2", "nacre-drive:Nacre Sync removed files/Backups - Photos/S"]), "{a:?}");
    std::fs::create_dir_all(base.join("config")).unwrap();
    let log = base.join("rclone.log");
    let fake = script(&base.join("rclone"), &format!("echo \"$@\" >> {}\n[ \"$1\" = mkdir ] && exit 0\necho 'INFO  : a.jpg: Copied (new)' >&2\necho 'INFO  : old.jpg: Deleted' >&2", log.display()));
    let tools = Tools { rclone: fake };
    for _ in 0..2 {
        assert_eq!(run(&tools, &both, &base.join("config"), false, &mut |_| {}).unwrap(), Report { copied: 1, removed: 1, failed: 0 });
    }
    let runs: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
    // the folder there is made before the two are first joined
    assert!(runs[0] == "mkdir nacre-drive:Backups/Photos" && runs[1].starts_with("bisync") && runs[1].contains("--resync") && runs.len() == 3 && !runs[2].contains("--resync"), "{runs:?}");
    // sides that lost track are joined again on the next run
    let lost = Tools { rclone: script(&base.join("lost"), "case \"$1\" in bisync) echo 'ERROR : path1 listing missing' >&2; echo 'ERROR : \u{1b}[31mBisync aborted. Must run --resync to recover.\u{1b}[0m' >&2; exit 7;; esac") };
    let e = run(&lost, &both, &base.join("config"), false, &mut |_| {}).unwrap_err();
    assert!(e.contains("run it again") && e.contains("path1 listing missing") && !base.join("config/sync-joined-4").exists(), "{e}");
    // failures are reported in rclone's words; without rclone it says so
    let failing = Tools { rclone: script(&base.join("bad"), "echo 'ERROR : quota exceeded' >&2; exit 1") };
    assert!(run(&failing, &t, &base.join("config"), false, &mut |_| {}).unwrap_err().contains("quota exceeded"));
    assert!(run(&Tools { rclone: base.join("absent") }, &t, &base.join("config"), false, &mut |_| {}).unwrap_err().contains("rclone"));
    let mut r = Report::default();
    count("NOTICE: x: Skipped copy as --dry-run is set (size 3)", &mut r);
    count("NOTICE: y: Skipped delete as --dry-run is set", &mut r);
    assert_eq!(r, Report { copied: 1, removed: 1, failed: 0 });
}

#[test]
fn the_window_sets_up_runs_and_schedules_a_sync() {
    let f = fixture("app");
    let base = &f.0;
    put(&base.join("home/Photos/a.jpg"), "one");
    let calls = base.join("systemctl.log");
    let scheduler = Scheduler { units: base.join("units"), systemctl: script(&base.join("systemctl"), &format!("echo \"$@\" >> {}", calls.display())), program: "/opt/my programs/glass-sync".into() };
    let tools = Tools { rclone: base.join("absent") };
    let (config, cache) = (base.join("config"), base.join("cache"));
    let mut a = App::new(config.clone(), cache.clone(), tools, scheduler.clone());
    a.picker = script(&base.join("picker"), &format!("echo '{{\"uris\":[\"file://{}\"],\"filter\":0}}'", base.join("home/Photos").display()));
    a.theme(&Settings { theme: 1, ..Default::default() });
    let mut c = Canvas::new(940, 700);
    let wait = |a: &mut App, done: &dyn Fn(&App) -> bool| {
        let end = Instant::now() + Duration::from_secs(8);
        while !done(a) && Instant::now() < end {
            a.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(done(a), "{}", a.message);
    };
    let press = |a: &mut App, c: &mut Canvas, hit: &str| {
        a.render(c);
        let r = a.hits.iter().rev().find(|h| h.0 == hit).unwrap_or_else(|| panic!("{hit} not shown")).1;
        a.press(Button::Left, r.x + r.w / 2.0, r.y + r.h / 2.0, Mods::default());
        a.render(c);
    };
    let shot = |a: &mut App, c: &mut Canvas, name: &str| {
        a.render(c);
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            c.save_png(&Path::new(&dir).join(format!("sync-{name}.png"))).unwrap();
        }
    };
    wait(&mut a, &|a| !a.signed_in);
    shot(&mut a, &mut c, "1-new");
    // Drive without rclone offers to install it; nothing is saved unfinished
    a.render(&mut c);
    assert!(a.hits.iter().any(|h| h.0 == "install"));
    press(&mut a, &mut c, "save");
    assert!(a.bad && a.book.tasks.is_empty());
    press(&mut a, &mut c, "choose:local");
    wait(&mut a, &|a| a.draft.local.ends_with("Photos"));
    assert_eq!(a.draft.name, "Photos");
    press(&mut a, &mut c, "place:folder");
    press(&mut a, &mut c, "field:2");
    for ch in "~/Drive/Phoots".chars() {
        a.key(Key::Char(ch), Mods::default());
    }
    // the arrow keys correct the typing
    for _ in 0..2 {
        a.key(Key::Left, Mods::default());
    }
    a.key(Key::Backspace, Mods::default());
    a.key(Key::Right, Mods::default());
    a.key(Key::Char('o'), Mods::default());
    assert_eq!(a.draft.remote, "~/Drive/Photos");
    // weekly is the default: Sunday, noon
    press(&mut a, &mut c, "day:4");
    press(&mut a, &mut c, "hour:more");
    press(&mut a, &mut c, "save");
    assert!(!a.bad && a.draft.id == 1, "{}", a.message);
    assert!(a.message.contains("Every Friday at 13:00"), "{}", a.message);
    let (service, timer) = scheduler.files(1);
    let (service, timer_text) = (std::fs::read_to_string(service).unwrap(), std::fs::read_to_string(&timer).unwrap());
    assert!(service.contains("ExecStart=\"/opt/my programs/glass-sync\" --run 1"), "{service}");
    assert!(timer_text.contains("OnCalendar=Fri *-*-* 13:00:00") && timer_text.contains("Persistent=true"), "{timer_text}");
    let asked = std::fs::read_to_string(&calls).unwrap();
    assert!(asked.contains("--user daemon-reload") && asked.contains("--user enable nacre-sync-1.timer") && asked.contains("--user restart nacre-sync-1.timer"), "{asked}");
    // look first, then run
    press(&mut a, &mut c, "preview");
    wait(&mut a, &|a| a.running.is_none());
    assert!(a.message.contains("1 file to copy") && !base.join("home/Drive/Photos").exists() && last_outcome(&config, 1).is_none(), "{}", a.message);
    press(&mut a, &mut c, "run");
    wait(&mut a, &|a| a.running.is_none());
    assert!(base.join("home/Drive/Photos/a.jpg").is_file() && last_outcome(&config, 1).is_some_and(|o| o.ok && o.words == "1 file copied"), "{}", a.message);
    shot(&mut a, &mut c, "2-synced");
    // what the timer runs
    put(&base.join("home/Photos/b.jpg"), "two");
    assert_eq!(glass_sync::run_task(&config, &cache, &Tools { rclone: base.join("absent") }, 1, false, |_| {}).unwrap(), "1 file copied");
    // by hand only: the timer goes
    press(&mut a, &mut c, "every:manual");
    press(&mut a, &mut c, "save");
    assert!(!timer.exists() && std::fs::read_to_string(&calls).unwrap().contains("--user disable --now nacre-sync-1.timer"));
    // removing asks twice and touches no files
    press(&mut a, &mut c, "delete");
    assert_eq!(Book::load(&config).unwrap().tasks.len(), 1);
    press(&mut a, &mut c, "delete");
    assert!(Book::load(&config).unwrap().tasks.is_empty() && base.join("home/Drive/Photos/a.jpg").is_file());
    assert_eq!(a.draft.every, Every::Week);
    // a damaged settings file is left alone
    std::fs::write(config.join("sync.json"), "{oops").unwrap();
    let mut b = App::new(config.clone(), cache, Tools { rclone: base.join("absent") }, scheduler);
    assert!(b.bad && !b.save() && std::fs::read_to_string(config.join("sync.json")).unwrap() == "{oops");
    // everything fits, with nothing over anything else
    for (w, h) in [(940u32, 700u32), (620, 480), (1500, 950)] {
        let mut c = Canvas::new(w, h);
        c.start_audit();
        a.render(&mut c);
        assert!(c.text_faults().is_empty(), "{w}x{h}: {:?}", c.text_faults());
    }
}
