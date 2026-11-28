//! Screen sharing end to end: a private session bus, the real xdg-desktop-portal frontend, Glass as the ScreenCast backend and a
//! PipeWire consumer (the "app") that receives the shared picture. Uses the PipeWire daemon of the running session for the stream.
use glass_shell::screencast;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::os::fd::OwnedFd;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

struct Guard(Vec<Child>);
impl Drop for Guard {
    fn drop(&mut self) {
        for c in &mut self.0 {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn picture(w: u32, h: u32, left: [u8; 3], right: [u8; 3]) -> Vec<u8> {
    let mut v = Vec::with_capacity((w * h * 4) as usize);
    for _y in 0..h {
        for x in 0..w {
            let c = if x < w / 2 { left } else { right };
            v.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    v
}

/// Call a portal method that answers through a Request, and wait for its Response.
fn portal_request(conn: &Connection, iface: &str, method: &str, build: impl FnOnce(&str) -> zbus::Message) -> (u32, HashMap<String, OwnedValue>) {
    let sender = conn.unique_name().unwrap().trim_start_matches(':').replace('.', "_");
    let token = format!("t{}", method.to_lowercase());
    let req = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface("org.freedesktop.portal.Request").unwrap().member("Response").unwrap().path(req.as_str()).unwrap().build();
    let mut iter = zbus::blocking::MessageIterator::for_match_rule(rule, conn, Some(8)).unwrap();
    let msg = build(&token);
    let _ = iface;
    conn.send(&msg).unwrap();
    let t0 = Instant::now();
    loop {
        if t0.elapsed() > Duration::from_secs(20) {
            panic!("no Response to {method}");
        }
        if let Some(Ok(m)) = iter.next() {
            let (code, res): (u32, HashMap<String, OwnedValue>) = m.body().deserialize().unwrap();
            return (code, res);
        }
    }
}

#[test]
fn an_app_can_share_the_screen_through_the_portal() {
    if !std::path::Path::new("/usr/lib/xdg-desktop-portal").exists() || Command::new("pw-cli").arg("info").arg("0").output().map(|o| !o.status.success()).unwrap_or(true) {
        eprintln!("skipped: needs xdg-desktop-portal and a running PipeWire");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("glass-sc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let (pdir, cfg) = (tmp.join("portals"), tmp.join("config/xdg-desktop-portal"));
    std::fs::create_dir_all(&pdir).unwrap();
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(pdir.join("glass.portal"), screencast::PORTAL_FILE).unwrap();
    std::fs::write(cfg.join("glass-portals.conf"), screencast::PORTALS_CONF).unwrap();
    let mut guard = Guard(vec![]);
    let mut bus = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().expect("dbus-daemon");
    let mut addr = String::new();
    BufReader::new(bus.stdout.take().unwrap()).read_line(&mut addr).unwrap();
    let addr = addr.trim().to_string();
    guard.0.push(bus);

    // Glass: the ScreenCast backend
    let portal = Arc::new(screencast::start(Some(&addr)).expect("backend"));
    // the user's side: answer the question the moment it appears
    let answer = Arc::new(Mutex::new(Some(true)));
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    {
        let (p, a, ask) = (portal.clone(), answer.clone(), asked.clone());
        std::thread::spawn(move || {
            loop {
                let Some(e) = p.wait(Duration::from_millis(100)) else { continue };
                {
                if let screencast::Event::Ask { id, app } = e {
                    ask.lock().unwrap().push(app);
                    let ans = a.lock().unwrap().unwrap_or(false);
                    p.respond(id, ans);
                }
                }
            }
        });
    }
    // the portal frontend
    let fe = Command::new("/usr/lib/xdg-desktop-portal")
        .arg("-r")
        .env("DBUS_SESSION_BUS_ADDRESS", &addr)
        .env("XDG_DESKTOP_PORTAL_DIR", &pdir)
        .env("XDG_CURRENT_DESKTOP", "Glass")
        .env("XDG_CONFIG_HOME", tmp.join("config"))
        .env("XDG_DATA_HOME", tmp.join("data"))
        .env("XDG_RUNTIME_DIR", std::env::var("XDG_RUNTIME_DIR").unwrap_or_default())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("xdg-desktop-portal");
    guard.0.push(fe);
    let conn = zbus::blocking::connection::Builder::address(addr.as_str()).unwrap().build().unwrap();
    let t0 = Instant::now();
    let proxy = loop {
        match zbus::blocking::Proxy::new(&conn, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.ScreenCast") {
            Ok(p) if p.get_property::<u32>("version").is_ok() => break p,
            _ => {
                assert!(t0.elapsed() < Duration::from_secs(20), "the portal frontend did not come up");
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    };
    eprintln!("STEP {}", line!());
    let source_types: u32 = proxy.get_property("AvailableSourceTypes").unwrap();
    assert_eq!(source_types & 1, 1, "the portal reports the monitor source from Glass");

    // keep the desktop picture fresh, like the compositor does every frame
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (p, s) = (portal.clone(), stop.clone());
        std::thread::spawn(move || {
            let pic = picture(640, 360, [220, 20, 20], [20, 20, 220]);
            while !s.load(std::sync::atomic::Ordering::Relaxed) {
                p.push_frame(640, 360, &pic);
                std::thread::sleep(Duration::from_millis(16));
            }
        });
    }
    std::thread::sleep(Duration::from_millis(100));

    eprintln!("STEP {}", line!());
    let empty: HashMap<&str, Value> = HashMap::new();
    let session_path = {
        let (code, res) = portal_request(&conn, "ScreenCast", "CreateSession", |tok| {
            let mut o: HashMap<&str, Value> = HashMap::new();
            o.insert("handle_token", Value::from(tok.to_string()));
            o.insert("session_handle_token", Value::from("glass_test_session"));
            zbus::Message::method_call("/org/freedesktop/portal/desktop", "CreateSession").unwrap().destination("org.freedesktop.portal.Desktop").unwrap().interface("org.freedesktop.portal.ScreenCast").unwrap().build(&(o,)).unwrap()
        });
        assert_eq!(code, 0, "CreateSession");
        let p: String = res.get("session_handle").map(|v| String::try_from(v.try_clone().unwrap()).unwrap_or_default()).unwrap_or_default();
        assert!(p.contains("glass_test_session"), "session handle {p}");
        p
    };
    let sp = ObjectPath::try_from(session_path.as_str()).unwrap();
    eprintln!("STEP {}", line!());
    let (code, _) = portal_request(&conn, "ScreenCast", "SelectSources", |tok| {
        let mut o: HashMap<&str, Value> = HashMap::new();
        o.insert("handle_token", Value::from(tok.to_string()));
        o.insert("types", Value::from(1u32));
        o.insert("cursor_mode", Value::from(2u32));
        zbus::Message::method_call("/org/freedesktop/portal/desktop", "SelectSources").unwrap().destination("org.freedesktop.portal.Desktop").unwrap().interface("org.freedesktop.portal.ScreenCast").unwrap().build(&(&sp, o)).unwrap()
    });
    assert_eq!(code, 0, "SelectSources");
    eprintln!("STEP {}", line!());
    let (code, res) = portal_request(&conn, "ScreenCast", "Start", |tok| {
        let mut o: HashMap<&str, Value> = HashMap::new();
        o.insert("handle_token", Value::from(tok.to_string()));
        zbus::Message::method_call("/org/freedesktop/portal/desktop", "Start").unwrap().destination("org.freedesktop.portal.Desktop").unwrap().interface("org.freedesktop.portal.ScreenCast").unwrap().build(&(&sp, "", o)).unwrap()
    });
    assert_eq!(code, 0, "Start was allowed");
    assert_eq!(asked.lock().unwrap().len(), 1, "the user was asked exactly once");
    let streams: Vec<(u32, HashMap<String, OwnedValue>)> = res.get("streams").and_then(|v| Vec::<(u32, HashMap<String, OwnedValue>)>::try_from(v.try_clone().ok()?).ok()).expect("streams in the Start result");
    assert_eq!(streams.len(), 1);
    let (node, props) = &streams[0];
    let size: (i32, i32) = props.get("size").map(|v| <(i32, i32)>::try_from(v.try_clone().unwrap()).unwrap()).unwrap();
    assert_eq!(size, (640, 360), "the stream is the size of the screen");
    assert!(portal.shared.wants_frames(), "the compositor is told someone is watching");
    assert_eq!(portal.watching().len(), 1);

    // the app: open the PipeWire remote the portal prepared and read a frame
    eprintln!("STEP {}", line!());
    let reply = conn
        .call_method(Some("org.freedesktop.portal.Desktop"), "/org/freedesktop/portal/desktop", Some("org.freedesktop.portal.ScreenCast"), "OpenPipeWireRemote", &(&sp, empty.clone()))
        .expect("OpenPipeWireRemote");
    let fd: zbus::zvariant::OwnedFd = reply.body().deserialize().unwrap();
    let fd: OwnedFd = fd.into();
    eprintln!("STEP {}", line!());
    let got = consume(fd, *node);
    let (w, h, px) = got.expect("a frame arrived over PipeWire");
    assert_eq!((w, h), (640, 360));
    let at = |x: u32, y: u32| -> [u8; 3] {
        let i = ((y * w + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2]]
    };
    let (l, r) = (at(100, 180), at(540, 180));
    assert!(l[0] > 180 && l[2] < 60, "left half is red: {l:?}");
    assert!(r[2] > 180 && r[0] < 60, "right half is blue: {r:?}");

    // Nacre ends the share (the Stop sharing button): the stream goes away and frames stop being copied
    eprintln!("STEP {}", line!());
    portal.stop_all();
    std::thread::sleep(Duration::from_millis(400));
    assert!(!portal.shared.wants_frames(), "after Stop sharing nobody is watching");
    assert!(portal.watching().is_empty());

    // a refusal is reported to the app as "cancelled" and creates nothing
    *answer.lock().unwrap() = Some(false);
    let (code, res) = portal_request(&conn, "ScreenCast", "CreateSession", |tok| {
        let mut o: HashMap<&str, Value> = HashMap::new();
        o.insert("handle_token", Value::from(tok.to_string()));
        o.insert("session_handle_token", Value::from("glass_test_session2"));
        zbus::Message::method_call("/org/freedesktop/portal/desktop", "CreateSession").unwrap().destination("org.freedesktop.portal.Desktop").unwrap().interface("org.freedesktop.portal.ScreenCast").unwrap().build(&(o,)).unwrap()
    });
    assert_eq!(code, 0);
    let p2: String = res.get("session_handle").map(|v| String::try_from(v.try_clone().unwrap()).unwrap_or_default()).unwrap_or_default();
    let sp2 = ObjectPath::try_from(p2.as_str()).unwrap();
    let (code, _) = portal_request(&conn, "ScreenCast", "SelectSources", |tok| {
        let mut o: HashMap<&str, Value> = HashMap::new();
        o.insert("handle_token", Value::from(tok.to_string()));
        zbus::Message::method_call("/org/freedesktop/portal/desktop", "SelectSources").unwrap().destination("org.freedesktop.portal.Desktop").unwrap().interface("org.freedesktop.portal.ScreenCast").unwrap().build(&(&sp2, o)).unwrap()
    });
    assert_eq!(code, 0);
    let (code, res) = portal_request(&conn, "ScreenCast", "Start", |tok| {
        let mut o: HashMap<&str, Value> = HashMap::new();
        o.insert("handle_token", Value::from(tok.to_string()));
        zbus::Message::method_call("/org/freedesktop/portal/desktop", "Start").unwrap().destination("org.freedesktop.portal.Desktop").unwrap().interface("org.freedesktop.portal.ScreenCast").unwrap().build(&(&sp2, "", o)).unwrap()
    });
    assert_eq!(code, 1, "a refused share is reported as cancelled");
    assert!(res.get("streams").is_none());
    assert_eq!(asked.lock().unwrap().len(), 2, "asked again");
    assert!(!portal.shared.wants_frames() && portal.watching().is_empty(), "a refused share creates no stream");
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Connect to the PipeWire remote the portal handed over and read the first frame of `node`.
fn consume(fd: OwnedFd, node: u32) -> Option<(u32, u32, Vec<u8>)> {
    use pipewire as pw;
    use pw::spa;
    let (tx, rx) = std::sync::mpsc::channel::<(u32, u32, Vec<u8>)>();
    let th = std::thread::spawn(move || {
        pw::init();
        let ml = pw::main_loop::MainLoopRc::new(None).ok()?;
        let ctx = pw::context::ContextRc::new(&ml, None).ok()?;
        eprintln!("CONSUMER connect_fd");
        let core = ctx.connect_fd_rc(fd, None).map_err(|e| eprintln!("connect_fd failed {e}")).ok()?;
        eprintln!("CONSUMER connected");
        let stream = pw::stream::StreamBox::new(&core, "glass-test-consumer", pw::properties::properties! { *pw::keys::MEDIA_TYPE => "Video", *pw::keys::MEDIA_CATEGORY => "Capture", *pw::keys::MEDIA_ROLE => "Screen" }).ok()?;
        struct D {
            info: spa::param::video::VideoInfoRaw,
            tx: std::sync::mpsc::Sender<(u32, u32, Vec<u8>)>,
            ml: pw::main_loop::MainLoopWeak,
            done: bool,
        }
        let d = D { info: Default::default(), tx, ml: ml.downgrade(), done: false };
        let _l = stream
            .add_local_listener_with_user_data(d)
            .state_changed(|_, _, o, n| eprintln!("CONSUMER state {o:?} -> {n:?}"))
            .param_changed(|_, d, id, p| {
                if let Some(p) = p {
                    if id == spa::param::ParamType::Format.as_raw() {
                        let _ = d.info.parse(p);
                    }
                }
            })
            .process(|s, d| {
                if d.done {
                    return;
                }
                let Some(mut b) = s.dequeue_buffer() else { return };
                eprintln!("CONSUMER buffer");
                let (w, h) = (d.info.size().width, d.info.size().height);
                let Some(data) = b.datas_mut().first_mut() else { return };
                let size = data.chunk().size() as usize;
                if w == 0 || size < (w * h * 4) as usize {
                    return;
                }
                let Some(bytes) = data.data() else { return };
                let frame = bytes[..(w * h * 4) as usize].to_vec();
                // skip blank first buffers
                if frame.iter().step_by(4096).all(|&v| v == 0) {
                    return;
                }
                d.done = true;
                let _ = d.tx.send((w, h, frame));
                if let Some(m) = d.ml.upgrade() {
                    m.quit();
                }
            })
            .register()
            .ok()?;
        let obj = spa::pod::object!(
            spa::utils::SpaTypes::ObjectParamFormat,
            spa::param::ParamType::EnumFormat,
            spa::pod::property!(spa::param::format::FormatProperties::MediaType, Id, spa::param::format::MediaType::Video),
            spa::pod::property!(spa::param::format::FormatProperties::MediaSubtype, Id, spa::param::format::MediaSubtype::Raw),
            spa::pod::property!(spa::param::format::FormatProperties::VideoFormat, Choice, Enum, Id, spa::param::video::VideoFormat::RGBx, spa::param::video::VideoFormat::RGBx, spa::param::video::VideoFormat::RGBA, spa::param::video::VideoFormat::BGRx),
        );
        let bytes = spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &spa::pod::Value::Object(obj)).unwrap().0.into_inner();
        let mut params = [spa::pod::Pod::from_bytes(&bytes).unwrap()];
        stream.connect(spa::utils::Direction::Input, Some(node), pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS, &mut params).ok()?;
        // give up after a while
        let ml2 = ml.downgrade();
        let t = ml.loop_().add_timer(move |_| {
            if let Some(m) = ml2.upgrade() {
                m.quit();
            }
        });
        let _ = t.update_timer(Some(Duration::from_secs(12)), None);
        eprintln!("CONSUMER run");
        ml.run();
        eprintln!("CONSUMER done");
        Some(())
    });
    let r = rx.recv_timeout(Duration::from_secs(15)).ok();
    let _ = th.join();
    r
}
