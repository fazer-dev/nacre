//! The wallpaper library: pictures and videos found in the wallpaper directories (the ones that ship with Glass, system-wide
//! ones and the user's own), grouped by folder, with thumbnails cached on disk.
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Still,
    /// A video or animated picture, decoded by ffmpeg.
    Animated,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Stable id: "group/file.ext" (what the settings remember).
    pub id: String,
    pub name: String,
    pub group: String,
    pub path: PathBuf,
    pub kind: Kind,
    /// Shipped with Glass (can't be removed from Settings).
    pub builtin: bool,
}

pub const STILL_EXT: [&str; 5] = ["jpg", "jpeg", "png", "webp", "bmp"];
pub const ANIMATED_EXT: [&str; 7] = ["mp4", "webm", "mkv", "mov", "gif", "apng", "m4v"];

/// The picture a new installation shows.
pub const DEFAULT: &str = "nacre/00-nacre.jpg";

/// A shipped picture by its id, wherever it is installed.
pub fn shipped(id: &str) -> Option<PathBuf> {
    dirs().into_iter().rev().map(|d| d.join(id)).find(|p| p.is_file())
}

/// Where wallpapers are looked for, lowest priority first.
pub fn dirs() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("GLASS_WALLPAPER_DIRS") {
        return v.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    }
    let mut v: Vec<PathBuf> = vec![PathBuf::from("/usr/share/glass-desktop/wallpapers"), PathBuf::from("/usr/local/share/glass-desktop/wallpapers")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(bin) = exe.parent() {
            v.push(bin.join("../share/glass-desktop/wallpapers"));
            // the source tree (development builds): walk up from the binary
            for a in exe.ancestors().skip(1).take(6) {
                v.push(a.join("assets/wallpapers"));
            }
        }
    }
    v.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/wallpapers"));
    v.push(user_dir());
    v
}
/// Pictures the user added.
pub fn user_dir() -> PathBuf {
    crate::settings::data_dir().join("wallpapers").join("mine")
}

/// "08-blue-sky.jpg" -> "Blue sky".
pub fn pretty(file: &str) -> String {
    let stem = Path::new(file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let stem = stem.trim_start_matches(|c: char| c.is_ascii_digit() || c == '-' || c == '_').to_string();
    let mut words = stem.replace(['-', '_'], " ");
    if let Some(f) = words.get(0..1) {
        words = f.to_uppercase() + &words[1..];
    }
    if words.is_empty() { file.to_string() } else { words }
}
pub fn kind_of(path: &Path) -> Option<Kind> {
    let e = path.extension()?.to_string_lossy().to_lowercase();
    if STILL_EXT.contains(&e.as_str()) {
        Some(Kind::Still)
    } else if ANIMATED_EXT.contains(&e.as_str()) {
        Some(Kind::Animated)
    } else {
        None
    }
}

/// The generated wallpapers (see `art`) as library entries: grouped by family, named by palette.
pub fn generated() -> Vec<Entry> {
    crate::art::catalog().into_iter().map(|(id, family, palette)| Entry { path: PathBuf::from(&id), name: format!("{family}, {palette}"), group: family.to_string(), id, kind: Kind::Still, builtin: true }).collect()
}
/// The pictures from the folders plus the generated ones (the user's own pictures stay last).
pub fn all(dirs: &[PathBuf]) -> Vec<Entry> {
    let mut v = scan(dirs);
    let at = v.iter().position(|e| e.group == "Mine").unwrap_or(v.len());
    v.splice(at..at, generated());
    v
}
fn art_id(path: &Path) -> Option<&str> {
    path.to_str().filter(|s| crate::art::exists(s))
}

/// Everything in `dirs` (later directories win when two have the same id), sorted by group then file name.
pub fn scan(dirs: &[PathBuf]) -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    let user = user_dir();
    for d in dirs {
        // your own pictures are the "mine" group however their folder is reached (the id a picture is added under)
        let group = if *d == user { "mine".to_string() } else { String::new() };
        let mut stack = vec![(d.clone(), group)];
        while let Some((dir, group)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                let fname = e.file_name().to_string_lossy().to_string();
                if fname.starts_with('.') {
                    continue;
                }
                if p.is_dir() {
                    let g = if group.is_empty() { fname.clone() } else { group.clone() };
                    stack.push((p, g));
                } else if let Some(kind) = kind_of(&p) {
                    let g = if group.is_empty() { "Pictures".to_string() } else { group.clone() };
                    let id = format!("{}/{}", g.to_lowercase(), fname);
                    let group_name = if g.to_lowercase() == "mine" { "Mine".to_string() } else { pretty_group(&g) };
                    let entry = Entry { id: id.clone(), name: pretty(&fname), group: group_name, path: p.clone(), kind, builtin: !p.starts_with(&user) };
                    match out.iter_mut().find(|x| x.id == id) {
                        Some(x) => *x = entry,
                        None => out.push(entry),
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| group_rank(&a.group).cmp(&group_rank(&b.group)).then(a.path.file_name().cmp(&b.path.file_name())));
    out
}
fn pretty_group(g: &str) -> String {
    let g = g.trim_start_matches(|c: char| c.is_ascii_digit() || c == '-' || c == '_');
    let mut s = g.replace(['-', '_'], " ");
    if let Some(f) = s.get(0..1) {
        s = f.to_uppercase() + &s[1..];
    }
    s
}
fn group_rank(g: &str) -> (u8, String) {
    let rank = match g {
        "Nacre" => 0,
        "Mine" => 9,
        _ => 1,
    };
    (rank, g.to_string())
}
pub fn groups(entries: &[Entry]) -> Vec<String> {
    let mut g: Vec<String> = vec![];
    for e in entries {
        if !g.contains(&e.group) {
            g.push(e.group.clone());
        }
    }
    g
}

/// Decode a picture. JPEG and PNG are read directly (JPEG can be decoded at a reduced size: `max_side` is a hint for
/// how many pixels are wanted on the long side, 0 = full); anything else goes through ffmpeg (also the first frame of a video).
pub fn load(path: &Path, max_side: u32) -> Option<Pixmap> {
    if let Some(id) = art_id(path) {
        let w = if max_side == 0 { 3840 } else { max_side.min(3840) };
        return crate::art::render(id, w, (w * 9 / 16).max(1));
    }
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    let data = std::fs::read(path).ok()?;
    if data.len() > 256 * 1024 * 1024 {
        return None;
    }
    match ext.as_str() {
        "jpg" | "jpeg" => {
            let mut d = jpeg_decoder::Decoder::new(&data[..]);
            d.read_info().ok()?;
            if max_side > 0 {
                if let Some(i) = d.info() {
                    let want = (max_side as u16).max(8);
                    let _ = d.scale(want, want * i.height.div_ceil(i.width.max(1)).max(1));
                }
            }
            let px = d.decode().ok()?;
            let info = d.info()?;
            let mut pm = Pixmap::new(info.width as u32, info.height as u32)?;
            let out = pm.data_mut();
            match info.pixel_format {
                jpeg_decoder::PixelFormat::RGB24 => out.chunks_exact_mut(4).zip(px.chunks_exact(3)).for_each(|(o, p)| o.copy_from_slice(&[p[0], p[1], p[2], 255])),
                jpeg_decoder::PixelFormat::L8 => out.chunks_exact_mut(4).zip(px.iter()).for_each(|(o, p)| o.copy_from_slice(&[*p, *p, *p, 255])),
                _ => return via_ffmpeg(path),
            }
            Some(pm)
        }
        "png" => Pixmap::decode_png(&data).ok().or_else(|| via_ffmpeg(path)),
        _ => via_ffmpeg(path),
    }
}
/// The first frame as a PNG through ffmpeg.
pub fn via_ffmpeg(path: &Path) -> Option<Pixmap> {
    let out = std::process::Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(path).args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
    if out.stdout.is_empty() {
        return None;
    }
    Pixmap::decode_png(&out.stdout).ok()
}

/// A cover-fitted thumbnail (`tw` x `th`), cached on disk so a big library opens fast.
pub fn thumbnail(path: &Path, tw: u32, th: u32) -> Option<Pixmap> {
    // generated ones are quicker to draw than to read back
    if let Some(id) = art_id(path) {
        return crate::art::render(id, tw, th);
    }
    let cache = crate::settings::cache_dir().join("wallpaper-thumbs");
    let meta = std::fs::metadata(path).ok()?;
    let stamp = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let mut h: u64 = 1469598103934665603;
    for b in format!("v2|{}|{}|{}|{tw}x{th}", path.display(), meta.len(), stamp).bytes() {
        h = (h ^ b as u64).wrapping_mul(1099511628211);
    }
    let file = cache.join(format!("{h:016x}.png"));
    if let Ok(d) = std::fs::read(&file) {
        if let Ok(pm) = Pixmap::decode_png(&d) {
            return Some(pm);
        }
    }
    let src = load(path, tw.max(th) * 2)?;
    let pm = crate::wallpaper::render_crop(&src, tw, th, crate::wallpaper::auto_crop(&src, tw as f32 / th as f32));
    let _ = std::fs::create_dir_all(&cache);
    if let Ok(png) = pm.encode_png() {
        let _ = std::fs::write(&file, png);
    }
    Some(pm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_become_titles() {
        assert_eq!(pretty("08-blue-sky.jpg"), "Blue sky");
        assert_eq!(pretty("a13-silk-ribbons-violet.png"), "A13 silk ribbons violet");
        assert_eq!(pretty("sunset.mp4"), "Sunset");
        assert_eq!(pretty("2024.jpg"), "2024.jpg", "a name that is only digits is kept whole");
        assert_eq!(kind_of(Path::new("x.MP4")), Some(Kind::Animated));
        assert_eq!(kind_of(Path::new("x.jpg")), Some(Kind::Still));
        assert_eq!(kind_of(Path::new("notes.txt")), None);
    }
    #[test]
    fn the_library_is_grouped_by_folder_and_later_directories_win() {
        let base = std::env::temp_dir().join(format!("glass-lib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (a, b) = (base.join("a"), base.join("b"));
        for (d, f) in [(&a, "colors/01-red.jpg"), (&a, "minimal-gradients/02-peach.png"), (&a, "colors/clip.mp4"), (&b, "colors/01-red.jpg"), (&b, "notes.txt"), (&b, "colors/.hidden.jpg")] {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"x").unwrap();
        }
        let lib = scan(&[a.clone(), b.clone()]);
        let ids: Vec<&str> = lib.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["colors/01-red.jpg", "colors/clip.mp4", "minimal-gradients/02-peach.png"], "{ids:?}");
        assert!(lib[0].path.starts_with(&b), "the later directory overrides the same id");
        assert_eq!(lib[1].kind, Kind::Animated);
        assert_eq!(lib[2].group, "Minimal gradients");
        assert_eq!(groups(&lib), ["Colors", "Minimal gradients"]);
        let _ = std::fs::remove_dir_all(base);
    }
}
