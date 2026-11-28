//! System fonts and Google Fonts: find installed families, download Google families (static TTFs through the public CSS API,
//! no key needed) into the user's font folder, and the font themes that bundle a family choice.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub name: String,
    pub regular: PathBuf,
    pub medium: Option<PathBuf>,
}

/// Where downloaded Google Fonts live (also scanned as system fonts by fontconfig when under ~/.local/share/fonts).
pub fn google_dir() -> PathBuf {
    crate::settings::data_dir().join("fonts")
}
fn dirs() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("GLASS_FONT_DIRS") {
        return v.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    }
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    vec![PathBuf::from("/usr/share/fonts"), PathBuf::from("/usr/local/share/fonts"), home.join(".local/share/fonts"), home.join(".fonts"), google_dir()]
}
fn walk(d: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    let Ok(rd) = std::fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && depth < 6 {
            walk(&p, out, depth + 1);
        } else if matches!(p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase()).as_deref(), Some("ttf") | Some("otf")) {
            out.push(p);
        }
    }
}
/// (family, weight 400/500/…, italic) from a font file's name table, read cheaply with fontdue.
fn describe(p: &Path) -> Option<(String, bool, bool)> {
    let b = std::fs::read(p).ok()?;
    let f = fontdue::Font::from_bytes(b, fontdue::FontSettings::default()).ok()?;
    let full = f.name()?.to_string();
    let stem = p.file_stem()?.to_string_lossy().to_string();
    let low = format!("{full} {stem}").to_ascii_lowercase();
    let italic = low.contains("italic") || low.contains("oblique");
    let medium = low.contains("medium");
    let heavy = ["bold", "black", "light", "thin", "semibold", "extrabold", "heavy", "condensed", "narrow"].iter().any(|w| low.contains(w));
    let mut family = full.clone();
    for w in ["Regular", "Medium", "Italic", "Bold", "Light", "Thin"] {
        if let Some(i) = family.find(&format!(" {w}")) {
            family.truncate(i);
        }
    }
    let family = family.trim().to_string();
    if family.is_empty() || italic || (heavy && !medium) {
        return None;
    }
    Some((family, medium, false))
}
/// Installed families that can be used for the interface (upright regular, with a medium if there is one). Uses fontconfig's
/// cache when it is there (fast) plus the folder Google fonts are downloaded to; GLASS_FONT_DIRS replaces both with a folder scan.
pub fn installed() -> Vec<Family> {
    let custom = std::env::var("GLASS_FONT_DIRS").is_ok();
    let mut map: std::collections::BTreeMap<String, Family> = Default::default();
    if !custom {
        if let Ok(o) = std::process::Command::new("fc-list").args(["-f", "%{family[0]}|%{style[0]}|%{file}\n"]).output() {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let mut it = line.splitn(3, '|');
                let (Some(fam), Some(style), Some(file)) = (it.next(), it.next(), it.next()) else { continue };
                let fam = fam.split(',').next().unwrap_or(fam).trim();
                let low = format!("{fam} {file}").to_ascii_lowercase();
                if fam.is_empty() || low.contains("nerd font") || low.contains("symbols") || low.contains("emoji") || low.contains("last resort") || !(file.ends_with(".ttf") || file.ends_with(".otf")) {
                    continue;
                }
                let st = style.split(',').next().unwrap_or(style).trim();
                let e = map.entry(fam.to_string()).or_insert(Family { name: fam.to_string(), regular: PathBuf::new(), medium: None });
                if st == "Regular" || st == "Book" {
                    e.regular = PathBuf::from(file);
                } else if st == "Medium" {
                    e.medium = Some(PathBuf::from(file));
                }
            }
            map.retain(|_, f| !f.regular.as_os_str().is_empty());
        }
    }
    let mut files = vec![];
    if custom || map.is_empty() {
        for d in dirs() {
            walk(&d, &mut files, 0);
        }
    } else {
        walk(&google_dir(), &mut files, 0);
    }
    files.sort();
    // added to what fontconfig listed (a downloaded family replaces a system one of the same name)
    for p in files {
        // variable fonts and icon/symbol fonts are not useful here
        let stem = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if stem.contains('[') || stem.to_ascii_lowercase().contains("symbols") || stem.to_ascii_lowercase().contains("emoji") {
            continue;
        }
        let Some((name, medium, _)) = describe(&p) else { continue };
        let e = map.entry(name.clone()).or_insert(Family { name, regular: p.clone(), medium: None });
        if medium {
            e.medium = Some(p.clone());
        } else {
            e.regular = p.clone();
        }
    }
    map.into_values().collect()
}
pub fn find(name: &str) -> Option<Family> {
    installed().into_iter().find(|f| f.name.eq_ignore_ascii_case(name))
}

/// Popular Google Fonts that read well in an interface (the catalogue is a fixed list, so it works offline; installing needs a network).
pub const GOOGLE_CATALOG: &[&str] = &[
    "Inter", "Roboto", "Open Sans", "Lato", "Montserrat", "Poppins", "Nunito", "Nunito Sans", "Source Sans 3", "Work Sans", "DM Sans", "Manrope", "Plus Jakarta Sans", "Outfit",
    "Figtree", "Rubik", "Karla", "Mulish", "Quicksand", "Raleway", "Ubuntu", "Fira Sans", "IBM Plex Sans", "Noto Sans", "PT Sans", "Cabin", "Barlow", "Lexend", "Urbanist",
    "Sora", "Albert Sans", "Be Vietnam Pro", "Red Hat Display", "Public Sans", "Space Grotesk", "Merriweather", "Lora", "Playfair Display", "Source Serif 4", "JetBrains Mono",
];

/// Font themes: a name, a one-line feel, and the Google family it uses (empty = the built-in Noto Sans).
pub const THEMES: &[(&str, &str, &str)] = &[
    ("Glass", "The default: calm and neutral", ""),
    ("Modern", "Crisp and tall, like a code editor's UI", "Inter"),
    ("Friendly", "Rounded and warm", "Nunito"),
    ("Geometric", "Round letterforms, confident headings", "Poppins"),
    ("Humanist", "Open and easy to read at small sizes", "Open Sans"),
    ("Technical", "Wide and precise", "IBM Plex Sans"),
    ("Editorial", "A serif for a magazine feel", "Source Serif 4"),
];

fn safe(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-').collect::<String>().replace(' ', "")
}
/// Pull `(weight, url)` pairs out of the css2 answer.
pub fn parse_css(css: &str) -> Vec<(u32, String)> {
    let mut out = vec![];
    for block in css.split("@font-face").skip(1) {
        let w = block.split("font-weight:").nth(1).and_then(|s| s.trim_start().split(|c: char| !c.is_ascii_digit()).next()).and_then(|s| s.parse().ok());
        let url = block.split("url(").nth(1).and_then(|s| s.split(')').next());
        if let (Some(w), Some(u)) = (w, url) {
            if u.starts_with("https://fonts.gstatic.com/") && (u.ends_with(".ttf") || u.ends_with(".otf")) {
                out.push((w, u.to_string()));
            }
        }
    }
    out
}
fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let o = std::process::Command::new("curl").args(["-fsSL", "--max-time", "60", "-A", "curl/8.0"]).args(args).output().map_err(|e| format!("curl is not available: {e}"))?;
    if o.status.success() { Ok(o.stdout) } else { Err("Could not reach Google Fonts. Check your network.".into()) }
}
/// Download the regular (and medium) weights of a Google family. Blocking; run it on a thread.
pub fn install_google(family: &str) -> Result<Family, String> {
    if !GOOGLE_CATALOG.iter().any(|f| f.eq_ignore_ascii_case(family)) {
        return Err("Unknown family".into());
    }
    let q = family.replace(' ', "+");
    let css = curl(&[&format!("https://fonts.googleapis.com/css2?family={q}:wght@400;500")])?;
    let css = String::from_utf8_lossy(&css).to_string();
    let faces = parse_css(&css);
    let dir = google_dir().join(safe(family));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut got = 0;
    for (w, url) in faces {
        let name = if w == 500 { "Medium" } else if w == 400 { "Regular" } else { continue };
        let bytes = curl(&[&url])?;
        if fontdue::Font::from_bytes(bytes.clone(), fontdue::FontSettings::default()).is_err() {
            return Err("The download was not a usable font".into());
        }
        std::fs::write(dir.join(format!("{}-{name}.ttf", safe(family))), bytes).map_err(|e| e.to_string())?;
        got += 1;
    }
    if got == 0 {
        return Err("Google did not offer that family".into());
    }
    find(family).ok_or_else(|| "Installed, but the font could not be read".into())
}
pub fn google_installed(family: &str) -> bool {
    find(family).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn css_parsing_and_scanning() {
        let css = "@font-face {\n font-family: 'X';\n font-weight: 400;\n src: url(https://fonts.gstatic.com/s/x/a.ttf) format('truetype');\n}\n@font-face {\n font-weight: 500;\n src: url(https://fonts.gstatic.com/s/x/b.ttf) format('truetype');\n}\n@font-face {\n font-weight: 500;\n src: url(https://evil.example/c.ttf);\n}";
        let v = parse_css(css);
        assert_eq!(v, vec![(400, "https://fonts.gstatic.com/s/x/a.ttf".to_string()), (500, "https://fonts.gstatic.com/s/x/b.ttf".to_string())]);
        assert!(safe("Source Sans 3") == "SourceSans3");
    }
}

#[cfg(test)]
mod net_tests {
    /// Downloads a real family (needs a network); run with `cargo test -p glass-ui -- --ignored google_download`.
    #[test]
    #[ignore]
    fn google_download() {
        let d = std::env::temp_dir().join(format!("glass-gf-{}", std::process::id()));
        unsafe {
            std::env::set_var("GLASS_DATA_DIR", &d);
            std::env::set_var("GLASS_FONT_DIRS", d.join("fonts").display().to_string());
        }
        let f = super::install_google("Inter").expect("download");
        assert!(f.regular.exists() && f.medium.as_ref().is_some_and(|m| m.exists()), "{f:?}");
        let mut cv = crate::Canvas::new(200, 60);
        let w0 = cv.text_width("Nacre fonts", 14.0, false);
        assert!(cv.set_font_family("Inter"));
        let w1 = cv.text_width("Nacre fonts", 14.0, false);
        assert!((w0 - w1).abs() > 1.0, "{w0} {w1}");
        assert!(super::install_google("Not A Real Family").is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}
