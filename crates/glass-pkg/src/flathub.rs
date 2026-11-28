//! The software catalogue Flatpak keeps on this computer (AppStream, as Flathub publishes it): names, summaries,
//! descriptions, icons, screenshots and videos. Read from disk; nothing is asked of the network here.
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    /// The picture, at about the width it is shown at.
    pub url: String,
    pub caption: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub developer: String,
    pub license: String,
    pub homepage: String,
    /// Paragraphs; list items start with "• ".
    pub description: Vec<String>,
    /// The icon on this computer.
    pub icon: Option<PathBuf>,
    pub screenshots: Vec<Shot>,
    pub videos: Vec<String>,
    pub version: String,
    /// The remote it comes from ("flathub").
    pub remote: String,
}

#[derive(Default)]
pub struct Catalog {
    pub apps: HashMap<String, App>,
}

/// The folders holding each remote's catalogue, for the whole system and for this user.
pub fn folders() -> Vec<(String, PathBuf)> {
    let mut roots = vec![PathBuf::from("/var/lib/flatpak/appstream")];
    if let Some(data) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))) {
        roots.push(data.join("flatpak/appstream"));
    }
    let list = |p: &Path| -> Vec<PathBuf> { std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect() };
    let mut out = vec![];
    for root in roots {
        for remote in list(&root) {
            let name = remote.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            for arch in list(&remote) {
                let active = arch.join("active");
                if active.is_dir() && arch.file_name().is_some_and(|a| a == std::env::consts::ARCH) {
                    out.push((name.clone(), active));
                }
            }
        }
    }
    out
}

/// A catalogue file's text, whichever way it is stored (bounded).
fn text_of(folder: &Path) -> Option<String> {
    const MOST: u64 = 400 << 20;
    let mut text = String::new();
    if let Ok(f) = std::fs::File::open(folder.join("appstream.xml")) {
        f.take(MOST).read_to_string(&mut text).ok()?;
    } else {
        let f = std::fs::File::open(folder.join("appstream.xml.gz")).ok()?;
        flate2::read::GzDecoder::new(f).take(MOST).read_to_string(&mut text).ok()?;
    }
    Some(text)
}

fn web(url: &str) -> bool {
    url.starts_with("https://") && url.len() < 2000 && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}
fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One `<component>` element.
fn component(xml: &str, folder: &Path, remote: &str) -> Option<App> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    // translations carry a language; the untranslated words have none
    let plain = |n: &roxmltree::Node| n.is_element() && n.attribute(("http://www.w3.org/XML/1998/namespace", "lang")).is_none();
    let child = |of: roxmltree::Node<'_, '_>, tag: &str| of.children().find(|n| plain(n) && n.has_tag_name(tag)).map(|n| all_text(n)).unwrap_or_default();
    let mut a = App { id: child(root, "id"), name: child(root, "name"), summary: child(root, "summary"), license: child(root, "project_license"), remote: remote.into(), ..Default::default() };
    if a.id.is_empty() || a.name.is_empty() || !matches!(root.attribute("type"), None | Some("desktop-application" | "desktop" | "console-application")) {
        return None;
    }
    a.developer = root.children().find(|n| n.has_tag_name("developer")).map(|d| child(d, "name")).filter(|s| !s.is_empty()).unwrap_or_else(|| child(root, "developer_name"));
    a.homepage = root.children().find(|n| n.has_tag_name("url") && n.attribute("type") == Some("homepage")).map(all_text).filter(|u| web(u)).unwrap_or_default();
    if let Some(d) = root.children().find(|n| plain(n) && n.has_tag_name("description")) {
        for part in d.children().filter(plain) {
            if part.has_tag_name("p") {
                a.description.push(all_text(part));
            } else if part.has_tag_name("ul") || part.has_tag_name("ol") {
                a.description.extend(part.children().filter(|n| plain(n) && n.has_tag_name("li")).map(|n| format!("• {}", all_text(n))));
            }
        }
        a.description.retain(|p| !p.is_empty() && p != "• ");
        a.description.truncate(60);
    }
    // the largest icon that is on this computer
    let mut icons: Vec<(u32, &str)> = root.children().filter(|n| n.has_tag_name("icon") && n.attribute("type") == Some("cached")).filter_map(|n| Some((n.attribute("width")?.parse().ok()?, n.text()?))).collect();
    icons.sort_by_key(|i| std::cmp::Reverse(i.0));
    a.icon = icons.iter().filter(|(_, file)| !file.contains('/') && !file.starts_with('.')).map(|(w, file)| folder.join(format!("icons/{w}x{w}")).join(file)).find(|p| p.is_file());
    for shot in root.descendants().filter(|n| n.has_tag_name("screenshot")).take(12) {
        // a thumbnail near 700 pixels wide, else the original
        let pictures: Vec<(i64, &str)> = shot.children().filter(|n| n.has_tag_name("image")).filter_map(|n| Some((n.attribute("width").and_then(|w| w.parse().ok()).unwrap_or(0), n.text()?.trim()))).filter(|(_, u)| web(u)).collect();
        if let Some((_, url)) = pictures.iter().min_by_key(|(w, _)| if *w >= 600 && *w <= 1100 { (*w - 752).abs() } else { 10_000 + (*w - 752).abs() }) {
            let caption = shot.children().find(|n| plain(n) && n.has_tag_name("caption")).map(all_text).unwrap_or_default();
            a.screenshots.push(Shot { url: url.to_string(), caption });
        }
        a.videos.extend(shot.children().filter(|n| n.has_tag_name("video")).filter_map(|n| n.text()).map(|u| u.trim().to_string()).filter(|u| web(u)).take(2));
    }
    a.version = root.children().find(|n| n.has_tag_name("releases")).and_then(|r| r.children().find(|n| n.has_tag_name("release"))).and_then(|r| r.attribute("version")).unwrap_or("").to_string();
    Some(a)
}
fn all_text(n: roxmltree::Node) -> String {
    squeeze(&n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>())
}

impl Catalog {
    /// Add every application in a catalogue folder (the first remote to list one wins).
    pub fn read(&mut self, folder: &Path, remote: &str) {
        let Some(text) = text_of(folder) else { return };
        let mut rest = text.as_str();
        while let Some(start) = rest.find("<component") {
            let from = &rest[start..];
            // "<components" is the element around them all
            if from.starts_with("<components") {
                rest = &from[11..];
                continue;
            }
            let Some(end) = from.find("</component>") else { break };
            if let Some(app) = component(&from[..end + 12], folder, remote) {
                let key = app.id.trim_end_matches(".desktop").to_string();
                self.apps.entry(key).or_insert(app);
            }
            rest = &from[end + 12..];
        }
    }
    pub fn load(folders: &[(String, PathBuf)]) -> Catalog {
        let mut c = Catalog::default();
        for (remote, folder) in folders {
            c.read(folder, remote);
        }
        c
    }
    pub fn get(&self, id: &str) -> Option<&App> {
        self.apps.get(id.trim_end_matches(".desktop"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_catalogue_gives_words_pictures_and_icons() {
        let dir = std::env::temp_dir().join(format!("nacre-appstream-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("icons/128x128")).unwrap();
        std::fs::write(dir.join("icons/128x128/org.example.App.png"), b"png").unwrap();
        let xml = r#"<?xml version="1.0"?><components version="0.8">
<component type="desktop-application"><id>org.example.App</id><name xml:lang="de">Beispiel</name><name>Example &amp; Co</name><summary>Does things</summary>
<developer><name>Some Maker</name></developer><project_license>MIT</project_license><url type="homepage">https://example.org</url>
<description><p>First   paragraph
 with a break.</p><p xml:lang="fr">Non</p><ul><li>One</li><li>Two <em>words</em></li></ul></description>
<icon type="cached" width="64" height="64">org.example.App.png</icon><icon type="cached" width="128" height="128">org.example.App.png</icon>
<screenshots><screenshot><caption>Main window</caption><image type="source" width="1920">https://example.org/big.png</image><image type="thumbnail" width="752">https://example.org/mid.png</image><image width="224">https://example.org/small.png</image></screenshot>
<screenshot><image width="400">javascript:no</image><video codec="vp9">https://example.org/tour.webm</video></screenshot></screenshots>
<releases><release version="2.1" timestamp="1"/></releases></component>
<component type="addon"><id>org.example.Addon</id><name>Addon</name></component>
<component type="desktop-application"><id>broken</id><name>Bad</name><summary>unclosed<summary></component>
</components>"#;
        std::fs::write(dir.join("appstream.xml"), xml).unwrap();
        let c = Catalog::load(&[("flathub".into(), dir.clone())]);
        assert_eq!(c.apps.len(), 1, "{:?}", c.apps.keys());
        let a = c.get("org.example.App.desktop").unwrap();
        assert!(a.name == "Example & Co" && a.developer == "Some Maker" && a.homepage == "https://example.org" && a.version == "2.1" && a.remote == "flathub", "{a:?}");
        assert_eq!(a.description, ["First paragraph with a break.", "• One", "• Two words"]);
        assert_eq!(a.screenshots, [Shot { url: "https://example.org/mid.png".into(), caption: "Main window".into() }]);
        assert_eq!(a.videos, ["https://example.org/tour.webm"]);
        assert_eq!(a.icon.as_deref(), Some(dir.join("icons/128x128/org.example.App.png").as_path()));
        // compressed, as Flatpak also keeps it
        let mut gz = flate2::write::GzEncoder::new(std::fs::File::create(dir.join("appstream.xml.gz")).unwrap(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, xml.as_bytes()).unwrap();
        gz.finish().unwrap();
        std::fs::remove_file(dir.join("appstream.xml")).unwrap();
        assert_eq!(Catalog::load(&[("flathub".into(), dir.clone())]).apps.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    #[ignore = "reads the catalogue on this computer"]
    fn this_computers_catalogue() {
        let t = std::time::Instant::now();
        let c = Catalog::load(&folders());
        let with = |f: fn(&App) -> bool| c.apps.values().filter(|a| f(a)).count();
        println!("{} apps in {:?}; icons {}, screenshots {}, descriptions {}, developers {}", c.apps.len(), t.elapsed(), with(|a| a.icon.is_some()), with(|a| !a.screenshots.is_empty()), with(|a| !a.description.is_empty()), with(|a| !a.developer.is_empty()));
        let vlc = c.get("org.videolan.VLC").expect("VLC");
        println!("{vlc:?}");
        assert!(vlc.icon.is_some() && !vlc.screenshots.is_empty() && vlc.name == "VLC");
    }
}
