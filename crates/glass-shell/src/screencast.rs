//! Screen sharing. Nacre is its own `xdg-desktop-portal` ScreenCast backend: an app (browser, OBS, a call) asks the portal, the
//! portal asks Glass, Nacre shows "Share your screen?", and on approval publishes the desktop as a PipeWire video stream that
//! only that app is given. Frames come from the compositor's finished picture. The picture is only copied while someone watches.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use pipewire as pw;
use pw::spa;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

pub const BACKEND_NAME: &str = "org.freedesktop.impl.portal.desktop.glass";
const PATH: &str = "/org/freedesktop/portal/desktop";

/// The newest desktop picture (RGBA, opaque).
#[derive(Default)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub seq: u64,
}
#[derive(Default)]
pub struct Shared {
    frame: Mutex<Frame>,
    /// Streams being watched right now.
    pub watchers: AtomicUsize,
    pub size: Mutex<(u32, u32)>,
}
impl Shared {
    pub fn wants_frames(&self) -> bool {
        self.watchers.load(Ordering::Relaxed) > 0
    }
}

enum Cmd {
    Create { key: u64, w: u32, h: u32, reply: Sender<Result<u32, String>> },
    Destroy(u64),
}

/// What the shell must show.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// An app asks to see the screen. Answer with [`Portal::respond`].
    Ask { id: u64, app: String },
    /// The ask was withdrawn (the app went away).
    Withdrawn(u64),
    /// Sharing began or ended (for the indicator).
    Changed,
}

type Waiters = Arc<Mutex<HashMap<u64, futures_channel::oneshot::Sender<bool>>>>;
struct State {
    shared: Arc<Shared>,
    tx: Sender<Event>,
    waiters: Waiters,
    pw: pw::channel::Sender<Cmd>,
    /// session object path -> (stream key, app)
    sessions: Mutex<HashMap<String, (u64, String)>>,
    next: AtomicU64,
}
#[derive(Clone)]
struct Backend(Arc<State>);
struct Session {
    path: String,
    st: Arc<State>,
}

fn teardown(st: &State, path: &str) -> bool {
    let gone = st.sessions.lock().unwrap().remove(path);
    if let Some((key, _)) = gone {
        let _ = st.pw.send(Cmd::Destroy(key));
        let _ = st.tx.send(Event::Changed);
        true
    } else {
        false
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Session")]
impl Session {
    async fn close(&self, #[zbus(object_server)] server: &zbus::ObjectServer) {
        teardown(&self.st, &self.path);
        let _ = server.remove::<Session, _>(self.path.as_str()).await;
    }
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

type Results = HashMap<String, OwnedValue>;

#[zbus::interface(name = "org.freedesktop.impl.portal.ScreenCast")]
impl Backend {
    async fn create_session(&self, _handle: ObjectPath<'_>, session_handle: ObjectPath<'_>, app_id: String, _options: HashMap<String, OwnedValue>, #[zbus(object_server)] server: &zbus::ObjectServer) -> zbus::fdo::Result<(u32, Results)> {
        let path = session_handle.to_string();
        let _ = server.at(path.as_str(), Session { path: path.clone(), st: self.0.clone() }).await;
        self.0.sessions.lock().unwrap().insert(path, (0, app_id));
        Ok((0, Results::new()))
    }
    async fn select_sources(&self, _handle: ObjectPath<'_>, _session_handle: ObjectPath<'_>, _app_id: String, _options: HashMap<String, OwnedValue>) -> zbus::fdo::Result<(u32, Results)> {
        Ok((0, Results::new()))
    }
    async fn start(&self, _handle: ObjectPath<'_>, session_handle: ObjectPath<'_>, app_id: String, _parent_window: String, _options: HashMap<String, OwnedValue>) -> zbus::fdo::Result<(u32, Results)> {
        let path = session_handle.to_string();
        let id = self.0.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (otx, orx) = futures_channel::oneshot::channel();
        self.0.waiters.lock().unwrap().insert(id, otx);
        let _ = self.0.tx.send(Event::Ask { id, app: app_id.clone() });
        // 2 = ended, 1 = cancelled by the user, 0 = allowed
        let allowed = orx.await.unwrap_or(false);
        if !allowed {
            let _ = self.0.tx.send(Event::Withdrawn(id));
            return Ok((1, Results::new()));
        }
        let (w, h) = *self.0.shared.size.lock().unwrap();
        let (w, h) = if w == 0 || h == 0 { (1280, 800) } else { (w, h) };
        let (rtx, rrx) = channel();
        let key = id;
        if self.0.pw.send(Cmd::Create { key, w, h, reply: rtx }).is_err() {
            return Err(zbus::fdo::Error::Failed("PipeWire is not available".into()));
        }
        let node = blocking_wait(rrx).await.map_err(zbus::fdo::Error::Failed)?;
        self.0.sessions.lock().unwrap().insert(path, (key, app_id));
        let mut props: HashMap<String, Value> = HashMap::new();
        props.insert("position".into(), Value::from((0i32, 0i32)));
        props.insert("size".into(), Value::from((w as i32, h as i32)));
        props.insert("source_type".into(), Value::from(1u32));
        let streams = Value::from(vec![(node, props)]);
        let mut r = Results::new();
        r.insert("streams".into(), OwnedValue::try_from(streams).map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?);
        let _ = self.0.tx.send(Event::Changed);
        Ok((0, r))
    }
    #[zbus(property)]
    fn available_source_types(&self) -> u32 {
        1 // monitor
    }
    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        2 // the pointer is part of the picture
    }
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        4
    }
}

/// Wait for a std channel without blocking the D-Bus executor thread.
async fn blocking_wait<T>(rx: Receiver<Result<T, String>>) -> Result<T, String> {
    for _ in 0..200 {
        match rx.try_recv() {
            Ok(v) => return v,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err("the video stream could not be created".into()),
            Err(_) => {}
        }
        async_io::Timer::after(std::time::Duration::from_millis(25)).await;
    }
    Err("the video stream did not start in time".into())
}

pub struct Portal {
    rx: Mutex<Receiver<Event>>,
    pub shared: Arc<Shared>,
    st: Arc<State>,
    conn: zbus::blocking::Connection,
}
impl Portal {
    /// The next thing the shell must react to, if any.
    pub fn poll(&self) -> Option<Event> {
        self.rx.lock().unwrap().try_recv().ok()
    }
    pub fn wait(&self, d: std::time::Duration) -> Option<Event> {
        self.rx.lock().unwrap().recv_timeout(d).ok()
    }
    /// The user's answer to an `Ask`.
    pub fn respond(&self, id: u64, allow: bool) {
        if let Some(w) = self.st.waiters.lock().unwrap().remove(&id) {
            let _ = w.send(allow);
        }
    }
    /// Apps currently watching (their portal app ids).
    pub fn watching(&self) -> Vec<String> {
        self.st.sessions.lock().unwrap().values().filter(|(k, _)| *k != 0).map(|(_, a)| if a.is_empty() { "an app".to_string() } else { a.clone() }).collect()
    }
    /// End every share (the "Stop sharing" button).
    pub fn stop_all(&self) {
        let paths: Vec<String> = self.st.sessions.lock().unwrap().iter().filter(|(_, (k, _))| *k != 0).map(|(p, _)| p.clone()).collect();
        for p in paths {
            teardown(&self.st, &p);
            let _ = self.conn.emit_signal(None::<&str>, p.as_str(), "org.freedesktop.impl.portal.Session", "Closed", &());
        }
    }
    /// Offer a finished desktop picture (RGBA). Cheap when nobody watches.
    pub fn push_frame(&self, w: u32, h: u32, rgba: &[u8]) {
        *self.shared.size.lock().unwrap() = (w, h);
        if !self.shared.wants_frames() || rgba.len() != (w * h * 4) as usize {
            return;
        }
        let mut f = self.shared.frame.lock().unwrap();
        f.w = w;
        f.h = h;
        f.rgba.clear();
        f.rgba.extend_from_slice(rgba);
        f.seq += 1;
    }
    pub fn unique_name(&self) -> String {
        self.conn.unique_name().map(|n| n.to_string()).unwrap_or_default()
    }
}

struct StreamData {
    shared: Arc<Shared>,
    size: (u32, u32),
    reply: Option<Sender<Result<u32, String>>>,
}
struct Entry {
    stream: pw::stream::StreamRc,
    _listener: pw::stream::StreamListener<StreamData>,
    seq: u64,
}

fn pod_bytes(o: spa::pod::Object) -> Vec<u8> {
    spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &spa::pod::Value::Object(o)).unwrap().0.into_inner()
}

fn make_stream(core: &pw::core::CoreRc, key: u64, w: u32, h: u32, shared: Arc<Shared>, reply: Sender<Result<u32, String>>) -> Result<Entry, String> {
    let stream = pw::stream::StreamRc::new(
        core.clone(),
        &format!("glass-screen-{key}"),
        pw::properties::properties! {
            *pw::keys::MEDIA_CLASS => "Video/Source",
            *pw::keys::NODE_NAME => format!("glass-screen-{key}"),
            *pw::keys::NODE_DESCRIPTION => "Nacre desktop",
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )
    .map_err(|e| e.to_string())?;
    let data = StreamData { shared, size: (w, h), reply: Some(reply) };
    let listener = stream
        .add_local_listener_with_user_data(data)
        .state_changed(|s, d, _old, new| match new {
            pw::stream::StreamState::Paused | pw::stream::StreamState::Streaming => {
                if let Some(r) = d.reply.take() {
                    let _ = r.send(Ok(s.node_id()));
                }
                d.shared.watchers.fetch_add(0, Ordering::Relaxed);
            }
            pw::stream::StreamState::Error(e) => {
                if let Some(r) = d.reply.take() {
                    let _ = r.send(Err(e));
                }
            }
            _ => {}
        })
        .param_changed(|s, d, id, param| {
            if param.is_none() || id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            let (w, h) = d.size;
            let stride = (w * 4) as i32;
            let int = |k: u32, v: i32| spa::pod::Property::new(k, spa::pod::Value::Int(v));
            let obj = spa::pod::Object {
                type_: spa::utils::SpaTypes::ObjectParamBuffers.as_raw(),
                id: spa::param::ParamType::Buffers.as_raw(),
                properties: vec![
                    spa::pod::Property::new(
                        spa::sys::SPA_PARAM_BUFFERS_buffers,
                        spa::pod::Value::Choice(spa::pod::ChoiceValue::Int(spa::utils::Choice(spa::utils::ChoiceFlags::empty(), spa::utils::ChoiceEnum::Range { default: 4, min: 2, max: 8 }))),
                    ),
                    int(spa::sys::SPA_PARAM_BUFFERS_blocks, 1),
                    int(spa::sys::SPA_PARAM_BUFFERS_size, stride * h as i32),
                    int(spa::sys::SPA_PARAM_BUFFERS_stride, stride),
                    int(spa::sys::SPA_PARAM_BUFFERS_dataType, (1 << spa::sys::SPA_DATA_MemPtr) | (1 << spa::sys::SPA_DATA_MemFd)),
                ],
            };
            let bytes = pod_bytes(obj);
            if let Some(p) = spa::pod::Pod::from_bytes(&bytes) {
                let _ = s.update_params(&mut [p]);
            }
        })
        .process(|s, d| {
            let Some(mut buf) = s.dequeue_buffer() else { return };
            let datas = buf.datas_mut();
            let Some(data) = datas.first_mut() else { return };
            let (w, h) = d.size;
            let f = d.shared.frame.lock().unwrap();
            let n = (w * h * 4) as usize;
            let written = match data.data() {
                Some(out) if out.len() >= n && f.rgba.len() == (f.w * f.h * 4) as usize && f.w > 0 => {
                    if (f.w, f.h) == (w, h) {
                        out[..n].copy_from_slice(&f.rgba[..n]);
                    } else {
                        // the screen changed size since the share began: scale the picture to the size that was promised
                        for y in 0..h {
                            let sy = (y as u64 * f.h as u64 / h as u64) as usize;
                            for x in 0..w {
                                let sx = (x as u64 * f.w as u64 / w as u64) as usize;
                                let (si, di) = ((sy * f.w as usize + sx) * 4, ((y * w + x) * 4) as usize);
                                out[di..di + 4].copy_from_slice(&f.rgba[si..si + 4]);
                            }
                        }
                    }
                    n
                }
                _ => 0,
            };
            drop(f);
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = (w * 4) as i32;
            *chunk.size_mut() = written as u32;
        })
        .register()
        .map_err(|e| e.to_string())?;
    let formats = spa::pod::object!(
        spa::utils::SpaTypes::ObjectParamFormat,
        spa::param::ParamType::EnumFormat,
        spa::pod::property!(spa::param::format::FormatProperties::MediaType, Id, spa::param::format::MediaType::Video),
        spa::pod::property!(spa::param::format::FormatProperties::MediaSubtype, Id, spa::param::format::MediaSubtype::Raw),
        spa::pod::property!(spa::param::format::FormatProperties::VideoFormat, Choice, Enum, Id, spa::param::video::VideoFormat::RGBx, spa::param::video::VideoFormat::RGBx, spa::param::video::VideoFormat::RGBA),
        spa::pod::property!(spa::param::format::FormatProperties::VideoSize, Rectangle, spa::utils::Rectangle { width: w, height: h }),
        spa::pod::property!(spa::param::format::FormatProperties::VideoFramerate, Choice, Range, Fraction, spa::utils::Fraction { num: 30, denom: 1 }, spa::utils::Fraction { num: 0, denom: 1 }, spa::utils::Fraction { num: 120, denom: 1 }),
    );
    let bytes = pod_bytes(formats);
    let mut params = [spa::pod::Pod::from_bytes(&bytes).ok_or("bad format pod")?];
    stream.connect(spa::utils::Direction::Output, None, pw::stream::StreamFlags::DRIVER | pw::stream::StreamFlags::MAP_BUFFERS, &mut params).map_err(|e| e.to_string())?;
    Ok(Entry { stream, _listener: listener, seq: 0 })
}

fn pw_thread(shared: Arc<Shared>, rx: pw::channel::Receiver<Cmd>, ready: Sender<Result<(), String>>) {
    pw::init();
    let setup = || -> Result<_, String> {
        let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|e| e.to_string())?;
        let context = pw::context::ContextRc::new(&mainloop, None).map_err(|e| e.to_string())?;
        let core = context.connect_rc(None).map_err(|e| format!("cannot reach PipeWire: {e}"))?;
        Ok((mainloop, context, core))
    };
    let (mainloop, _context, core) = match setup() {
        Ok(v) => v,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let streams: Rc<RefCell<HashMap<u64, Entry>>> = Rc::new(RefCell::new(HashMap::new()));
    let (s1, sh1, core1) = (streams.clone(), shared.clone(), core.clone());
    let _rx = rx.attach(mainloop.loop_(), move |cmd| match cmd {
        Cmd::Create { key, w, h, reply } => match make_stream(&core1, key, w, h, sh1.clone(), reply.clone()) {
            Ok(e) => {
                sh1.watchers.fetch_add(1, Ordering::Relaxed);
                s1.borrow_mut().insert(key, e);
            }
            Err(e) => {
                let _ = reply.send(Err(e));
            }
        },
        Cmd::Destroy(key) => {
            if let Some(e) = s1.borrow_mut().remove(&key) {
                let _ = e.stream.disconnect();
                sh1.watchers.fetch_sub(1, Ordering::Relaxed);
            }
        }
    });
    // a new picture (30 per second at most) wakes the streams
    let (s2, sh2) = (streams.clone(), shared.clone());
    let timer = mainloop.loop_().add_timer(move |_| {
        let seq = sh2.frame.lock().unwrap().seq;
        for e in s2.borrow_mut().values_mut() {
            if e.seq != seq {
                e.seq = seq;
                let _ = e.stream.trigger_process();
            }
        }
    });
    let _ = timer.update_timer(Some(std::time::Duration::from_millis(33)), Some(std::time::Duration::from_millis(33)));
    let _ = ready.send(Ok(()));
    mainloop.run();
}

/// Become the ScreenCast backend on the session bus (or the bus at `address`, for tests).
pub fn start(address: Option<&str>) -> Result<Portal, String> {
    let shared = Arc::new(Shared::default());
    let (pw_tx, pw_rx) = pw::channel::channel::<Cmd>();
    let (rdy_tx, rdy_rx) = channel();
    let sh = shared.clone();
    std::thread::Builder::new().name("glass-pipewire".into()).spawn(move || pw_thread(sh, pw_rx, rdy_tx)).map_err(|e| e.to_string())?;
    rdy_rx.recv_timeout(std::time::Duration::from_secs(5)).map_err(|_| "PipeWire did not start".to_string())??;
    let (tx, rx) = channel();
    let st = Arc::new(State { shared: shared.clone(), tx, waiters: Arc::new(Mutex::new(HashMap::new())), pw: pw_tx, sessions: Mutex::new(HashMap::new()), next: AtomicU64::new(0) });
    let builder = match address {
        Some(a) => zbus::blocking::connection::Builder::address(a),
        None => zbus::blocking::connection::Builder::session(),
    }
    .map_err(|e| format!("bus: {e}"))?;
    let conn = builder.name(BACKEND_NAME).map_err(|e| e.to_string())?.serve_at(PATH, Backend(st.clone())).map_err(|e| format!("serve: {e}"))?.build().map_err(|e| format!("connect: {e}"))?;
    Ok(Portal { rx: Mutex::new(rx), shared, st, conn })
}

/// The portal description file that makes xdg-desktop-portal use this backend in a Nacre session.
pub const PORTAL_FILE: &str = "[portal]\nDBusName=org.freedesktop.impl.portal.desktop.glass\nInterfaces=org.freedesktop.impl.portal.ScreenCast;\nUseIn=glass;\n";
pub const PORTALS_CONF: &str = "[preferred]\ndefault=gtk\norg.freedesktop.impl.portal.ScreenCast=glass\n";
