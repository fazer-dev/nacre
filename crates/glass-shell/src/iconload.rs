//! Application icons from the installed icon themes (freedesktop icon-theme layout), PNG and SVG.
//! Read-only: only looks at files, never writes.
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;

/// Directories that contain icon themes, highest precedence first. `GLASS_ICON_DIRS` (colon separated) overrides (tests).
pub fn icon_dirs() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("GLASS_ICON_DIRS") {
        return v.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let data_home = std::env::var("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(&home).join(".local/share"));
    let mut v = vec![data_home.join("icons"), PathBuf::from(&home).join(".icons")];
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    v.extend(sys.split(':').filter(|s| !s.is_empty()).map(|d| PathBuf::from(d).join("icons")));
    v
}

/// Theme directories in lookup order: hicolor (the mandatory fallback theme) first, then well-known themes, then the rest.
pub fn theme_roots(dirs: &[PathBuf]) -> Vec<PathBuf> {
    const PREFERRED: [&str; 8] = ["hicolor", "Adwaita", "breeze", "Papirus", "Yaru", "Numix", "elementary", "gnome"];
    let mut found: Vec<(usize, String, PathBuf)> = vec![];
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let rank = PREFERRED.iter().position(|n| *n == name).unwrap_or(PREFERRED.len());
            found.push((rank, name, p));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, _, p)| p).collect()
}

const SIZES: [&str; 9] = ["64x64", "48x48", "128x128", "96x96", "256x256", "32x32", "scalable", "512x512", "24x24"];

/// Find the icon file for an `Icon=` value (absolute path, or a theme icon name).
pub fn find(name: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let p = Path::new(name);
    if p.is_absolute() {
        return p.is_file().then(|| p.to_path_buf());
    }
    let name = name.strip_suffix(".png").or_else(|| name.strip_suffix(".svg")).unwrap_or(name);
    for root in roots {
        for size in SIZES {
            for ext in ["png", "svg"] {
                // freedesktop layout: <theme>/<size>/apps/<name>.<ext>; KDE/Breeze layout: <theme>/apps/<size>/<name>.<ext>
                let a = root.join(size).join("apps").join(format!("{name}.{ext}"));
                if a.is_file() {
                    return Some(a);
                }
                let n = size.split('x').next().unwrap_or(size);
                let b = root.join("apps").join(n).join(format!("{name}.{ext}"));
                if b.is_file() {
                    return Some(b);
                }
            }
        }
    }
    // legacy pixmaps
    for dir in std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into()).split(':').filter(|s| !s.is_empty()) {
        for ext in ["png", "svg"] {
            let p = Path::new(dir).join("pixmaps").join(format!("{name}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Decode an icon. PNGs keep their size (the canvas scales them); SVGs are rendered at `px`.
pub fn load(path: &Path, px: u32) -> Option<Pixmap> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let data = std::fs::read(path).ok()?;
    if data.len() > 8 * 1024 * 1024 {
        return None;
    }
    match ext.as_str() {
        "png" => Pixmap::decode_png(&data).ok(),
        "svg" => render_svg(&data, px),
        _ => None,
    }
}

fn render_svg(data: &[u8], px: u32) -> Option<Pixmap> {
    let tree = resvg::usvg::Tree::from_data(data, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let scale = px as f32 / w.max(h);
    let mut pm = resvg::tiny_skia::Pixmap::new(px, px)?;
    let tx = (px as f32 - w * scale) / 2.0;
    let ty = (px as f32 - h * scale) / 2.0;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty), &mut pm.as_mut());
    // the two crates have separate Pixmap types; the pixels (premultiplied RGBA8) are identical
    tiny_skia::IntSize::from_wh(px, px).and_then(|sz| Pixmap::from_vec(pm.take(), sz))
}
