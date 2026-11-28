use glass_search::index::Index;
use glass_search::{contents, convert, score, Engine};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("glass-search-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn touch(d: &Path, p: &str, text: &str) {
    let p = d.join(p);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

#[test]
fn matching_prefers_what_a_person_means() {
    let s = |q: &str, n: &str| score::word_score(q, n);
    assert!(s("report", "report") > s("report", "report.pdf"));
    assert!(s("report", "report.pdf") > s("report", "reports 2025"));
    assert!(s("report", "reports 2025") > s("report", "annual report"));
    assert!(s("report", "annual report") > s("report", "misreported"));
    assert!(s("tm", "task manager").is_some() && s("scrnsht", "screenshot.png").is_some());
    assert!(s("xyz", "task manager").is_none() && s("a", "bbb").is_none());
    assert!(s("rpt", "a very long name with r far from p and t").is_none(), "scattered letters are not a match");
    assert!(score::score(&["budget", "2025"], "budget.ods", "documents/2025").is_some());
    assert!(score::score(&["documents"], "budget.ods", "documents").is_none(), "the place alone is not enough");
}

#[test]
fn the_index_finds_follows_changes_and_reloads() {
    let d = folder("index");
    std::fs::create_dir_all(d.join(".cache")).unwrap();
    for (p, t) in [("Documents/Budget 2025.ods", "x"), ("Documents/notes/meeting.txt", "x"), ("Downloads/budget-old.csv", "x"), ("Pictures/holiday/beach.jpg", "x"), (".secret/budget.txt", "x"), ("project/node_modules/budget.js", "x"), ("deep/a/b/c/d/budget deep.txt", "x")] {
        touch(&d, p, t);
    }
    let (i, changed) = Index::empty(&d).refreshed(10_000);
    assert!(changed);
    let names: Vec<String> = i.search("budget", 10).iter().map(|h| h.name.clone()).collect();
    assert_eq!(names.len(), 3, "{names:?}: hidden files and build folders are left out");
    assert!(names[..2].contains(&"Budget 2025.ods".to_string()) && names[..2].contains(&"budget-old.csv".to_string()), "{names:?}");
    assert_eq!(names[2], "budget deep.txt", "deeper counts for less");
    assert_eq!(i.search("budget downloads", 10)[0].name, "budget-old.csv");
    assert!(i.search("holiday", 10)[0].folder);
    assert!(i.search("", 10).is_empty() && i.search("zzzz", 10).is_empty());
    // nothing changed: nothing is re-read
    assert!(!i.refreshed(10_000).1);
    std::thread::sleep(Duration::from_millis(20));
    touch(&d, "Documents/invoice.pdf", "x");
    std::fs::remove_file(d.join("Downloads/budget-old.csv")).unwrap();
    let (j, changed) = i.refreshed(10_000);
    assert!(changed);
    assert_eq!(j.search("invoice", 5).len(), 1);
    assert!(j.search("budget-old", 5).is_empty());
    // saved and read back, privately
    let cache = d.join(".cache/index");
    j.save(&cache).unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&cache).unwrap().permissions().mode() & 0o777, 0o600);
    let k = Index::load(&cache, &d).unwrap();
    assert_eq!((k.len(), k.search("invoice", 5)), (j.len(), j.search("invoice", 5)));
    assert!(!k.refreshed(10_000).1, "a loaded index needs no re-reading");
    assert!(Index::load(&cache, Path::new("/elsewhere")).is_none());
    std::fs::write(&cache, "nonsense").unwrap();
    assert!(Index::load(&cache, &d).is_none());
    assert!(i.refreshed(3).0.len() >= 3, "a limit stops the walk");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn words_inside_files_and_conversions() {
    let d = folder("contents");
    touch(&d, "a/letter.txt", "Dear all,\nThe quarterly figures are attached.\n");
    touch(&d, "a/pic.png", "quarterly");
    touch(&d, "b/old.md", "nothing here");
    let found = contents::search(std::slice::from_ref(&d), "Quarterly Figures", 5, Duration::from_secs(2));
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].number, found[0].line.as_str()), (2, "The quarterly figures are attached."));
    assert!(contents::search(std::slice::from_ref(&d), "  ", 5, Duration::from_secs(1)).is_empty());
    let c = |q: &str| convert::convert(q).map(|a| a.0);
    assert_eq!(c("10 km in mi").unwrap(), "10 km = 6.213712 mi");
    assert_eq!(c("10km to miles").unwrap(), "10 km = 6.213712 mi");
    assert_eq!(c("212 f to c").unwrap(), "212 °F = 100 °C");
    assert_eq!(c("1.5 GiB in MB").unwrap(), "1.5 GiB = 1610.613 MB");
    assert_eq!(c("2 hours in min").unwrap(), "2 h = 120 min");
    assert!(c("10 km in kg").is_none() && c("ten km in mi").is_none() && c("hello").is_none() && c("5 in in cm").is_some());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_engine_answers_in_the_background() {
    let d = folder("engine");
    touch(&d, "Documents/plan for the garden.md", "plant the tulips in autumn");
    let e = Engine::start(d.clone(), Some(d.join(".cache/i")), vec![d.join("Documents")]);
    let wait = |e: &Engine, q: u64, text: &str, done: &dyn Fn(&glass_search::Answer) -> bool| {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            e.ask(q, text);
            std::thread::sleep(Duration::from_millis(60));
            if let Some(a) = e.poll().filter(|a| a.question == q && done(a)) {
                return a;
            }
            assert!(Instant::now() < end, "no answer for {text}");
        }
    };
    let a = wait(&e, 1, "garden", &|a| !a.files.is_empty());
    assert_eq!(a.files[0].name, "plan for the garden.md");
    let a = wait(&e, 2, "tulips", &|a| a.complete && !a.contents.is_empty());
    assert!(a.files.is_empty() && a.contents[0].line.contains("tulips"));
    let _ = std::fs::remove_dir_all(d);
}

/// How fast a big index answers: `cargo test --release -p glass-search -- --ignored --nocapture`.
#[test]
#[ignore = "builds a large tree"]
fn speed() {
    let d = folder("speed");
    let words = ["report", "photo", "invoice", "song", "backup", "draft", "notes", "holiday", "project", "summary"];
    for i in 0..400 {
        let dir = d.join(format!("folder {i}"));
        std::fs::create_dir_all(&dir).unwrap();
        for j in 0..750 {
            std::fs::File::create(dir.join(format!("{} {} {j}.txt", words[(i + j) % 10], words[(i * 7 + j * 3) % 10]))).unwrap();
        }
    }
    let t = Instant::now();
    let (i, _) = Index::empty(&d).refreshed(2_000_000);
    println!("indexed {} entries in {:?}", i.len(), t.elapsed());
    let t = Instant::now();
    let (i2, changed) = i.refreshed(2_000_000);
    println!("unchanged refresh in {:?} (changed: {changed})", t.elapsed());
    for q in ["r", "rep", "report holiday", "invoice 74", "rprt", "zzzz"] {
        let t = Instant::now();
        let mut n = 0;
        for _ in 0..20 {
            n = i2.search(q, 40).len();
        }
        println!("search {q:?}: {n} hits, {:?} each", t.elapsed() / 20);
    }
    let cache = d.join(".cache/i");
    let t = Instant::now();
    i2.save(&cache).unwrap();
    println!("saved in {:?}", t.elapsed());
    let t = Instant::now();
    let loaded = Index::load(&cache, &d).unwrap();
    println!("loaded {} in {:?}", loaded.len(), t.elapsed());
    let _ = std::fs::remove_dir_all(d);
}
