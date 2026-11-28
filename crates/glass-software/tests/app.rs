//! The Software window against a stand-in computer: nothing here reads or changes this one.
use glass_app::{Button, Program, Request};
use glass_pkg::fake::Fake;
use glass_software::{App, Progress, Tab};
use glass_ui::edit::{Key, Mods};
use glass_ui::Canvas;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct T {
    a: App,
    c: Canvas,
    ran: Arc<Mutex<Vec<Vec<String>>>>,
}
impl T {
    /// Draw until the other threads have answered.
    fn settle(&mut self) {
        let end = Instant::now() + Duration::from_millis(700);
        while Instant::now() < end {
            self.a.tick();
            self.a.render(&mut self.c);
            std::thread::sleep(Duration::from_millis(20));
        }
        self.a.tick();
        self.a.render(&mut self.c);
    }
    fn click(&mut self, name: &str) {
        self.a.render(&mut self.c);
        let r = self.a.control(name).unwrap_or_else(|| panic!("no control {name}"));
        self.a.press(Button::Left, r.x + r.w / 2.0, r.y + r.h / 2.0, Mods::default());
        self.settle();
    }
    fn typed(&mut self, s: &str) {
        for ch in s.chars() {
            self.a.key(Key::Char(ch), Mods::default());
        }
        self.settle();
    }
    fn shot(&mut self, name: &str) {
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            self.c.save_png(&std::path::Path::new(&shots).join(name)).unwrap();
        }
    }
}

fn computer() -> Fake {
    let aur = r#"{"type":"search","results":[{"Name":"zed-editor-git","Version":"0.9-1","Description":"A code editor, built from the latest source","NumVotes":41,"OutOfDate":null,"Maintainer":"builder"},{"Name":"zed-theme","Version":"1.0-2","Description":"Colours","NumVotes":2,"OutOfDate":1700000000,"Maintainer":null}]}"#;
    let mut f = Fake::default()
        .answer("pacman -Q", "base 3-2\nfzf 0.75.0-1\nold-tool 1.0-1\nzlib 1.3-2\n")
        .answer("pacman -Qe", "base 3-2\nfzf 0.75.0-1\nold-tool 1.0-1\n")
        .answer("pacman -Qm", "old-tool 1.0-1\n")
        .answer("pacman -Qq", "base\nfzf\n")
        .answer("pacman -Qi -- fzf", "Name            : fzf\nVersion         : 0.75.0-1\nDescription     : Command-line fuzzy finder\nInstalled Size  : 4.20 MiB\nDepends On      : glibc  bash\n")
        .answer("pacman -Rsp --print-format %n %v -- fzf", "fzf 0.75.0-1\n")
        .answer("pacman -Rsp --print-format %n %v -- zlib", ":: removing zlib breaks dependency 'zlib' required by base\n")
        .answer("pacman -Ss -- editor", "extra/gedit 48-1\n    Text editor\nextra/micro 2.0-1 [installed]\n    A terminal editor\n")
        .answer("pacman -Si -- gedit", "Name : gedit\nDownload Size : 1.10 MiB\nLicenses : GPL\n")
        .answer("pacman -Sp --print-format %n %v -- gedit", "gspell 1.14-1\ngedit 48-1\n")
        .answer("curl https://aur.archlinux.org/rpc/v5/search/zed?by=name-desc", aur)
        .answer("curl https://aur.archlinux.org/cgit/aur.git/plain/PKGBUILD?h=zed-editor-git", "# Maintainer: builder\npkgname=zed-editor-git\nsource=(\"git+https://github.com/zed-industries/zed.git\")\n\nbuild() {\n\tcargo build --release\n}\n")
        .answer("flatpak list --app --columns=application,name,version,origin", "org.example.Paint\tPaint\t2.1\tflathub\n")
        .answer("flatpak search --columns=application,name,version,description,remotes music", "org.example.Music\tMusic Box\t1.4\tPlays your music\tflathub\n")
        .answer("flatpak remotes --columns=name,url,options", "flathub\thttps://dl.flathub.org/repo/\tsystem\n")
        .answer("pacman -Qu", "fzf 0.75.0-1 -> 0.76.0-1\nzlib 1.3-2 -> 1.4-1\n")
        .answer("yay -Qua", "old-tool 1.0-1 -> 1.1-1\n")
        .answer("flatpak remote-ls --updates --app --columns=application,name,version", "org.example.Paint\tPaint\t2.2\n");
    f.programs = vec!["pacman", "yay", "flatpak", "kitty"];
    f
}

#[test]
fn browse_install_remove_and_update() {
    let ran: Arc<Mutex<Vec<Vec<String>>>> = Default::default();
    let log = ran.clone();
    let a = App::new(Arc::new(computer()), Box::new(move |c, tx| {
        log.lock().unwrap().push(c.argv.clone());
        let _ = tx.send(Progress::Line("(1/1) working".into()));
        let _ = tx.send(Progress::Done(Ok(())));
    }));
    let mut t = T { a, c: Canvas::new(1040, 700), ran };
    t.settle();
    // installed: Flatpaks first, then the chosen packages; dependencies are hidden until asked for or searched
    let names = |t: &T| t.a.shown().iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&t), ["org.example.Paint", "base", "fzf", "old-tool"]);
    t.click("chosen");
    assert_eq!(names(&t).len(), 5);
    t.click("chosen");
    t.typed("zl");
    assert_eq!(names(&t), ["zlib"]);
    // a package others need cannot be removed, and says why
    t.click("row:0");
    t.click("remove");
    assert!(t.a.confirm.is_none() && t.a.note.as_deref().is_some_and(|n| n.contains("need it (base)")), "{:?}", t.a.note);
    t.a.key(Key::Escape, Mods::default());
    t.a.key(Key::Escape, Mods::default());
    t.settle();
    assert_eq!(t.a.search.text(), "");
    // removing asks first, showing what goes
    t.click("row:2");
    assert!(t.a.details.as_ref().is_some_and(|d| d.1.iter().any(|(k, v)| k == "Installed Size" && v == "4.20 MiB")));
    t.shot("142-software-installed.png");
    t.click("remove");
    assert_eq!(t.a.confirm.as_ref().unwrap().affected, ["fzf 0.75.0-1"]);
    assert!(t.ran.lock().unwrap().is_empty(), "nothing runs before the yes");
    t.click("no");
    assert!(t.a.confirm.is_none() && t.ran.lock().unwrap().is_empty());
    // the repositories
    t.click("tab:Repositories");
    t.typed("editor");
    t.click("row:0");
    t.click("install");
    assert_eq!(t.a.confirm.as_ref().unwrap().affected.len(), 2);
    t.shot("143-software-install.png");
    t.click("yes");
    assert_eq!(t.ran.lock().unwrap()[0], ["pkexec", "pacman", "-S", "--noconfirm", "--needed", "--", "gedit"]);
    assert!(t.a.job.as_ref().is_some_and(|j| j.done == Some(Ok(())) && j.lines.len() == 1));
    t.click("job-close");
    // the AUR shows the build script, and builds in a terminal
    t.click("tab:Aur");
    t.typed("zed");
    assert_eq!(t.a.shown()[0].name, "zed-editor-git");
    t.shot("144-software-aur.png");
    t.click("row:0");
    t.click("install");
    assert!(t.a.confirm.as_ref().unwrap().recipe.as_ref().is_some_and(|r| r.contains("cargo build")));
    t.shot("145-software-review.png");
    t.a.requests();
    t.click("yes");
    let spawned = t.a.requests().into_iter().find_map(|r| match r {
        Request::Spawn(v) => Some(v),
        _ => None,
    }).expect("a terminal");
    assert_eq!(spawned[0], "kitty");
    assert_eq!(&spawned[spawned.len() - 4..], ["yay", "-S", "--", "zed-editor-git"]);
    assert_eq!(t.ran.lock().unwrap().len(), 1, "not run unseen");
    // Flatpak
    t.click("tab:Flatpak");
    assert_eq!(names(&t), ["org.example.Paint"]);
    t.typed("music");
    t.click("row:0");
    t.click("install");
    t.click("yes");
    assert_eq!(t.ran.lock().unwrap()[1], ["flatpak", "install", "--system", "--noninteractive", "-y", "flathub", "org.example.Music"]);
    t.click("job-close");
    t.shot("146-software-flatpak.png");
    // updates
    t.click("tab:Updates");
    assert_eq!(names(&t), ["fzf", "zlib", "old-tool", "org.example.Paint"]);
    t.shot("147-software-updates.png");
    t.a.requests();
    t.click("update-system");
    t.click("yes");
    assert!(t.a.requests().iter().any(|r| matches!(r, Request::Spawn(v) if v.ends_with(&["yay".into(), "-Syu".into()]))));
    t.click("update-flatpak");
    t.click("yes");
    assert_eq!(t.ran.lock().unwrap()[2], ["flatpak", "update", "--noninteractive", "-y"]);
    t.click("job-close");
    // it fits small and large windows
    for (w, h) in [(420, 360), (700, 500), (1800, 1000)] {
        t.c = Canvas::new(w, h);
        t.a.show(Tab::Installed);
        t.settle();
        t.click("row:2");
        if (w, h) == (700, 500) {
            t.shot("148-software-narrow.png");
        }
    }
}
