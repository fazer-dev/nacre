//! Pointer themes in the XCursor format (what KDE, GNOME and most downloadable packs use): finding them, loading one
//! shape at a size, and installing a pack from an archive.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// The folder's name: what `XCURSOR_THEME` takes.
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    /// Installed by the user (and so removable).
    pub own: bool,
}
/// One picture of a shape, premultiplied RGBA.
#[derive(Clone, Debug)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub hot: (u32, u32),
    pub delay_ms: u32,
    pub rgba: Vec<u8>,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}
/// Where the user's own packs go.
pub fn user_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map_or_else(|| home().join(".local/share"), PathBuf::from).join("icons")
}
pub fn dirs() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("GLASS_CURSOR_DIRS") {
        return v.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    }
    vec![user_dir(), home().join(".icons"), "/usr/local/share/icons".into(), "/usr/share/icons".into()]
}
fn ini(file: &Path, key: &str) -> Option<String> {
    std::fs::read_to_string(file).ok()?.lines().find_map(|l| l.trim().strip_prefix(key)?.trim_start().strip_prefix('=')).map(|v| v.trim().to_string())
}
/// Every theme with a `cursors` folder, by name; the first of two with one folder name wins.
pub fn themes() -> Vec<Theme> {
    let mut out: Vec<Theme> = vec![];
    for d in dirs() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = e.path();
            let id = e.file_name().to_string_lossy().into_owned();
            if path.join("cursors").is_dir() && id != "default" && !out.iter().any(|t| t.id == id) {
                let name = ini(&path.join("index.theme"), "Name").filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone());
                out.push(Theme { own: path.starts_with(user_dir()) || path.starts_with(home().join(".icons")), id, name, path });
            }
        }
    }
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}
/// Other names packs give the same shape (the CSS names come first).
fn aliases(shape: &str) -> &'static [&'static str] {
    match shape {
        "default" => &["left_ptr", "arrow", "top_left_arrow"],
        "pointer" => &["hand2", "hand1", "pointing_hand", "openhand"],
        "text" => &["xterm", "ibeam"],
        "wait" => &["watch"],
        "progress" => &["left_ptr_watch", "half-busy"],
        "grab" => &["openhand", "hand1"],
        "grabbing" => &["closedhand", "dnd-move", "fleur"],
        "move" => &["fleur", "all-scroll", "size_all"],
        "not-allowed" => &["crossed_circle", "forbidden"],
        "crosshair" => &["cross", "tcross"],
        "help" => &["question_arrow", "whats_this"],
        "ew-resize" | "col-resize" | "e-resize" | "w-resize" => &["sb_h_double_arrow", "size_hor", "h_double_arrow"],
        "ns-resize" | "row-resize" | "n-resize" | "s-resize" => &["sb_v_double_arrow", "size_ver", "v_double_arrow"],
        "nwse-resize" | "nw-resize" | "se-resize" => &["size_fdiag", "bd_double_arrow", "bottom_right_corner"],
        "nesw-resize" | "ne-resize" | "sw-resize" => &["size_bdiag", "fd_double_arrow", "bottom_left_corner"],
        _ => &[],
    }
}
fn shape_file(theme: &Path, shape: &str, depth: u8) -> Option<PathBuf> {
    for name in std::iter::once(shape).chain(aliases(shape).iter().copied()) {
        let f = theme.join("cursors").join(name);
        if f.is_file() {
            return Some(f);
        }
    }
    // a theme may borrow shapes from another
    let parent = ini(&theme.join("index.theme"), "Inherits")?;
    let parent = parent.split([',', ';']).next()?.trim().to_string();
    let all = themes();
    let next = all.iter().find(|t| t.id == parent)?;
    (depth < 4 && next.path != theme).then(|| shape_file(&next.path, shape, depth + 1)).flatten()
}
/// The frames of a shape in theme `id` at the size nearest `size` pixels. A shape the theme lacks gives its arrow.
pub fn load(id: &str, shape: &str, size: u32) -> Option<Vec<Frame>> {
    let theme = themes().into_iter().find(|t| t.id == id)?;
    let file = shape_file(&theme.path, shape, 0).or_else(|| shape_file(&theme.path, "default", 0))?;
    if std::fs::metadata(&file).ok()?.len() > 32 << 20 {
        return None;
    }
    let images = xcursor::parser::parse_xcursor(&std::fs::read(file).ok()?)?;
    let best = images.iter().min_by_key(|i| i.size.abs_diff(size))?.size;
    let frames: Vec<Frame> = images.into_iter().filter(|i| i.size == best && i.width > 0 && i.height > 0 && i.width <= 256 && i.height <= 256).map(|i| Frame { w: i.width, h: i.height, hot: (i.xhot.min(i.width - 1), i.yhot.min(i.height - 1)), delay_ms: i.delay, rgba: i.pixels_rgba }).collect();
    (!frames.is_empty()).then_some(frames)
}

/// Install the theme(s) inside a pack (.tar.gz, .tar.xz, .zip…, as the KDE store offers them). Returns their names.
pub fn install(archive: &Path) -> Result<Vec<String>, String> {
    if !archive.is_file() {
        return Err("That file is not there".into());
    }
    let into = user_dir();
    let work = into.join(format!(".nacre-cursor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let done = (|| {
        // bsdtar refuses absolute and parent-folder paths
        let ok = std::process::Command::new("bsdtar").arg("-xf").arg(archive).arg("-C").arg(&work).args(["--no-same-owner", "--no-same-permissions"]).stdin(std::process::Stdio::null()).output().map_err(|e| format!("bsdtar: {e}"))?;
        if !ok.status.success() {
            return Err("That archive could not be opened".to_string());
        }
        let mut found = vec![];
        find_themes(&work, 0, &mut found);
        if found.is_empty() {
            return Err("No cursor theme (a folder with \"cursors\" in it) is in that file. Plasma-only SVG cursors are not supported".into());
        }
        let mut names = vec![];
        for dir in found {
            let name = if dir == work { archive.file_name().and_then(|n| n.to_str()).and_then(|n| n.split('.').next()).unwrap_or("cursors").to_string() } else { dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() };
            if name.is_empty() || name.starts_with('.') || name == "default" || !inside(&dir.join("cursors"), &dir) {
                return Err("That pack is not laid out safely".into());
            }
            let to = into.join(&name);
            if to.exists() {
                std::fs::remove_dir_all(&to).map_err(|e| e.to_string())?;
            }
            std::fs::rename(&dir, &to).map_err(|e| e.to_string())?;
            names.push(name);
        }
        Ok(names)
    })();
    let _ = std::fs::remove_dir_all(&work);
    done
}
fn find_themes(d: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    if d.join("cursors").is_dir() && !d.join("cursors").is_symlink() {
        out.push(d.to_path_buf());
    } else if depth < 3 {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                find_themes(&e.path(), depth + 1, out);
            }
        }
    }
}
/// Packs link shapes to each other; no link may lead out of the theme.
fn inside(cursors: &Path, theme: &Path) -> bool {
    let Ok(root) = theme.canonicalize() else { return false };
    std::fs::read_dir(cursors).into_iter().flatten().flatten().all(|e| !e.path().is_symlink() || e.path().canonicalize().is_ok_and(|p| p.starts_with(&root)) || !e.path().exists())
}
pub fn remove(id: &str) -> Result<(), String> {
    let t = themes().into_iter().find(|t| t.id == id && t.own).ok_or("Only packs you installed can be removed")?;
    std::fs::remove_dir_all(t.path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A one-picture XCursor file of `size` x `size`.
    fn xcursor_file(size: u32) -> Vec<u8> {
        let mut v = b"Xcur".to_vec();
        for n in [16u32, 0x10000, 1, 0xfffd0002, size, 28, 36, 0xfffd0002, size, 1, size, size, 1, 2, 0] {
            v.extend(n.to_le_bytes());
        }
        v.extend(vec![0xffu8; (size * size * 4) as usize]);
        v
    }
    #[test]
    fn a_pack_is_installed_listed_loaded_and_removed() {
        let d = std::env::temp_dir().join(format!("nacre-cursors-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let src = d.join("src/Pointy");
        std::fs::create_dir_all(src.join("cursors")).unwrap();
        std::fs::write(src.join("index.theme"), "[Icon Theme]\nName=Pointy Pack\n").unwrap();
        std::fs::write(src.join("cursors/left_ptr"), xcursor_file(24)).unwrap();
        std::fs::write(src.join("cursors/hand2"), xcursor_file(32)).unwrap();
        let archive = d.join("pointy.tar.gz");
        assert!(std::process::Command::new("bsdtar").arg("-czf").arg(&archive).arg("-C").arg(d.join("src")).arg("Pointy").status().unwrap().success());
        // SAFETY: the only test in this crate that sets these
        unsafe {
            std::env::set_var("XDG_DATA_HOME", d.join("data"));
            std::env::set_var("GLASS_CURSOR_DIRS", d.join("data/icons"));
        }
        assert_eq!(install(&archive).unwrap(), ["Pointy"]);
        let t = themes();
        assert!(t.len() == 1 && t[0].name == "Pointy Pack" && t[0].own);
        assert_eq!(load("Pointy", "pointer", 32).unwrap()[0].w, 32, "KDE's old name for the hand is understood");
        assert_eq!(load("Pointy", "text", 24).unwrap()[0].w, 24, "a missing shape gives the arrow");
        assert!(install(&d.join("src/Pointy/index.theme")).is_err());
        remove("Pointy").unwrap();
        assert!(themes().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }
}
