//! Every file under a folder. Hidden files, caches and build output are left out.
use crate::score;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The most files and folders kept.
pub const LIMIT: usize = 1_200_000;
const DEPTH: usize = 24;
const SKIP: [&str; 10] = ["node_modules", "target", "__pycache__", "venv", "site-packages", "vendor", "steamapps", "compatdata", "shadercache", "Cache"];

#[derive(Clone, Debug)]
struct Item {
    name: Box<str>,
    lower: Box<str>,
    mask: u64,
    folder: bool,
}
#[derive(Clone, Debug)]
struct Folder {
    path: PathBuf,
    /// The folder's own path below the root, lowercase.
    place: Box<str>,
    place_mask: u64,
    depth: u8,
    changed: i64,
    items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    pub name: String,
    pub folder: bool,
    pub score: u32,
}

type Scored<'a> = (u32, &'a Folder, &'a Item);

/// The best matches among some folders (more than asked for may be returned, unsorted).
fn scan<'a>(folders: &'a [Arc<Folder>], words: &[&str], masks: &[u64], most: usize) -> Vec<Scored<'a>> {
    let mut best: Vec<Scored<'a>> = vec![];
    let mut floor = 0;
    for f in folders {
        for i in &f.items {
            // quick refusal: every word's letters must be in the name or in the place, and one word's in the name
            let mut any = false;
            let mut all = true;
            for &m in masks {
                if m & i.mask == m {
                    any = true;
                } else if m & f.place_mask != m {
                    all = false;
                    break;
                }
            }
            if !any || !all {
                continue;
            }
            let Some(mut s) = score::score(words, &i.lower, &f.place) else { continue };
            // nearer the top, and in the places people keep things, counts for more
            s += 40u32.saturating_sub(u32::from(f.depth) * 8);
            if ["documents", "desktop", "downloads", "pictures", "music", "videos", "projects"].iter().any(|p| f.place.starts_with(p)) {
                s += 30;
            }
            if i.folder {
                s += 12;
            }
            if best.len() < most || s > floor {
                best.push((s, f, i));
                if best.len() >= most * 3 {
                    best.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.2.lower.cmp(&b.2.lower)));
                    best.truncate(most);
                    floor = best.last().map_or(0, |b| b.0);
                }
            }
        }
    }
    best
}

#[derive(Clone, Debug)]
pub struct Index {
    root: PathBuf,
    folders: Vec<Arc<Folder>>,
    count: usize,
}

fn stamp(m: &std::fs::Metadata) -> i64 {
    m.mtime().saturating_mul(1_000_000_000).saturating_add(m.mtime_nsec())
}
fn item(name: &str, folder: bool) -> Item {
    let lower = name.to_lowercase();
    Item { mask: score::mask(&lower), name: name.into(), lower: lower.into(), folder }
}
fn make_folder(root: &Path, path: PathBuf, depth: u8, changed: i64, items: Vec<Item>) -> Folder {
    let place = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().to_lowercase();
    Folder { place_mask: score::mask(&place), place: place.into(), path, depth, changed, items }
}
fn read_items(path: &Path) -> Vec<Item> {
    let mut v: Vec<Item> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if name.starts_with('.') || name.contains(['\n', '\t']) {
                return None;
            }
            let kind = e.file_type().ok()?;
            Some(item(&name, kind.is_dir()))
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

impl Index {
    pub fn empty(root: &Path) -> Index {
        Index { root: root.to_path_buf(), folders: vec![], count: 0 }
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    /// A fresh look: folders that have not changed are taken over as they are. Returns the new index and whether
    /// anything differs.
    pub fn refreshed(&self, limit: usize) -> (Index, bool) {
        let known: HashMap<&Path, &Arc<Folder>> = self.folders.iter().map(|f| (f.path.as_path(), f)).collect();
        let mut out = Index::empty(&self.root);
        let mut changed = false;
        let device = std::fs::metadata(&self.root).map(|m| m.dev()).ok();
        // nearest folders first, so that a limit drops the deepest
        let mut queue = std::collections::VecDeque::from([(self.root.clone(), 0u8)]);
        while let Some((path, depth)) = queue.pop_front() {
            let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
            // other disks and network shares are left alone
            if !meta.is_dir() || Some(meta.dev()) != device {
                continue;
            }
            let at = stamp(&meta);
            let folder = match known.get(path.as_path()) {
                Some(f) if f.changed == at => (*f).clone(),
                _ => {
                    changed = true;
                    Arc::new(make_folder(&self.root, path.clone(), depth, at, read_items(&path)))
                }
            };
            out.count += folder.items.len();
            if (depth as usize) < DEPTH {
                for i in folder.items.iter().filter(|i| i.folder && !SKIP.contains(&&*i.name)) {
                    queue.push_back((path.join(&*i.name), depth + 1));
                }
            }
            out.folders.push(folder);
            if out.count >= limit {
                break;
            }
        }
        changed |= out.folders.len() != self.folders.len();
        (out, changed)
    }
    /// The best matches, best first.
    pub fn search(&self, question: &str, most: usize) -> Vec<Hit> {
        let words = score::words(question);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        if words.is_empty() || self.folders.is_empty() || most == 0 {
            return vec![];
        }
        let masks: Vec<u64> = words.iter().map(|w| score::mask(w)).collect();
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
        let mut found = if self.count < 20_000 || threads < 2 {
            scan(&self.folders, &words, &masks, most)
        } else {
            let chunk = self.folders.len().div_ceil(threads);
            std::thread::scope(|scope| {
                let (words, masks) = (&words, &masks);
                let parts: Vec<_> = self.folders.chunks(chunk.max(1)).map(|c| scope.spawn(move || scan(c, words, masks, most))).collect();
                parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
            })
        };
        found.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.2.lower.cmp(&b.2.lower)).then(a.1.path.cmp(&b.1.path)));
        found.truncate(most);
        found.into_iter().map(|(score, f, i)| Hit { path: f.path.join(&*i.name), name: i.name.to_string(), folder: i.folder, score }).collect()
    }
    /// Keep the index for the next start.
    pub fn save(&self, to: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        let part = to.with_extension(format!("part{}", std::process::id()));
        {
            // the names of someone's files are theirs alone
            let mut w = std::io::BufWriter::new(std::fs::OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(&part)?);
            writeln!(w, "glass-index 1\t{}", self.root.display())?;
            for f in &self.folders {
                let Some(path) = f.path.to_str().filter(|p| !p.contains(['\n', '\t'])) else { continue };
                writeln!(w, "D\t{}\t{}\t{path}", f.changed, f.depth)?;
                for i in &f.items {
                    writeln!(w, "{}\t{}", if i.folder { 'd' } else { 'f' }, i.name)?;
                }
            }
            w.flush()?;
        }
        std::fs::rename(part, to)
    }
    /// The saved index of `root`, if it can be read.
    pub fn load(from: &Path, root: &Path) -> Option<Index> {
        let mut lines = std::io::BufReader::new(std::fs::File::open(from).ok()?).lines();
        if lines.next()?.ok()? != format!("glass-index 1\t{}", root.display()) {
            return None;
        }
        let mut out = Index::empty(root);
        let mut open: Option<(PathBuf, u8, i64, Vec<Item>)> = None;
        let close = |o: &mut Option<(PathBuf, u8, i64, Vec<Item>)>, out: &mut Index| {
            if let Some((p, d, c, items)) = o.take() {
                out.count += items.len();
                out.folders.push(Arc::new(make_folder(root, p, d, c, items)));
            }
        };
        for line in lines {
            let line = line.ok()?;
            let (kind, rest) = line.split_once('\t')?;
            match kind {
                "D" => {
                    close(&mut open, &mut out);
                    let mut parts = rest.splitn(3, '\t');
                    let (changed, depth, path) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?);
                    open = Some((PathBuf::from(path), depth, changed, vec![]));
                }
                "d" | "f" => open.as_mut()?.3.push(item(rest, kind == "d")),
                _ => return None,
            }
            if out.count > LIMIT {
                return None;
            }
        }
        close(&mut open, &mut out);
        Some(out)
    }
}
