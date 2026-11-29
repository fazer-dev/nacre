//! The SSH window against a temporary home folder and stand-ins for ssh, ssh-keygen, systemctl, pkexec, ip and
//! tailscale: no real computer, key or setting is touched.
use glass_app::{Button, Program, Request};
use glass_ssh::app::{ADDRESS, App, KEY, KEYNAME, NAME, PORT, Tools, USER, View, addresses};
use glass_ssh::model::{self, Book};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Settings};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct T {
    a: App,
    c: Canvas,
    base: PathBuf,
}
impl T {
    fn frame(&mut self) {
        self.a.tick();
        self.a.render(&mut self.c);
    }
    fn wait(&mut self, what: &str, until: impl Fn(&App) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            self.frame();
            if until(&self.a) {
                return;
            }
            assert!(Instant::now() < end, "timed out waiting for {what}: {:?}\n{}", self.a.message, self.a.session().map(|s| s.term.screen()).unwrap_or_default());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn click(&mut self, name: &str) {
        self.a.render(&mut self.c);
        let r = self.a.control(name).unwrap_or_else(|| panic!("no control {name}"));
        self.a.press(Button::Left, r.x + r.w / 2.0, r.y + r.h / 2.0, Mods::default());
        self.a.release(Button::Left, r.x, r.y);
        self.a.render(&mut self.c);
    }
    fn fill(&mut self, field: usize, text: &str) {
        self.click(&format!("field:{field}"));
        self.a.key(Key::Char('a'), Mods { ctrl: true, ..Default::default() });
        self.a.key(Key::Delete, Mods::default());
        for ch in text.chars() {
            self.a.key(Key::Char(ch), Mods::default());
        }
    }
    fn shot(&mut self, name: &str) {
        self.frame();
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            self.c.save_png(&Path::new(&shots).join(name)).unwrap();
        }
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.base.join("ran.log")).unwrap_or_default()
    }
    fn audit(&mut self) {
        let mut c = Canvas::new(self.c.pm.width(), self.c.pm.height());
        c.start_audit();
        self.a.render(&mut c);
        assert!(c.text_faults().is_empty(), "{:?}: {:?}", self.a.view, c.text_faults());
    }
}
impl Drop for T {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn computers_keys_and_the_server() {
    let base = std::env::temp_dir().join(format!("nacre ssh {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (home, config, bin) = (base.join("home"), base.join("config"), base.join("bin"));
    for d in [home.join(".ssh/conf.d"), config.clone(), bin.clone()] {
        std::fs::create_dir_all(d).unwrap();
    }
    let ssh_config = "Include conf.d/*.conf\nHost build\n  HostName build.example.net\n  User ci\nHost *.internal\n  User nobody\nHost -bad ok\n";
    std::fs::write(home.join(".ssh/config"), ssh_config).unwrap();
    std::fs::write(home.join(".ssh/conf.d/a.conf"), "Host nas\n HostName=10.0.0.9\n").unwrap();
    std::fs::write(home.join(".ssh/authorized_keys"), "# mine\nssh-ed25519 AAAA one\n").unwrap();
    std::fs::write(home.join(".ssh/id_ed25519.pub"), "ssh-ed25519 AAAAC3 ada@nacre\n").unwrap();
    std::fs::write(home.join(".ssh/id_ed25519"), "not a real key").unwrap();
    let log = base.join("ran.log");
    let script = |name: &str, body: &str| {
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\nprintf '%s' '{name}' >> '{0}'; for a in \"$@\"; do printf ' [%s]' \"$a\" >> '{0}'; done; echo >> '{0}'\n{body}\n", log.display())).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    // the stand-in refuses a test sign-in to "locked", and otherwise says hello and waits for a line
    script("ssh", "case \"$*\" in *BatchMode*locked*) echo 'ada@locked: Permission denied (publickey,password).' >&2; exit 255;; *BatchMode*) exit 0;; esac\necho \"connected: $*\"; read line; echo \"you said $line\"; exit 0");
    script("sftp", "echo 'sftp>'; read line");
    script("ssh-keygen", "case \"$1\" in -l) echo '256 SHA256:abcdef ada (ED25519)';; -R) exit 0;; *) echo 'Enter passphrase:'; read p; echo made;; esac");
    script("ssh-add", "echo added");
    script("ssh-copy-id", "echo copied");
    script("systemctl", "case \"$1\" in is-active) exit 3;; is-enabled) exit 1;; esac; exit 0");
    script("pkexec", "exit 0");
    script("ip", "echo 'lo UNKNOWN 127.0.0.1/8'; echo 'enp3s0 UP 192.168.1.20/24 fe80::1/64'; echo 'docker0 DOWN 172.17.0.1/16'");
    script("tailscale", r#"echo '{"BackendState":"Running","Self":{"HostName":"here","TailscaleIPs":["100.9.9.9"],"DNSName":"here.t.ts.net."},"Peer":{"a":{"HostName":"studio","DNSName":"studio.t.ts.net.","TailscaleIPs":["100.1.2.3"],"Online":true}}}'"#);
    // SAFETY: one test in this file
    unsafe {
        std::env::set_var("GLASS_SOUNDS", "off");
        // screenshots must not show who runs the test
        std::env::set_var("USER", "ada");
    }
    let tools = Tools { dir: Some(bin.clone()) };
    let mut a = App::new(config.clone(), home.clone(), tools);
    a.theme(&Settings::default());
    let mut t = T { a, c: Canvas::new(1000, 680), base: base.clone() };
    t.wait("the network", |a| !a.tailnet.peers.is_empty());
    // the configuration is read, patterns and impossible names left out
    let names: Vec<&str> = t.a.config_hosts.iter().map(|h| h.address.as_str()).collect();
    assert_eq!(names, ["build", "nas", "ok"]);
    assert_eq!((t.a.config_hosts[0].user.as_str(), t.a.config_hosts[1].name.as_str()), ("ci", "nas (10.0.0.9)"));
    // a Tailscale computer fills in a new one
    t.click("peer:studio.t.ts.net");
    assert_eq!((t.a.field_text(NAME), t.a.field_text(ADDRESS)), ("studio", "studio.t.ts.net"));
    // saving checks what was typed
    t.click("new");
    t.fill(ADDRESS, "-oProxyCommand=evil");
    t.click("save");
    assert!(t.a.bad && t.a.book.hosts.is_empty(), "{}", t.a.message);
    t.fill(NAME, "Home box");
    t.fill(ADDRESS, "box.lan");
    t.fill(USER, "ada");
    t.fill(PORT, "99999");
    t.click("save");
    assert!(t.a.message.contains("port"));
    t.fill(PORT, "2200");
    t.click("save");
    assert!(!t.a.bad && t.a.book.hosts.len() == 1, "{}", t.a.message);
    assert_eq!(Book::load(&config).0.hosts[0].target(), "ada@box.lan:2200");
    assert_eq!(std::fs::metadata(config.join("ssh-hosts.json")).unwrap().permissions().mode() & 0o777, 0o600);
    t.shot("ssh-1-computers.png");
    t.audit();
    // the key file is chosen in the file picker, and written the short way
    let picker = bin.join("picker");
    std::fs::write(&picker, format!("#!/bin/sh\necho '{{\"uris\":[\"{}\"],\"filter\":0}}'\n", glass_ui::mime::uri_of(&home.join(".ssh/id_ed25519")))).unwrap();
    std::fs::set_permissions(&picker, std::fs::Permissions::from_mode(0o755)).unwrap();
    t.a.browse.program = picker;
    t.click("choose-key");
    t.wait("the key", |a| a.field_text(KEY) == "~/.ssh/id_ed25519");
    t.a.render(&mut t.c);
    // a click puts the cursor where it was aimed; dragging from there selects
    let r = t.a.control(&format!("field:{KEY}")).unwrap();
    let at = |c: &mut Canvas, before: &str| r.x + 10.0 + c.text_width_face(before, 14.0, glass_ui::Face::Regular);
    let (from, to, y) = (at(&mut t.c, "~/"), at(&mut t.c, "~/.ssh"), r.y + r.h / 2.0);
    t.a.press(Button::Left, from, y, Mods::default());
    t.a.pointer_move(to, y);
    t.a.release(Button::Left, to, y);
    for ch in "keys".chars() {
        t.a.key(Key::Char(ch), Mods::default());
    }
    assert_eq!(t.a.field_text(KEY), "~/keys/id_ed25519");
    t.fill(KEY, "");
    // connecting opens a terminal that answers
    t.click("connect");
    t.wait("the connection", |a| a.session().is_some_and(|s| s.term.screen().contains("connected: -p 2200")));
    assert!(t.a.session().unwrap().term.screen().contains("-- ada@box.lan"));
    for ch in "hi".chars() {
        t.a.key(Key::Char(ch), Mods::default());
    }
    t.a.key(Key::Enter, Mods::default());
    t.wait("the end", |a| a.session().is_some_and(|s| s.term.exited == Some(Some(0)) && s.term.screen().contains("you said hi")));
    t.shot("ssh-2-session.png");
    t.click("again:1");
    t.wait("again", |a| a.session().is_some_and(|s| s.term.exited.is_none() && s.term.screen().contains("connected")));
    // closing a live one asks once
    t.click("close:1");
    assert_eq!(t.a.sessions.len(), 1);
    t.click("close:1");
    assert!(t.a.sessions.is_empty() && t.a.view == View::Computers);
    // testing says what is wrong in plain words
    t.click("test");
    t.wait("the test", |a| a.message.contains("It answers"));
    t.fill(ADDRESS, "locked");
    t.click("test");
    t.wait("the refusal", |a| a.bad && a.message.contains("Copy my key"));
    // files, copying the key and forgetting an identity run the right programs
    t.fill(ADDRESS, "box.lan");
    t.click("copy-key");
    t.wait("copy", |a| a.session().is_some_and(|s| s.term.exited.is_some()));
    assert!(t.log().contains("ssh-copy-id [-p] [2200] [-i]") && t.log().contains("id_ed25519.pub] [ada@box.lan]"), "{}", t.log());
    t.click("view:computers");
    t.click("forget");
    assert!(!t.log().contains("[-R]"), "it asks first");
    t.click("forget");
    t.wait("forgotten", |a| a.message.contains("forgotten"));
    assert!(t.log().contains("ssh-keygen [-R] [[box.lan]:2200]"), "{}", t.log());
    // a computer from the configuration is connected to by its alias, and the file is left alone
    t.click("config:build");
    t.click("files");
    t.wait("sftp", |a| a.session().is_some_and(|s| s.term.screen().contains("sftp>")));
    assert!(t.log().contains("sftp [--] [ci@build]"), "{}", t.log());
    assert_eq!(std::fs::read_to_string(home.join(".ssh/config")).unwrap(), ssh_config);
    // keys
    t.click("view:keys");
    t.wait("the fingerprint", |a| a.keys.len() == 1);
    for _ in 0..20 {
        t.frame();
        std::thread::sleep(Duration::from_millis(10));
    }
    t.click("copy-public:id_ed25519");
    assert!(t.a.requests().contains(&Request::Copy("ssh-ed25519 AAAAC3 ada@nacre".into())));
    t.shot("ssh-3-keys.png");
    t.audit();
    t.click("make-key");
    assert!(t.a.bad && t.a.message.contains("not replaced"), "{}", t.a.message);
    t.fill(KEYNAME, "work");
    t.click("make-key");
    t.wait("the passphrase question", |a| a.session().is_some_and(|s| s.term.screen().contains("passphrase")));
    assert!(t.log().contains("[-t] [ed25519]") && !t.log().contains("[-N]"), "no passphrase on a command line");
    t.click("view:keys");
    t.click("use-key:id_ed25519");
    // that computer's key is set in the SSH configuration
    assert!(t.a.view == View::Keys && t.a.bad);
    t.click("view:computers");
    t.click("new");
    t.click("view:keys");
    t.click("use-key:id_ed25519");
    assert_eq!(t.a.field_text(KEY), "~/.ssh/id_ed25519");
    // this computer
    t.click("view:this");
    t.wait("the server", |a| a.server.is_some());
    let s = t.a.server.clone().unwrap();
    assert_eq!((s.installed, s.running, s.at_boot, s.allowed_keys, s.addresses), (true, false, false, 1, vec!["192.168.1.20".to_string()]));
    t.shot("ssh-4-this.png");
    t.audit();
    t.click("server:on");
    t.wait("turned on", |a| a.message.contains("can now sign in"));
    assert!(t.log().contains("pkexec [") && t.log().contains("systemctl] [enable] [--now] [sshd.service]"), "{}", t.log());
    // a smaller window
    let mut small = Canvas::new(720, 520);
    small.start_audit();
    t.a.render(&mut small);
    assert!(small.text_faults().is_empty(), "{:?}", small.text_faults());
    assert_eq!(addresses("eth0 UP 10.0.0.2/24\nwlan0 DOWN\nveth1 UP 10.1.1.1/8"), ["10.0.0.2"]);
    assert!(model::new_key(&home, "../x", "").is_err() && model::new_key(&home, "config", "").is_err());
}
