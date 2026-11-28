//! File types and default applications. Types come from the file name (a built-in table, then the shared MIME database),
//! with a look inside for files without a known ending. Defaults follow the XDG association files; your choices made in
//! Nacre are written to `glass-mimeapps.list`, so other desktops on the same computer keep theirs.
use crate::apps::DesktopApp;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Common endings (checked before the system database, so the answers are the same everywhere).
const TABLE: &[(&str, &str)] = &[
    ("png", "image/png"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("jfif", "image/jpeg"), ("gif", "image/gif"), ("webp", "image/webp"), ("bmp", "image/bmp"), ("tif", "image/tiff"), ("tiff", "image/tiff"), ("avif", "image/avif"), ("heic", "image/heic"), ("heif", "image/heif"), ("jxl", "image/jxl"), ("ico", "image/vnd.microsoft.icon"), ("tga", "image/x-tga"), ("qoi", "image/qoi"), ("ppm", "image/x-portable-pixmap"), ("pgm", "image/x-portable-graymap"), ("pbm", "image/x-portable-bitmap"), ("pnm", "image/x-portable-anymap"), ("apng", "image/apng"), ("svg", "image/svg+xml"),
    ("mp4", "video/mp4"), ("m4v", "video/mp4"), ("mkv", "video/x-matroska"), ("webm", "video/webm"), ("mov", "video/quicktime"), ("avi", "video/x-msvideo"), ("mpg", "video/mpeg"), ("mpeg", "video/mpeg"), ("flv", "video/x-flv"), ("ogv", "video/ogg"), ("3gp", "video/3gpp"), ("wmv", "video/x-ms-wmv"), ("m2ts", "video/mp2t"), ("mts", "video/mp2t"), ("vob", "video/dvd"),
    ("mp3", "audio/mpeg"), ("flac", "audio/flac"), ("ogg", "audio/ogg"), ("oga", "audio/ogg"), ("opus", "audio/opus"), ("wav", "audio/wav"), ("m4a", "audio/mp4"), ("aac", "audio/aac"), ("wma", "audio/x-ms-wma"), ("mid", "audio/midi"), ("midi", "audio/midi"),
    ("pdf", "application/pdf"), ("html", "text/html"), ("htm", "text/html"), ("xhtml", "application/xhtml+xml"), ("xml", "text/xml"),
    ("txt", "text/plain"), ("md", "text/markdown"), ("log", "text/plain"), ("csv", "text/csv"), ("ini", "text/plain"), ("conf", "text/plain"), ("cfg", "text/plain"), ("toml", "application/toml"), ("yaml", "application/yaml"), ("yml", "application/yaml"), ("json", "application/json"), ("rs", "text/rust"), ("py", "text/x-python"), ("c", "text/x-csrc"), ("h", "text/x-chdr"), ("cpp", "text/x-c++src"), ("js", "text/javascript"), ("ts", "text/x-typescript"), ("css", "text/css"), ("sh", "application/x-shellscript"), ("desktop", "application/x-desktop"),
    ("zip", "application/zip"), ("tar", "application/x-tar"), ("gz", "application/gzip"), ("tgz", "application/x-compressed-tar"), ("bz2", "application/x-bzip2"), ("xz", "application/x-xz"), ("zst", "application/zstd"), ("7z", "application/x-7z-compressed"), ("rar", "application/vnd.rar"), ("iso", "application/x-cd-image"),
    ("doc", "application/msword"), ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"), ("odt", "application/vnd.oasis.opendocument.text"), ("xls", "application/vnd.ms-excel"), ("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"), ("ods", "application/vnd.oasis.opendocument.spreadsheet"), ("ppt", "application/vnd.ms-powerpoint"), ("pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"), ("epub", "application/epub+zip"),
];

/// The system's endings (`/usr/share/mime/globs2`): ending -> (weight, type).
fn globs() -> &'static HashMap<String, (u32, String)> {
    static G: OnceLock<HashMap<String, (u32, String)>> = OnceLock::new();
    G.get_or_init(|| {
        let mut m: HashMap<String, (u32, String)> = HashMap::new();
        for l in std::fs::read_to_string("/usr/share/mime/globs2").unwrap_or_default().lines() {
            let mut it = l.split(':');
            let (Some(w), Some(mime), Some(glob)) = (it.next(), it.next(), it.next()) else { continue };
            let Some(ext) = glob.strip_prefix("*.") else { continue };
            if ext.contains(['*', '?', '[']) {
                continue;
            }
            let w = w.parse().unwrap_or(0);
            let e = m.entry(ext.to_ascii_lowercase()).or_insert((w, mime.to_string()));
            if w > e.0 {
                *e = (w, mime.to_string());
            }
        }
        m
    })
}

/// The MIME type of a file or folder.
/// The type a file name suggests, without looking at the file.
pub fn mime_of_name(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    if name == "readme" {
        return "text/markdown".into();
    }
    by_ending(&name).unwrap_or_else(|| "application/octet-stream".into())
}
fn by_ending(name: &str) -> Option<String> {
    // the longest known ending first ("tar.gz" before "gz")
    let mut rest = name;
    while let Some((_, ext)) = rest.split_once('.') {
        if ext == "tar.gz" {
            return Some("application/x-compressed-tar".into());
        }
        if let Some((_, m)) = TABLE.iter().find(|(e, _)| *e == ext) {
            return Some((*m).into());
        }
        if let Some((_, m)) = globs().get(ext) {
            return Some(m.clone());
        }
        rest = ext;
    }
    None
}
pub fn mime_of(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".into();
    }
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if let Some(m) = by_ending(&name) {
        return m;
    }
    let readme = name == "readme";
    // no known ending: text or not?
    let mut head = [0u8; 2048];
    let n = std::fs::File::open(path).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).unwrap_or(0);
    let h = &head[..n];
    if h.starts_with(b"%PDF") {
        "application/pdf".into()
    } else if h.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png".into()
    } else if h.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg".into()
    } else if h.starts_with(b"GIF8") {
        "image/gif".into()
    } else if h.starts_with(b"#!") {
        "application/x-shellscript".into()
    } else if n > 0 && !h.contains(&0) && std::str::from_utf8(h).map(|_| true).unwrap_or_else(|e| e.valid_up_to() + 4 >= n) {
        // a README with no ending is written to be read formatted
        if readme { "text/markdown".into() } else { "text/plain".into() }
    } else {
        "application/octet-stream".into()
    }
}

/// Groups of types that Settings lets you choose a default for: (id, label, the types written for the choice).
pub const CATEGORIES: [(&str, &str, &[&str]); 7] = [
    ("video", "Video", &["video/mp4", "video/x-matroska", "video/webm", "video/quicktime", "video/x-msvideo", "video/mpeg", "video/x-flv", "video/ogg", "video/3gpp", "video/x-ms-wmv", "video/mp2t", "video/dvd"]),
    ("audio", "Music and audio", &["audio/mpeg", "audio/flac", "audio/ogg", "audio/opus", "audio/wav", "audio/x-wav", "audio/mp4", "audio/aac", "audio/x-ms-wma", "audio/midi"]),
    ("image", "Pictures", &["image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp", "image/tiff", "image/avif", "image/heic", "image/heif", "image/jxl", "image/vnd.microsoft.icon", "image/x-tga", "image/qoi", "image/apng", "image/x-portable-pixmap"]),
    ("pdf", "PDF documents", &["application/pdf"]),
    ("markdown", "Markdown and README", &["text/markdown"]),
    ("text", "Text and code", &["text/plain", "text/csv", "application/json", "application/toml", "application/yaml", "text/rust", "text/x-python", "text/x-csrc", "text/x-chdr", "text/x-c++src", "text/javascript", "text/css", "application/x-shellscript"]),
    ("archive", "Archives", &["application/zip", "application/x-tar", "application/x-compressed-tar", "application/gzip", "application/x-bzip2", "application/x-xz", "application/zstd", "application/x-7z-compressed", "application/vnd.rar"]),
];

/// Types a web browser shows itself.
fn browser_type(mime: &str) -> bool {
    matches!(mime, "application/pdf" | "text/html" | "application/xhtml+xml" | "image/svg+xml" | "text/xml" | "application/xml")
}
fn is_picture(mime: &str) -> bool {
    mime.starts_with("image/") && mime != "image/svg+xml"
}
/// Can this application open the type (it says so, or it is the kind of program that does)?
pub fn handles(app: &DesktopApp, mime: &str) -> bool {
    app.mime.iter().any(|m| m == mime)
        || (app.browser && (browser_type(mime) || is_picture(mime) || mime.starts_with("text/")))
        || (textual(mime) && app.mime.iter().any(|m| m == "text/plain"))
}
/// Types that are text underneath, so a text editor can open them.
fn textual(mime: &str) -> bool {
    mime.starts_with("text/") || matches!(mime, "application/x-shellscript" | "application/json" | "application/toml" | "application/yaml" | "application/x-yaml" | "application/xml")
}

/// What Nacre prefers when you have not chosen.
fn glass_preference(mime: &str, browser: &str) -> Vec<String> {
    let v: &[&str] = if mime.starts_with("video/") || mime.starts_with("audio/") {
        &["vlc.desktop", "org.videolan.VLC.desktop"]
    } else if is_picture(mime) {
        &["glass-viewer.desktop"]
    } else if browser_type(mime) {
        return if browser.is_empty() { vec![] } else { vec![browser.to_string()] };
    } else if mime == "inode/directory" {
        &["glass-files.desktop"]
    } else if mime == "text/markdown" {
        &["glass-reader.desktop", "glass-editor.desktop"]
    } else if textual(mime) {
        &["glass-editor.desktop"]
    } else {
        &[]
    };
    v.iter().map(|s| s.to_string()).collect()
}

#[derive(Default, Debug, Clone)]
pub struct Associations {
    /// Chosen in Glass (`glass-mimeapps.list`).
    mine: HashMap<String, Vec<String>>,
    /// From the other association files, most important first.
    others: HashMap<String, Vec<String>>,
}

fn config_home() -> PathBuf {
    std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"))
}
/// Where choices made in Nacre are written.
pub fn glass_list() -> PathBuf {
    config_home().join("glass-mimeapps.list")
}
fn parse_defaults(text: &str, into: &mut HashMap<String, Vec<String>>) {
    let mut on = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            on = l == "[Default Applications]";
        } else if on {
            if let Some((m, v)) = l.split_once('=') {
                let list = into.entry(m.trim().to_string()).or_default();
                list.extend(v.split(';').filter(|s| !s.is_empty()).map(|s| s.trim().to_string()));
            }
        }
    }
}

impl Associations {
    pub fn load() -> Associations {
        let mut a = Associations::default();
        if let Ok(t) = std::fs::read_to_string(glass_list()) {
            parse_defaults(&t, &mut a.mine);
        }
        let mut files = vec![config_home().join("mimeapps.list")];
        for d in std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".into()).split(':').filter(|s| !s.is_empty()) {
            files.push(PathBuf::from(d).join("glass-mimeapps.list"));
            files.push(PathBuf::from(d).join("mimeapps.list"));
        }
        let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
        for d in data.split(':').filter(|s| !s.is_empty()) {
            files.push(PathBuf::from(d).join("applications/mimeapps.list"));
        }
        for f in files {
            if let Ok(t) = std::fs::read_to_string(f) {
                parse_defaults(&t, &mut a.others);
            }
        }
        a
    }
    /// What was chosen for this type in Glass.
    pub fn chosen(&self, mime: &str) -> Option<&str> {
        self.mine.get(mime).and_then(|l| l.first()).map(String::as_str)
    }
    /// The application that opens this type: your choice, Glass's preference, the system's, else any that can.
    pub fn default_for<'a>(&self, mime: &str, apps: &'a [DesktopApp], browser: &str) -> Option<&'a DesktopApp> {
        let by_id = |id: &String| apps.iter().find(|a| &a.id == id);
        self.mine.get(mime).and_then(|l| l.iter().find_map(by_id))
            .or_else(|| glass_preference(mime, browser).iter().find_map(by_id))
            .or_else(|| self.others.get(mime).and_then(|l| l.iter().find_map(by_id)))
            .or_else(|| apps.iter().find(|a| a.mime.iter().any(|m| m == mime)))
            .or_else(|| apps.iter().find(|a| !a.browser && handles(a, mime)))
            // nothing else: the web browser (your chosen one first) can still show it
            .or_else(|| apps.iter().find(|a| a.id == browser && handles(a, mime)))
            .or_else(|| apps.iter().find(|a| handles(a, mime)))
    }
    /// Every application that can open the type, the default first.
    pub fn candidates<'a>(&self, mime: &str, apps: &'a [DesktopApp], browser: &str) -> Vec<&'a DesktopApp> {
        let mut out: Vec<&DesktopApp> = apps.iter().filter(|a| handles(a, mime)).collect();
        if let Some(d) = self.default_for(mime, apps, browser) {
            out.retain(|a| a.id != d.id);
            out.insert(0, d);
        }
        out
    }
}

/// Make `app` open these types from now on (in Glass).
pub fn set_default(mimes: &[&str], app: &str) -> std::io::Result<()> {
    if app.contains(['\n', ';', '=']) || mimes.iter().any(|m| m.contains(['\n', '=', '['])) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not an application id"));
    }
    let path = glass_list();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    // keep everything else in the file as it was
    let mut before: Vec<String> = vec![];
    let mut defaults: Vec<(String, String)> = vec![];
    let mut after: Vec<String> = vec![];
    let (mut on, mut seen) = (false, false);
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            on = t == "[Default Applications]";
            if on {
                seen = true;
                continue;
            }
        }
        match (on, t.split_once('=')) {
            (true, Some((m, v))) => defaults.push((m.trim().to_string(), v.trim().to_string())),
            (true, None) => {}
            _ if seen => after.push(l.to_string()),
            _ => before.push(l.to_string()),
        }
    }
    for m in mimes {
        let value = format!("{app};");
        match defaults.iter_mut().find(|(k, _)| k == m) {
            Some(e) => e.1 = value,
            None => defaults.push((m.to_string(), value)),
        }
    }
    let mut out = before;
    out.push("[Default Applications]".into());
    out.extend(defaults.into_iter().map(|(k, v)| format!("{k}={v}")));
    out.extend(after);
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let tmp = path.with_extension("glass-tmp");
    std::fs::write(&tmp, out.join("\n") + "\n")?;
    std::fs::rename(tmp, path)
}

/// The id of the web browser links and web documents go to: the chosen one, else the first installed.
pub fn browser_id(chosen: &str, apps: &[DesktopApp]) -> String {
    apps.iter().find(|a| a.browser && a.id == chosen).or_else(|| apps.iter().find(|a| a.browser)).map(|a| a.id.clone()).unwrap_or_default()
}

/// Start a program and forget about it (it is reaped when it ends).
pub fn spawn(argv: &[String]) -> Result<(), String> {
    let (prog, args) = argv.split_first().ok_or("nothing to run")?;
    let mut child = std::process::Command::new(prog).args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map_err(|e| format!("{prog}: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Open a file with its default application. Returns the application's name.
pub fn open_file(file: &Path, apps: &[DesktopApp], chosen_browser: &str) -> Result<String, String> {
    if !file.exists() {
        return Err("The file does not exist".into());
    }
    let mime = mime_of(file);
    let browser = browser_id(chosen_browser, apps);
    let assoc = Associations::load();
    let app = assoc.default_for(&mime, apps, &browser).ok_or_else(|| format!("No application opens {mime} files"))?;
    spawn(&open_with(app, file))?;
    Ok(app.name.clone())
}

/// A `file://` address or a plain path, as a path.
pub fn path_of(arg: &str) -> PathBuf {
    let Some(rest) = arg.strip_prefix("file://") else { return PathBuf::from(arg) };
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let b = rest.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 2 < b.len()).then(|| std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        match hex {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(out))
}

/// A file's `file://` address, with everything that needs it escaped.
pub fn uri_of(p: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~!$&'()*+,;=:@".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// The command that opens `file` with `app` (console programs go through a terminal).
pub fn open_with(app: &DesktopApp, file: &Path) -> Vec<String> {
    let mut a = app.clone();
    a.argv.push(file.to_string_lossy().into_owned());
    crate::apps::launch_argv(&a)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(id: &str, mimes: &[&str], browser: bool) -> DesktopApp {
        DesktopApp { id: id.into(), name: id.into(), argv: vec![id.trim_end_matches(".desktop").into()], mime: mimes.iter().map(|s| s.to_string()).collect(), browser, ..Default::default() }
    }
    #[test]
    fn types_defaults_and_your_choices() {
        let d = std::env::temp_dir().join(format!("glass-mime-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("cfg")).unwrap();
        for (f, body, want) in [("a.MKV", "", "video/x-matroska"), ("x.tar.gz", "", "application/x-compressed-tar"), ("p.pdf", "", "application/pdf"), ("noext", "hello\nworld\n", "text/plain"), ("blob", "\0\x01\x02", "application/octet-stream"), ("script", "#!/bin/sh\n", "application/x-shellscript"), ("fake", "%PDF-1.7", "application/pdf")] {
            std::fs::write(d.join(f), body).unwrap();
            assert_eq!(mime_of(&d.join(f)), want, "{f}");
        }
        assert_eq!(mime_of(&d), "inode/directory");
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", d.join("cfg"));
            std::env::set_var("XDG_CONFIG_DIRS", d.join("none"));
            std::env::set_var("XDG_DATA_DIRS", d.join("none"));
        }
        // the system's generic list says another player and viewer
        std::fs::write(d.join("cfg/mimeapps.list"), "[Default Applications]\nvideo/mp4=mpv.desktop;\nimage/png=eog.desktop;\ntext/plain=editor.desktop;\n").unwrap();
        let apps = vec![
            app("eog.desktop", &["image/png"], false),
            app("editor.desktop", &["text/plain"], false),
            app("firefox.desktop", &["text/html"], true),
            app("glass-viewer.desktop", &["image/png", "image/gif"], false),
            app("mpv.desktop", &["video/mp4"], false),
            app("vlc.desktop", &["video/mp4", "audio/mpeg"], false),
        ];
        let a = Associations::load();
        let def = |a: &Associations, m: &str| a.default_for(m, &apps, "firefox.desktop").map(|x| x.id.clone()).unwrap_or_default();
        assert_eq!(def(&a, "video/mp4"), "vlc.desktop", "VLC plays video");
        assert_eq!(def(&a, "audio/mpeg"), "vlc.desktop");
        assert_eq!(def(&a, "image/png"), "glass-viewer.desktop", "pictures open in the viewer");
        assert_eq!(def(&a, "application/pdf"), "firefox.desktop", "PDF goes to the browser");
        assert_eq!(def(&a, "image/svg+xml"), "firefox.desktop");
        assert_eq!(def(&a, "text/plain"), "editor.desktop");
        assert_eq!(def(&a, "text/x-python"), "editor.desktop", "any text can use a plain text editor");
        // Glass's own reader and editor come before the system's generic choice
        let with_glass = [apps[1].clone(), app("glass-reader.desktop", &["text/markdown"], false), app("glass-editor.desktop", &["text/plain"], false), apps[2].clone()];
        let pick = |m: &str| a.default_for(m, &with_glass, "firefox.desktop").map(|x| x.id.as_str()).unwrap_or_default();
        assert_eq!(pick("text/markdown"), "glass-reader.desktop", "README files open formatted");
        assert_eq!(pick("text/plain"), "glass-editor.desktop");
        assert_eq!(pick("text/x-python"), "glass-editor.desktop");
        assert_eq!(pick("application/x-shellscript"), "glass-editor.desktop");
        assert_eq!(pick("text/html"), "firefox.desktop", "web pages stay with the browser");
        // with no editor installed the browser shows text
        let only = [apps[2].clone()];
        assert_eq!(a.default_for("text/plain", &only, "firefox.desktop").map(|x| x.id.as_str()), Some("firefox.desktop"));
        assert_eq!(a.candidates("video/mp4", &apps, "").iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["vlc.desktop", "mpv.desktop"]);
        // your choice wins, is written to Glass's own list, and leaves the generic one alone
        let generic = std::fs::read_to_string(d.join("cfg/mimeapps.list")).unwrap();
        set_default(&["video/mp4", "video/webm"], "mpv.desktop").unwrap();
        set_default(&["video/mp4"], "mpv.desktop").unwrap();
        let a = Associations::load();
        assert_eq!(def(&a, "video/mp4"), "mpv.desktop");
        let mine = std::fs::read_to_string(glass_list()).unwrap();
        assert_eq!(mine.matches("video/mp4=").count(), 1, "{mine}");
        assert_eq!(std::fs::read_to_string(d.join("cfg/mimeapps.list")).unwrap(), generic);
        assert!(set_default(&["video/mp4"], "evil\n[x]").is_err());
        assert_eq!(open_with(&apps[5], Path::new("/a b/c.mp4")), ["vlc", "/a b/c.mp4"]);
        assert_eq!(path_of("file:///tmp/a%20b%25.png"), Path::new("/tmp/a b%.png"));
        assert_eq!(mime_of_name("README"), "text/markdown");
        assert_eq!(mime_of_name("Guide.MD"), "text/markdown");
        std::fs::write(d.join("README"), "# hi\n").unwrap();
        assert_eq!(mime_of(&d.join("README")), "text/markdown");
        assert_eq!(path_of("/tmp/x%20.png"), Path::new("/tmp/x%20.png"));
        assert_eq!(browser_id("", &apps), "firefox.desktop");
        let _ = std::fs::remove_dir_all(d);
    }
}
