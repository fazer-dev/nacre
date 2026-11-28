//! The desktop portal's file chooser (`org.freedesktop.impl.portal.FileChooser`): what Firefox, Chromium, GTK and Qt
//! programs and sandboxed apps ask when they need a file. `xdg-desktop-portal` passes each question here, and Files opens
//! as the picker to answer it. A Nacre session runs this; see docs/FILES.md.
use glass_ui::picker::{Filter, Mode, Picking, Request};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

pub const NAME: &str = "org.freedesktop.impl.portal.desktop.glassfiles";
pub const PATH: &str = "/org/freedesktop/portal/desktop";
/// (kind of file, [(0: glob, 1: media type; pattern)])
type Kind = (String, Vec<(u32, String)>);
type Options = HashMap<String, OwnedValue>;
type Results = HashMap<String, OwnedValue>;
/// (id, label, [(value, label)], default)
type Choice = (String, String, Vec<(String, String)>, String);

fn get<T: TryFrom<OwnedValue>>(o: &Options, key: &str) -> Option<T> {
    o.get(key).and_then(|v| v.try_clone().ok()).and_then(|v| T::try_from(v).ok())
}
/// A path the way portals send them: bytes ending in a zero.
fn path(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut b = bytes;
    while b.last() == Some(&0) {
        b.pop();
    }
    let p = PathBuf::from(std::ffi::OsString::from_vec(b));
    p.is_absolute().then_some(p)
}
fn kinds(o: &Options) -> (Vec<Kind>, usize) {
    let mut all: Vec<Kind> = get(o, "filters").unwrap_or_default();
    let current: Option<Kind> = get(o, "current_filter");
    let mut at = 0;
    if let Some(c) = current {
        match all.iter().position(|k| *k == c) {
            Some(i) => at = i,
            // one that is not in the list stands on its own at the front
            None => all.insert(0, c),
        }
    }
    (all, at)
}
/// What the picker is asked for one of the three questions.
pub fn request(method: &str, title: &str, o: &Options) -> Request {
    let (all, filter) = kinds(o);
    let mode = match method {
        "SaveFile" => Mode::Save,
        "SaveFiles" => Mode::Folder,
        _ if get::<bool>(o, "directory") == Some(true) => Mode::Folder,
        _ => Mode::Open,
    };
    let current_file = get::<Vec<u8>>(o, "current_file").and_then(path);
    let dir = current_file.as_ref().and_then(|f| f.parent().map(PathBuf::from)).or_else(|| get::<Vec<u8>>(o, "current_folder").and_then(path)).or_else(|| std::env::var_os("HOME").map(PathBuf::from));
    let name = get::<String>(o, "current_name").or_else(|| current_file.as_ref().and_then(|f| f.file_name().map(|n| n.to_string_lossy().into_owned()))).unwrap_or_default();
    Request {
        mode,
        multiple: method == "OpenFile" && get::<bool>(o, "multiple") == Some(true),
        title: title.to_string(),
        accept: get::<String>(o, "accept_label").unwrap_or_default(),
        name: if mode == Mode::Save { name.replace('/', "_") } else { String::new() },
        dir,
        filters: all.into_iter().map(|(name, p)| Filter { name, patterns: p.into_iter().map(|x| x.1).collect() }).collect(),
        filter,
    }
}
/// A file name in `dir` that is free: "a.txt", else "a (2).txt", ...
fn free_name(dir: &std::path::Path, name: &str) -> PathBuf {
    let (stem, ext) = match name.rfind('.').filter(|&i| i > 0) {
        Some(i) => name.split_at(i),
        None => (name, ""),
    };
    std::iter::once(name.to_string()).chain((2..1000).map(|n| format!("{stem} ({n}){ext}"))).map(|n| dir.join(n)).find(|p| p.symlink_metadata().is_err()).unwrap_or_else(|| dir.join(name))
}
/// The reply: what was chosen, with the choices and kind of file the program offered.
pub fn results(method: &str, o: &Options, paths: Vec<PathBuf>, filter: usize) -> Results {
    let mut out = Results::new();
    let mut put = |k: &str, v: Value| {
        if let Ok(v) = v.try_to_owned() {
            out.insert(k.to_string(), v);
        }
    };
    let paths = if method == "SaveFiles" {
        // several files into the chosen folder, none of them over an existing one
        let dir = paths.first().cloned().unwrap_or_default();
        get::<Vec<Vec<u8>>>(o, "files").unwrap_or_default().into_iter().filter_map(|mut f| {
            f.retain(|&b| b != 0);
            let name = PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(f));
            name.file_name().map(|n| free_name(&dir, &n.to_string_lossy()))
        }).collect()
    } else {
        paths
    };
    put("uris", Value::from(paths.iter().map(|p| glass_ui::mime::uri_of(p)).collect::<Vec<String>>()));
    if let Some(k) = kinds(o).0.get(filter) {
        put("current_filter", Value::from(k.clone()));
    }
    // extra choices a program offered are answered with their defaults
    let choices: Vec<Choice> = get(o, "choices").unwrap_or_default();
    if !choices.is_empty() {
        put("choices", Value::from(choices.into_iter().map(|c| (c.0, c.3)).collect::<Vec<(String, String)>>()));
    }
    if method == "OpenFile" {
        put("writable", Value::from(true));
    }
    out
}

/// The handle through which a question can be withdrawn.
struct Withdraw(Arc<Mutex<Option<Picking>>>);
#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl Withdraw {
    fn close(&self) {
        // dropping it ends the picker
        self.0.lock().unwrap().take();
    }
}

struct Chooser {
    program: PathBuf,
}
impl Chooser {
    async fn ask(&self, method: &'static str, handle: ObjectPath<'_>, title: String, options: Options, server: &zbus::ObjectServer) -> (u32, Results) {
        let picking = match Picking::start_with(&self.program, &request(method, &title, &options)) {
            Ok(p) => Arc::new(Mutex::new(Some(p))),
            Err(e) => {
                eprintln!("glass-files: {e}");
                return (2, Results::new());
            }
        };
        let handle = handle.to_owned();
        let _ = server.at(&handle, Withdraw(picking.clone())).await;
        let (tx, rx) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let answer = loop {
                std::thread::sleep(Duration::from_millis(40));
                let mut held = picking.lock().unwrap();
                match held.as_mut().map(Picking::poll) {
                    Some(None) => continue,
                    Some(Some(a)) => break a,
                    None => break None,
                }
            };
            let _ = tx.send(answer);
        });
        let answer = rx.await.ok().flatten();
        let _ = server.remove::<Withdraw, _>(&handle).await;
        match answer {
            Some(a) => (0, results(method, &options, a.paths(), a.filter)),
            // 1: the person said no
            None => (1, Results::new()),
        }
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl Chooser {
    async fn open_file(&self, handle: ObjectPath<'_>, _app_id: String, _parent_window: String, title: String, options: Options, #[zbus(object_server)] server: &zbus::ObjectServer) -> (u32, Results) {
        self.ask("OpenFile", handle, title, options, server).await
    }
    async fn save_file(&self, handle: ObjectPath<'_>, _app_id: String, _parent_window: String, title: String, options: Options, #[zbus(object_server)] server: &zbus::ObjectServer) -> (u32, Results) {
        self.ask("SaveFile", handle, title, options, server).await
    }
    async fn save_files(&self, handle: ObjectPath<'_>, _app_id: String, _parent_window: String, title: String, options: Options, #[zbus(object_server)] server: &zbus::ObjectServer) -> (u32, Results) {
        self.ask("SaveFiles", handle, title, options, server).await
    }
}

/// Serve until the session (or the bus) goes away.
pub fn serve() -> Result<(), String> {
    let program = std::env::var_os("GLASS_PICKER").map(PathBuf::from).or_else(|| std::env::current_exe().ok()).unwrap_or_else(|| "glass-files".into());
    let connection = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.serve_at(PATH, Chooser { program }))
        .and_then(|b| b.build())
        .map_err(|e| format!("no session bus: {e}"))?;
    // queued, not refused: a session starting as the last one ends takes the name over as soon as it is free
    connection.request_name_with_flags(NAME, Default::default()).map_err(|e| format!("cannot provide {NAME}: {e}"))?;
    println!("glass-files: serving {NAME}");
    let persist = std::env::var_os("GLASS_FILES_DBUS_PERSIST").is_some();
    let parent = std::os::unix::process::parent_id();
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if (persist && std::os::unix::process::parent_id() != parent) || connection.inner().is_closed() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn options(v: Vec<(&str, Value<'static>)>) -> Options {
        v.into_iter().map(|(k, v)| (k.to_string(), v.try_to_owned().unwrap())).collect()
    }
    #[test]
    fn portal_questions_become_picker_requests_and_answers() {
        let images: Kind = ("Images".into(), vec![(1, "image/*".into()), (0, "*.svg".into())]);
        let all: Kind = ("All".into(), vec![(0, "*".into())]);
        let o = options(vec![
            ("multiple", Value::from(true)),
            ("accept_label", Value::from("_Upload")),
            ("filters", Value::from(vec![all.clone(), images.clone()])),
            ("current_filter", Value::from(images.clone())),
            ("current_folder", Value::from(b"/tmp/x\0".to_vec())),
            ("choices", Value::from(vec![("enc".to_string(), "Encoding".to_string(), vec![("u".to_string(), "UTF-8".to_string())], "u".to_string())])),
        ]);
        let r = request("OpenFile", "File Upload", &o);
        assert!(r.mode == Mode::Open && r.multiple && r.accept == "_Upload" && r.title == "File Upload" && r.filter == 1);
        assert!(r.dir == Some("/tmp/x".into()) && r.filters[1].patterns == ["image/*", "*.svg"], "{r:?}");
        let out = results("OpenFile", &o, vec!["/tmp/x/a b.png".into()], 1);
        let uris: Vec<String> = get(&out, "uris").unwrap();
        assert_eq!(uris, ["file:///tmp/x/a%20b.png"]);
        assert_eq!(get::<Kind>(&out, "current_filter"), Some(images));
        assert_eq!(get::<Vec<(String, String)>>(&out, "choices"), Some(vec![("enc".into(), "u".into())]));
        let save = request("SaveFile", "", &options(vec![("current_file", Value::from(b"/tmp/y/report.pdf\0".to_vec()))]));
        assert!(save.mode == Mode::Save && save.name == "report.pdf" && save.dir == Some("/tmp/y".into()) && !save.multiple);
        assert_eq!(request("SaveFile", "", &options(vec![("current_name", Value::from("../x"))])).name, ".._x");
        assert_eq!(request("OpenFile", "", &options(vec![("directory", Value::from(true))])).mode, Mode::Folder);
        // several files into a folder, never over one that is there
        let dir = std::env::temp_dir().join(format!("nacre-portal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let o = options(vec![("files", Value::from(vec![b"a.txt\0".to_vec(), b"../b.txt\0".to_vec()]))]);
        let uris: Vec<String> = get(&results("SaveFiles", &o, vec![dir.clone()], 0), "uris").unwrap();
        assert_eq!(uris, [glass_ui::mime::uri_of(&dir.join("a (2).txt")), glass_ui::mime::uri_of(&dir.join("b.txt"))]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
