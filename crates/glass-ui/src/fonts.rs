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
    // downloaded families say their own name (some names contain words like "Condensed" that mean a weight elsewhere)
    let fetched = downloaded();
    files.retain(|p| !fetched.iter().any(|f| p.parent() == f.regular.parent()));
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
    for f in fetched {
        map.insert(f.name.clone(), f);
    }
    map.into_values().collect()
}
/// The families this program downloaded: each in a folder holding its name in `family.txt`.
fn downloaded() -> Vec<Family> {
    let Ok(rd) = std::fs::read_dir(google_dir()) else { return vec![] };
    rd.flatten().filter_map(|e| {
        let dir = e.path();
        let name = std::fs::read_to_string(dir.join("family.txt")).ok()?.trim().to_string();
        let file = |w: &str| Some(dir.join(format!("{}-{w}.ttf", safe(&name)))).filter(|p| p.is_file());
        Some(Family { regular: file("Regular")?, medium: file("Medium"), name })
    }).collect()
}
pub fn find(name: &str) -> Option<Family> {
    installed().into_iter().find(|f| f.name.eq_ignore_ascii_case(name))
}

/// One family of the Google Fonts catalogue.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub name: String,
    /// s sans serif, r serif, d display, h handwriting, m monospace
    pub kind: char,
    /// Upright weights offered (empty: italic only).
    pub weights: Vec<u16>,
    /// Has Latin letters (those without show them in the built-in font).
    pub latin: bool,
}
pub const KINDS: [(char, &str); 5] = [('s', "Sans serif"), ('r', "Serif"), ('d', "Display"), ('h', "Handwriting"), ('m', "Monospace")];

/// The list as it was when this version was made, most popular first, so that it works without a network.
const BUNDLED: &str = include_str!("../assets/google-fonts.txt");
const METADATA: &str = "https://fonts.google.com/metadata/fonts";

/// May this be a family name? Google's are letters, digits, spaces and hyphens.
pub fn plausible(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && n.len() <= 80 && n == name && !n.starts_with('-') && n.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-')
}
fn parse_list(text: &str) -> Vec<Listed> {
    text.lines().filter_map(|l| {
        let mut p = l.split('|');
        let (name, kind, weights, latin) = (p.next()?, p.next()?.chars().next()?, p.next()?, p.next()?);
        plausible(name).then(|| Listed { name: name.to_string(), kind, weights: weights.split(',').filter_map(|w| w.parse().ok()).collect(), latin: latin == "1" })
    }).collect()
}
fn refreshed_file() -> PathBuf {
    crate::settings::cache_dir().join("google-fonts.txt")
}
/// Every Google family: the newer of the list fetched by `refresh_catalog` and the bundled one.
pub fn catalog() -> std::sync::Arc<Vec<Listed>> {
    static CACHE: std::sync::Mutex<Option<(PathBuf, Option<std::time::SystemTime>, std::sync::Arc<Vec<Listed>>)>> = std::sync::Mutex::new(None);
    let file = refreshed_file();
    let stamp = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((f, s, list)) = cache.as_ref() {
        if *f == file && *s == stamp {
            return list.clone();
        }
    }
    let bundled = parse_list(BUNDLED);
    let newer = std::fs::read_to_string(&file).map(|t| parse_list(&t)).unwrap_or_default();
    // a damaged or cut-off download never shrinks the list
    let list = std::sync::Arc::new(if newer.len() >= bundled.len() * 9 / 10 { newer } else { bundled });
    *cache = Some((file, stamp, list.clone()));
    list
}
/// Turn Google's catalogue into the list's own lines, most popular first.
pub fn list_from_metadata(json: &[u8]) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|_| "Google's list could not be read".to_string())?;
    let mut families: Vec<&serde_json::Value> = v["familyMetadataList"].as_array().ok_or("Google's list could not be read")?.iter().collect();
    families.sort_by_key(|f| f["popularity"].as_u64().unwrap_or(u64::MAX));
    let mut out = String::new();
    for f in families {
        let Some(name) = f["family"].as_str().filter(|n| plausible(n)) else { continue };
        let kind = match f["category"].as_str().unwrap_or("") {
            "Sans Serif" => 's',
            "Serif" => 'r',
            "Handwriting" => 'h',
            "Monospace" => 'm',
            _ => 'd',
        };
        let mut weights: Vec<u16> = f["fonts"].as_object().into_iter().flat_map(|o| o.keys()).filter_map(|w| w.parse().ok()).collect();
        weights.sort();
        let weights: Vec<String> = weights.iter().map(u16::to_string).collect();
        let latin = f["subsets"].as_array().is_some_and(|a| a.iter().any(|s| s == "latin"));
        out.push_str(&format!("{name}|{kind}|{}|{}\n", weights.join(","), u8::from(latin)));
    }
    if out.is_empty() { Err("Google's list was empty".into()) } else { Ok(out) }
}
/// Fetch today's list (blocking; run it on a thread). Returns how many families it has.
pub fn refresh_catalog() -> Result<usize, String> {
    let text = list_from_metadata(&curl(&[METADATA])?)?;
    let n = text.lines().count();
    let file = refreshed_file();
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(file, text).map_err(|e| e.to_string())?;
    Ok(n)
}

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
    // tests stand in for the network with their own program
    let program = std::env::var("GLASS_CURL").unwrap_or_else(|_| "curl".into());
    let o = std::process::Command::new(program).args(["-fsSL", "--max-time", "60", "-A", "curl/8.0"]).args(args).output().map_err(|e| format!("curl is not available: {e}"))?;
    match o.status.code() {
        Some(0) => Ok(o.stdout),
        // 22: the server answered with an error
        Some(22) => Err("Google has no family of that name".into()),
        _ => Err("Could not reach Google Fonts. Check your network.".into()),
    }
}
/// What to ask for: the weights nearest regular and medium, from what the family offers.
fn wanted(weights: &[u16]) -> (u16, Option<u16>) {
    let regular = weights.iter().copied().min_by_key(|w| (w.abs_diff(400), *w)).unwrap_or(400);
    let medium = [500, 600, 700, 800, 900].into_iter().find(|w| *w > regular && weights.contains(w));
    (regular, medium)
}
/// The css2 requests to try for a family, best first.
pub fn requests(name: &str, listed: Option<&Listed>) -> Vec<String> {
    let q = name.replace(' ', "+");
    match listed {
        Some(l) if l.weights.is_empty() => vec![format!("{q}:ital@1")],
        Some(l) => {
            let (r, m) = wanted(&l.weights);
            let both = m.map(|m| format!("{q}:wght@{r};{m}"));
            both.into_iter().chain([format!("{q}:wght@{r}"), q.clone()]).collect()
        }
        // not in the list (a very new family): guess, then take whatever it calls usual
        None => vec![format!("{q}:wght@400;500"), q.clone(), format!("{q}:ital@1")],
    }
}
/// Download any Google family by name: its regular weight, and a medium one if it has it. Blocking; run it on a thread.
pub fn install_google(family: &str) -> Result<Family, String> {
    let family = family.trim();
    if !plausible(family) {
        return Err("That is not a font family name".into());
    }
    let list = catalog();
    let listed = list.iter().find(|l| l.name.eq_ignore_ascii_case(family));
    // Google's server is particular about capitals
    let name = listed.map_or_else(|| family.to_string(), |l| l.name.clone());
    let mut faces = vec![];
    let mut failure = "Google has no family of that name".to_string();
    for r in requests(&name, listed) {
        match curl(&[&format!("https://fonts.googleapis.com/css2?family={r}")]) {
            Ok(css) => faces = parse_css(&String::from_utf8_lossy(&css)),
            Err(e) => failure = e,
        }
        if !faces.is_empty() {
            break;
        }
    }
    if faces.is_empty() {
        return Err(failure);
    }
    faces.sort_by_key(|f| (f.0.abs_diff(400), f.0));
    let regular = faces[0].clone();
    let medium = faces.iter().filter(|f| f.0 > regular.0).min_by_key(|f| f.0).cloned();
    let dir = google_dir().join(safe(&name));
    let mut got = vec![];
    for (weight, url) in [Some(("Regular", regular)), medium.map(|m| ("Medium", m))].into_iter().flatten().map(|(w, f)| (w, f.1)) {
        let bytes = curl(&[&url])?;
        if fontdue::Font::from_bytes(bytes.clone(), fontdue::FontSettings::default()).is_err() {
            return Err("The download was not a usable font".into());
        }
        got.push((weight, bytes));
    }
    // written only once everything arrived
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (weight, bytes) in got {
        std::fs::write(dir.join(format!("{}-{weight}.ttf", safe(&name))), bytes).map_err(|e| e.to_string())?;
    }
    std::fs::write(dir.join("family.txt"), &name).map_err(|e| e.to_string())?;
    find(&name).ok_or_else(|| "Installed, but the font could not be read".into())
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
        let all = parse_list(BUNDLED);
        assert!(all.len() > 1800 && all.iter().any(|f| f.name == "Inter" && f.weights.contains(&500) && f.latin));
        assert!(THEMES.iter().all(|t| t.2.is_empty() || all.iter().any(|f| f.name == t.2)));
        // each family is asked for weights it has
        let one = |n: &str| requests(n, all.iter().find(|f| f.name == n))[0].clone();
        assert_eq!((one("Open Sans").as_str(), one("Pacifico").as_str(), one("Buda").as_str(), one("Molle").as_str()), ("Open+Sans:wght@400;500", "Pacifico:wght@400", "Buda:wght@300", "Molle:ital@1"));
        assert_eq!(requests("Brand New", None).len(), 3);
        assert!(plausible("Roboto Condensed") && !plausible("a&b") && !plausible("../x") && !plausible("") && !plausible(" x") && !plausible("-o"));
        let made = list_from_metadata(br#"{"familyMetadataList":[{"family":"B","category":"Serif","popularity":2,"fonts":{"700":{},"400i":{}},"subsets":["latin"]},{"family":"A","category":"Sans Serif","popularity":1,"fonts":{"400":{}},"subsets":[]},{"family":"../bad","fonts":{}}]}"#).unwrap();
        assert_eq!(made, "A|s|400|0\nB|r|700|1\n");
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
            std::env::set_var("GLASS_CACHE_DIR", d.join("cache"));
        }
        let f = super::install_google("Inter").expect("download");
        assert!(f.regular.exists() && f.medium.as_ref().is_some_and(|m| m.exists()), "{f:?}");
        let mut cv = crate::Canvas::new(200, 60);
        let w0 = cv.text_width("Nacre fonts", 14.0, false);
        assert!(cv.set_font_family("Inter"));
        let w1 = cv.text_width("Nacre fonts", 14.0, false);
        assert!((w0 - w1).abs() > 1.0, "{w0} {w1}");
        // a single weight, italic only, a name with a word that elsewhere means a weight, and typed without capitals
        for name in ["Pacifico", "Molle", "Roboto Condensed", "buda"] {
            let f = super::install_google(name).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(f.name.eq_ignore_ascii_case(name) && super::find(name).is_some(), "{f:?}");
            assert!(cv.set_font_family(&f.name), "{name}");
        }
        assert!(super::install_google("Not A Real Family").is_err());
        assert!(super::refresh_catalog().expect("the list") > 1800);
        let _ = std::fs::remove_dir_all(d);
    }
}
