//! Files on the clipboard, in the forms other applications understand: `text/uri-list`, GNOME's
//! `x-special/gnome-copied-files` (which says copy or cut), KDE's cut marker, and plain paths as text.
use std::io::Read;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Files {
    pub paths: Vec<PathBuf>,
    /// Cut (move on paste) rather than copy.
    pub cut: bool,
}

pub trait Clipboard {
    fn set(&mut self, files: &Files) -> Result<(), String>;
    /// Plain text (a copied path).
    fn set_text(&mut self, text: &str) -> Result<(), String>;
    fn get(&mut self) -> Option<Files>;
    /// Plain text on the clipboard.
    fn text(&mut self) -> Option<String>;
    /// Is there something to paste? (cheap enough to ask often)
    fn has_files(&mut self) -> bool;
}

pub fn uri(p: &std::path::Path) -> String {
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
pub fn uri_list(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| format!("{}\r\n", uri(p))).collect()
}
/// Local files named by a URI list (comments and other schemes are ignored).
pub fn parse_uris(text: &str) -> Vec<PathBuf> {
    text.lines().map(str::trim).filter(|l| l.starts_with("file://")).map(glass_ui::mime::path_of).filter(|p| p.is_absolute()).collect()
}
/// The GNOME form: "copy" or "cut", then one URI per line.
pub fn parse_gnome(text: &str) -> Option<Files> {
    let mut lines = text.lines();
    let cut = match lines.next()?.trim() {
        "cut" => true,
        "copy" => false,
        _ => return None,
    };
    let paths = parse_uris(&lines.collect::<Vec<_>>().join("\n"));
    (!paths.is_empty()).then_some(Files { paths, cut })
}

/// The session's clipboard (through the compositor's data-control protocol). It lasts while Files runs.
pub struct System;

const GNOME: &str = "x-special/gnome-copied-files";
const URIS: &str = "text/uri-list";
const KDE_CUT: &str = "application/x-kde-cutselection";

impl Clipboard for System {
    fn set(&mut self, f: &Files) -> Result<(), String> {
        use wl_clipboard_rs::copy::{MimeSource, MimeType, Options, Source};
        let gnome = format!("{}\n{}", if f.cut { "cut" } else { "copy" }, f.paths.iter().map(|p| uri(p)).collect::<Vec<_>>().join("\n"));
        let text = f.paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
        let one = |mime: &str, data: String| MimeSource { source: Source::Bytes(data.into_bytes().into_boxed_slice()), mime_type: MimeType::Specific(mime.into()) };
        let mut sources = vec![one(GNOME, gnome), one(URIS, uri_list(&f.paths)), MimeSource { source: Source::Bytes(text.into_bytes().into_boxed_slice()), mime_type: MimeType::Text }];
        if f.cut {
            sources.push(one(KDE_CUT, "1".into()));
        }
        Options::new().copy_multi(sources).map_err(|e| format!("Clipboard: {e}"))
    }
    fn set_text(&mut self, text: &str) -> Result<(), String> {
        use wl_clipboard_rs::copy::{MimeType, Options, Source};
        Options::new().copy(Source::Bytes(text.as_bytes().into()), MimeType::Text).map_err(|e| format!("Clipboard: {e}"))
    }
    fn text(&mut self) -> Option<String> {
        use wl_clipboard_rs::paste::{get_contents, ClipboardType, MimeType, Seat};
        let (pipe, _) = get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Text).ok()?;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut s = String::new();
            let ok = pipe.take(64 << 10).read_to_string(&mut s).is_ok();
            let _ = tx.send(ok.then_some(s));
        });
        rx.recv_timeout(std::time::Duration::from_millis(700)).ok().flatten()
    }
    fn get(&mut self) -> Option<Files> {
        use wl_clipboard_rs::paste::{get_contents, get_mime_types, ClipboardType, MimeType, Seat};
        let types = get_mime_types(ClipboardType::Regular, Seat::Unspecified).ok()?;
        let read = |mime: &str| -> Option<String> {
            let (pipe, _) = get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Specific(mime)).ok()?;
            // bounded in size and time: a stuck or enormous offer must not hang the window
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut s = String::new();
                let ok = pipe.take(4 << 20).read_to_string(&mut s).is_ok();
                let _ = tx.send(ok.then_some(s));
            });
            rx.recv_timeout(std::time::Duration::from_millis(700)).ok().flatten()
        };
        if types.contains(GNOME) {
            if let Some(f) = read(GNOME).and_then(|t| parse_gnome(&t)) {
                return Some(f);
            }
        }
        if types.contains(URIS) {
            let paths = parse_uris(&read(URIS)?);
            let cut = types.contains(KDE_CUT) && read(KDE_CUT).is_some_and(|v| v.trim() == "1");
            return (!paths.is_empty()).then_some(Files { paths, cut });
        }
        None
    }
    fn has_files(&mut self) -> bool {
        use wl_clipboard_rs::paste::{get_mime_types, ClipboardType, Seat};
        get_mime_types(ClipboardType::Regular, Seat::Unspecified).is_ok_and(|t| t.contains(GNOME) || t.contains(URIS))
    }
}

/// A clipboard of its own (tests, and when there is no Wayland clipboard).
#[derive(Default)]
pub struct Local(pub Option<Files>, pub String);
impl Clipboard for Local {
    fn set(&mut self, f: &Files) -> Result<(), String> {
        self.0 = Some(f.clone());
        Ok(())
    }
    fn set_text(&mut self, text: &str) -> Result<(), String> {
        self.1 = text.to_string();
        self.0 = None;
        Ok(())
    }
    fn text(&mut self) -> Option<String> {
        (!self.1.is_empty()).then(|| self.1.clone())
    }
    fn get(&mut self) -> Option<Files> {
        self.0.clone()
    }
    fn has_files(&mut self) -> bool {
        self.0.is_some()
    }
}
