//! Remote Desktop against stand-ins for Moonlight, systemctl, pkexec, pacman and Tailscale, and a small HTTPS server
//! standing in for Sunshine's web interface (asked with the real curl). Nothing on this computer is started or changed.
use glass_app::{Button, Program, Request};
use glass_remote::app::{ADDRESS, APP, App, BITRATE, DEVICE, NAME, PASSWORD, PIN, Tools, USER, View, sign_in_page};
use glass_remote::model::Book;
use glass_ui::edit::{Key, Mods};
use glass_ui::tailnet::State;
use glass_ui::{Canvas, Settings};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SUNSHINE: &str = r#"
import base64, json, ssl, sys
from http.server import BaseHTTPRequestHandler, HTTPServer
cert, key, portfile, logfile = sys.argv[1:]
state = {"login": None, "clients": [{"name": "Phone", "uuid": "u-1"}, {"name": "Laptop", "uuid": "u-2"}]}
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def reply(self, code, body):
        data = json.dumps(body).encode()
        self.send_response(code); self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)
    def handle_any(self, body):
        auth = self.headers.get("Authorization", "")
        who = base64.b64decode(auth[6:]).decode() if auth.startswith("Basic ") else ""
        open(logfile, "a").write(json.dumps([self.command, self.path, who, self.headers.get("Content-Type"), body]) + "\n")
        if self.path == "/api/password" and state["login"] is None:
            state["login"] = body["newUsername"] + ":" + body["newPassword"]
            return self.reply(200, {"status": True})
        if who != state["login"]:
            return self.reply(401, {"error": "Unauthorized"})
        if self.path == "/api/pin":
            return self.reply(200, {"status": body["pin"] == "4321"})
        if self.path == "/api/clients/list":
            return self.reply(200, {"status": True, "named_certs": state["clients"]})
        if self.path == "/api/clients/unpair":
            state["clients"] = [c for c in state["clients"] if c["uuid"] != body["uuid"]]
            return self.reply(200, {"status": True})
        self.reply(404, {})
    def do_GET(self): self.handle_any(None)
    def do_POST(self):
        self.handle_any(json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"null"))
s = HTTPServer(("127.0.0.1", 0), H)
c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(cert, key)
s.socket = c.wrap_socket(s.socket, server_side=True)
open(portfile, "w").write(str(s.server_port))
s.serve_forever()
"#;

struct T {
    a: App,
    c: Canvas,
    base: PathBuf,
    server: std::process::Child,
}
impl Drop for T {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        // anything still waiting for a go-ahead may end
        let _ = std::fs::write(self.base.join("go"), "");
        let _ = std::fs::remove_dir_all(&self.base);
    }
}
impl T {
    fn frame(&mut self) {
        self.a.tick();
        self.a.render(&mut self.c);
    }
    fn wait(&mut self, what: &str, until: impl Fn(&App) -> bool) {
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            self.frame();
            if until(&self.a) {
                return;
            }
            assert!(Instant::now() < end, "timed out waiting for {what}: {:?}\n{}", self.a.message, self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn click(&mut self, name: &str) {
        self.a.render(&mut self.c);
        let r = self.a.control(name).unwrap_or_else(|| panic!("no control {name}: {}", self.a.message));
        self.a.press(Button::Left, r.x + r.w / 2.0, r.y + r.h / 2.0, Mods::default());
        self.a.render(&mut self.c);
    }
    fn fill(&mut self, field: usize, text: &str) {
        self.click(&format!("field:{field}"));
        self.a.key(Key::Char('a'), Mods { ctrl: true, ..Default::default() });
        if field != PASSWORD {
            self.a.key(Key::Delete, Mods::default());
        }
        for ch in text.chars() {
            self.a.key(Key::Char(ch), Mods::default());
        }
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.base.join("ran.log")).unwrap_or_default()
    }
    fn shot(&mut self, name: &str) {
        self.frame();
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            self.c.save_png(&Path::new(&shots).join(name)).unwrap();
        }
        let mut c = Canvas::new(self.c.pm.width(), self.c.pm.height());
        c.start_audit();
        self.a.render(&mut c);
        assert!(c.text_faults().is_empty(), "{name}: {:?}", c.text_faults());
    }
}

#[test]
fn controlling_sharing_and_reaching_each_other() {
    let base = std::env::temp_dir().join(format!("nacre remote {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (home, config, bin) = (base.join("home"), base.join("config"), base.join("bin"));
    for d in [home.join(".config/sunshine"), config.clone(), bin.clone()] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(home.join(".config/sunshine/sunshine.conf"), "sunshine_name = box\nupnp = off\nfps = [60]\n").unwrap();
    let b = base.display().to_string();
    let script = |name: &str, body: &str| {
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\nB='{b}'\nprintf '%s' '{name}' >> \"$B/ran.log\"; for a in \"$@\"; do printf ' [%s]' \"$a\" >> \"$B/ran.log\"; done; echo >> \"$B/ran.log\"\nhold() {{ i=0; while [ ! -e \"$B/$1\" ] && [ ! -e \"$B/go\" ] && [ $i -lt 600 ]; do sleep 0.02; i=$((i+1)); done; }}\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    script("moonlight", "case \"$1\" in\n pair) hold paired;;\n list) printf 'Desktop\\nSteam Big Picture\\n';;\n stream) case \"$2\" in broken) echo 'Failed to connect to broken' >&2; exit 1;; esac; hold ended;;\n quit) exit 0;;\nesac");
    script("systemctl", "case \"$2\" in\n cat) [ \"$3\" = app-dev.lizardbyte.app.Sunshine.service ];;\n is-active) [ -e \"$B/sharing\" ];;\n is-enabled) [ -e \"$B/at-login\" ];;\n start) : > \"$B/sharing\";;\n stop) rm -f \"$B/sharing\";;\n enable) : > \"$B/at-login\";;\n *) exit 0;;\nesac");
    script("tailscale", "case \"$1\" in\n status) if [ -e \"$B/on\" ]; then echo '{\"BackendState\":\"Running\",\"Self\":{\"HostName\":\"here\",\"DNSName\":\"here.t.ts.net.\",\"TailscaleIPs\":[\"100.9.9.9\"]},\"Peer\":{\"a\":{\"HostName\":\"studio\",\"DNSName\":\"studio.t.ts.net.\",\"TailscaleIPs\":[\"100.1.2.3\"],\"Online\":true}}}'; else echo '{\"BackendState\":\"NeedsLogin\"}'; fi;;\n up) printf '\\nTo authenticate, visit:\\n\\n\\thttps://login.tailscale.com/a/abc123\\n\\n' >&2; hold signed; : > \"$B/on\";;\n down) rm -f \"$B/on\";;\nesac");
    script("pkexec", "exec \"$@\"");
    script("pacman", "exit 0");
    script("xdg-open", "exit 0");
    std::os::unix::fs::symlink("/usr/bin/curl", bin.join("curl")).unwrap();
    // the stand-in for Sunshine's web interface, with a certificate made for this run
    let ok = std::process::Command::new("openssl").args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=localhost", "-keyout"]).arg(base.join("key.pem")).arg("-out").arg(base.join("cert.pem")).stderr(std::process::Stdio::null()).status().unwrap();
    assert!(ok.success(), "openssl");
    std::fs::write(base.join("sunshine.py"), SUNSHINE).unwrap();
    let server = std::process::Command::new("python3").arg("-I").arg(base.join("sunshine.py")).args([base.join("cert.pem"), base.join("key.pem"), base.join("port"), base.join("web.log")]).spawn().unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    let port = loop {
        if let Some(p) = std::fs::read_to_string(base.join("port")).ok().filter(|p| !p.is_empty()) {
            break p;
        }
        assert!(Instant::now() < end, "the stand-in server did not start");
        std::thread::sleep(Duration::from_millis(20));
    };
    // SAFETY: one test in this file
    unsafe {
        std::env::set_var("GLASS_SUNSHINE_URL", format!("https://127.0.0.1:{port}"));
        std::env::set_var("GLASS_SOUNDS", "off");
        std::env::set_var("USER", "ada");
    }
    let mut a = App::new(config.clone(), home.clone(), Tools { dir: Some(bin.clone()) });
    a.theme(&Settings::default());
    let mut t = T { a, c: Canvas::new(980, 700), base: base.clone(), server };
    t.wait("a first look", |a| a.host.is_some() && a.moonlight == Some(true) && a.tailnet.state == State::SignedOut);

    // ---- reaching each other: sign in, which shows Tailscale's page and opens it
    t.click("view:anywhere");
    t.click("tailscale:signin");
    t.wait("the sign-in page", |a| a.sign_in_page.is_some());
    assert_eq!(t.a.sign_in_page.as_deref(), Some("https://login.tailscale.com/a/abc123"));
    assert!(t.a.requests().iter().any(|r| matches!(r, Request::Spawn(v) if v[0].ends_with("xdg-open") && v[1] == "https://login.tailscale.com/a/abc123")));
    t.shot("remote-1-signing-in.png");
    std::fs::write(base.join("signed"), "").unwrap();
    t.wait("the network", |a| a.tailnet.state == State::On);
    assert!(t.log().contains("tailscale [up] [--operator=ada]") && t.log().contains("pkexec ["), "{}", t.log());
    t.shot("remote-2-anywhere.png");
    // opening ports to the internet asks twice and keeps the rest of the configuration
    t.click("upnp");
    assert!(!t.a.upnp);
    t.click("upnp");
    assert!(t.a.upnp, "{}", t.a.message);
    let conf = std::fs::read_to_string(home.join(".config/sunshine/sunshine.conf")).unwrap();
    assert_eq!(conf, "sunshine_name = box\nfps = [60]\nupnp = enabled\n");
    assert_eq!(std::fs::read_to_string(home.join(".config/sunshine/sunshine.conf.before-nacre")).unwrap(), "sunshine_name = box\nupnp = off\nfps = [60]\n");
    t.click("upnp");
    assert!(!t.a.upnp, "closing needs one press");

    // ---- control another computer
    t.click("view:control");
    t.click("peer:studio.t.ts.net");
    assert_eq!((t.a.field_text(NAME), t.a.field_text(ADDRESS)), ("studio", "studio.t.ts.net"));
    t.fill(ADDRESS, "--pin");
    t.click("pair");
    assert!(t.a.bad && t.a.pin.is_none());
    t.fill(ADDRESS, "studio.t.ts.net");
    t.click("pair");
    let pin = t.a.pin.clone().expect("a PIN is shown");
    t.shot("remote-3-pairing.png");
    t.wait("moonlight asked", |a| a.pin.is_some());
    let end = Instant::now() + Duration::from_secs(5);
    while !t.log().contains(&format!("moonlight [pair] [studio.t.ts.net] [--pin] [{pin}]")) {
        assert!(Instant::now() < end, "{}", t.log());
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::write(base.join("paired"), "").unwrap();
    t.wait("paired", |a| a.pin.is_none() && a.message.contains("Paired with studio"));
    assert_eq!(Book::load(&config).0.computers.len(), 1, "a paired computer is kept");
    t.click("apps");
    t.wait("its apps", |a| a.apps.len() == 2);
    t.click("app:Steam Big Picture");
    assert_eq!(t.a.field_text(APP), "Steam Big Picture");
    t.click("size:2");
    t.click("fps:120");
    t.fill(BITRATE, "0");
    t.click("connect");
    assert!(t.a.bad && t.a.streaming.is_none(), "{}", t.a.message);
    t.fill(BITRATE, "40");
    t.click("fullscreen");
    t.click("save");
    t.click("connect");
    assert_eq!(t.a.streaming.as_deref(), Some("studio"));
    t.click("connect");
    assert!(t.a.message.contains("already open"));
    t.shot("remote-4-connected.png");
    std::fs::write(base.join("ended"), "").unwrap();
    t.wait("the end", |a| a.streaming.is_none() && a.message == "The session ended.");
    assert!(t.log().contains("moonlight [stream] [studio.t.ts.net] [Steam Big Picture] [--resolution] [2560x1440] [--fps] [120] [--bitrate] [40000] [--display-mode] [windowed] [--absolute-mouse] [--no-audio-on-host]"), "{}", t.log());
    let saved = &Book::load(&config).0.computers[0];
    assert!(saved.size == 2 && saved.fps == 120 && saved.bitrate == 40 && !saved.fullscreen && saved.app == "Steam Big Picture");
    t.click("quit");
    t.wait("ended there", |a| a.message.contains("was ended"));
    // a failure is said in the program's words
    t.click("new");
    t.fill(ADDRESS, "broken");
    t.click("connect");
    t.wait("the failure", |a| a.bad && a.message.contains("Failed to connect to broken"));

    // ---- share this computer
    t.click("view:share");
    t.wait("the host", |a| a.host.as_ref().is_some_and(|h| h.installed && !h.running));
    t.click("host:start");
    t.wait("sharing", |a| a.host.as_ref().is_some_and(|h| h.running));
    t.click("host:login-on");
    t.wait("at sign in", |a| a.host.as_ref().is_some_and(|h| h.at_login));
    assert!(t.log().contains("systemctl [--user] [start] [app-dev.lizardbyte.app.Sunshine.service]"));
    t.fill(USER, "ada");
    t.fill(PASSWORD, "s3cret\"pw");
    // a click in the password box moves the cursor, dots and all; nothing of it can be copied
    t.a.render(&mut t.c);
    let r = t.a.control(&format!("field:{PASSWORD}")).unwrap();
    let x = r.x + 10.0 + 2.0 * t.c.text_width_face("•", 14.0, glass_ui::Face::Regular);
    t.a.press(Button::Left, x, r.y + r.h / 2.0, Mods::default());
    t.a.release(Button::Left, x, r.y + r.h / 2.0);
    t.a.key(Key::Char('!'), Mods::default());
    assert_eq!(t.a.field_text(PASSWORD), "s3!cret\"pw");
    t.a.key(Key::Backspace, Mods::default());
    t.a.requests();
    t.a.key(Key::Char('a'), Mods { ctrl: true, ..Default::default() });
    t.a.key(Key::Char('c'), Mods { ctrl: true, ..Default::default() });
    assert!(!t.a.requests().iter().any(|r| matches!(r, Request::Copy(_))));
    t.click("set-login");
    t.wait("the sign-in", |a| a.message.contains("sign-in is set"));
    t.fill(PIN, "1111");
    t.fill(DEVICE, "Tablet");
    t.click("accept");
    t.wait("a wrong PIN", |a| a.bad && a.message.contains("refused"));
    t.fill(PIN, "4321");
    t.click("accept");
    t.wait("accepted", |a| a.message.contains("can now connect"));
    t.click("devices");
    t.wait("the paired", |a| a.devices.as_ref().is_some_and(|d| d.len() == 2));
    t.shot("remote-5-share.png");
    t.click("unpair:u-1");
    assert_eq!(t.a.devices.as_ref().unwrap().len(), 2, "it asks first");
    t.click("unpair:u-1");
    t.wait("removed", |a| a.devices.as_ref().is_some_and(|d| d.len() == 1 && d[0].name == "Laptop"));
    t.fill(PASSWORD, "wrong");
    t.click("devices");
    t.wait("a wrong password", |a| a.bad && a.message.contains("password"));
    let web = std::fs::read_to_string(base.join("web.log")).unwrap();
    assert!(web.contains(r#"["POST", "/api/pin", "ada:s3cret\"pw", "application/json", {"name": "Tablet", "pin": "4321"}]"#), "{web}");
    assert!(!t.log().contains("s3cret"), "the password is on no command line");
    t.click("firewall:remote-desktop");
    assert!(t.a.requests().iter().any(|r| matches!(r, Request::Spawn(v) if v[0].ends_with("glass-firewall") && v[1..] == ["--allow", "remote-desktop"])));
    t.click("host:stop");
    t.wait("stopped", |a| a.host.as_ref().is_some_and(|h| !h.running));

    // ---- without Moonlight, it can be installed
    std::fs::remove_file(bin.join("moonlight")).unwrap();
    t.a.go(View::Control);
    t.wait("missing", |a| a.moonlight == Some(false));
    t.shot("remote-6-no-moonlight.png");
    t.click("install:moonlight");
    t.wait("installed", |a| a.message.contains("moonlight-qt is installed"));
    assert!(t.log().contains("pacman [-S] [--noconfirm] [--needed] [moonlight-qt]"), "{}", t.log());

    // only Tailscale's own page is ever opened
    assert_eq!(sign_in_page("  https://login.tailscale.com/a/1 "), Some("https://login.tailscale.com/a/1".into()));
    assert_eq!(sign_in_page("https://evil.example/https://login.tailscale.com/"), None);
    assert_eq!(sign_in_page("https://login.tailscale.com/a/$(x)"), None);
    // a smaller window
    for view in [View::Control, View::Share, View::Anywhere] {
        t.a.go(view);
        let mut small = Canvas::new(700, 500);
        small.start_audit();
        t.a.render(&mut small);
        assert!(small.text_faults().is_empty(), "{view:?}: {:?}", small.text_faults());
    }
}
