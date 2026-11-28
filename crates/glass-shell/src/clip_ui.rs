//! The Clipboard app: the last copies, ready to be put back. A child module of `desktop`.
use super::*;
use std::sync::Arc;
use tiny_skia::Pixmap;

/// A copy in all its forms: (media type, data).
pub type Parts = Vec<(String, Arc<Vec<u8>>)>;

#[derive(Clone, Debug)]
pub enum ClipKind {
    Text(String),
    /// A picture: a small copy of it (when it could be read), and its size in pixels.
    Image(Option<Arc<Pixmap>>, u32, u32),
    /// File names.
    Files(Vec<String>),
    /// An application's own forms only.
    Other(Vec<String>),
}

/// How a remembered copy is shown.
#[derive(Clone, Debug)]
pub struct ClipItem {
    pub id: u64,
    pub kind: ClipKind,
    /// Text copied with its looks (rich text).
    pub formatted: bool,
    pub bytes: usize,
    pub at: chrono::DateTime<chrono::Local>,
}

/// A picture scaled to fit a row.
fn small(pm: &Pixmap) -> Option<Pixmap> {
    let k = (144.0 / pm.width() as f32).min(96.0 / pm.height() as f32).min(1.0);
    let (w, h) = (((pm.width() as f32 * k) as u32).max(1), ((pm.height() as f32 * k) as u32).max(1));
    let mut out = Pixmap::new(w, h)?;
    let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
    out.draw_pixmap(0, 0, pm.as_ref(), &paint, tiny_skia::Transform::from_scale(k, k), None);
    Some(out)
}
/// Width and height from a PNG's header.
fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    (b.len() > 24 && b.starts_with(b"\x89PNG\r\n\x1a\n")).then(|| (u32::from_be_bytes([b[16], b[17], b[18], b[19]]), u32::from_be_bytes([b[20], b[21], b[22], b[23]])))
}

impl ClipItem {
    pub fn describe(id: u64, parts: &Parts) -> ClipItem {
        let get = |m: &str| parts.iter().find(|p| p.0 == m).map(|p| p.1.as_slice());
        let words = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        let files: Vec<String> = get("text/uri-list").map(|b| words(b).lines().map(str::trim).filter(|l| l.starts_with("file://")).map(|l| glass_ui::mime::path_of(l).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).filter(|n| !n.is_empty()).collect()).unwrap_or_default();
        let picture = parts.iter().find(|p| p.0.starts_with("image/"));
        let text = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"].iter().find_map(|m| get(m)).map(|b| words(&b[..b.len().min(4000)]));
        let kind = if !files.is_empty() {
            ClipKind::Files(files)
        } else if let Some(p) = picture {
            let png = get("image/png");
            let size = png.and_then(png_size);
            // only pictures of a sensible size are decoded for the preview
            let thumb = png.filter(|_| size.is_some_and(|(w, h)| u64::from(w) * u64::from(h) <= 40_000_000)).and_then(|b| Pixmap::decode_png(b).ok()).and_then(|pm| small(&pm)).map(Arc::new);
            let (w, h) = size.unwrap_or((0, 0));
            let _ = p;
            ClipKind::Image(thumb, w, h)
        } else if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
            ClipKind::Text(t)
        } else {
            ClipKind::Other(parts.iter().map(|p| p.0.clone()).collect())
        };
        // the same bytes under several names count once
        let mut seen: Vec<&Arc<Vec<u8>>> = vec![];
        let bytes = parts.iter().map(|p| if seen.iter().any(|s| Arc::ptr_eq(s, &p.1)) { 0 } else { seen.push(&p.1); p.1.len() }).sum();
        ClipItem { id, formatted: get("text/html").is_some(), kind, bytes, at: chrono::Local::now() }
    }
}

const ROW: f32 = 66.0;
const HEAD: f32 = 52.0;

impl Desktop {
    /// Open the history (Super+V), or bring it forward; again closes it.
    pub fn open_clipboard(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        if self.clipboard_on_top() {
            if let Some(w) = self.windows.last_mut() {
                w.closing = true;
            }
            return;
        }
        self.clip_selected = 0;
        match self.windows.iter().find(|w| w.app == AppKind::Clipboard && !w.closing).map(|w| w.id) {
            Some(id) => self.raise_window(id),
            None => self.open_app(AppKind::Clipboard),
        }
    }
    pub(super) fn clipboard_on_top(&self) -> bool {
        !self.input_captured() && !self.kiosk && !self.launcher_open && !self.qs_open && self.spotlight.open.is_none() && self.emoji.is_none() && self.windows.last().is_some_and(|w| w.app == AppKind::Clipboard && !w.closing && !w.minimized)
    }
    pub(super) fn clip_move(&mut self, by: i32) {
        let n = self.clips.len() as i32;
        if n > 0 {
            self.clip_selected = (self.clip_selected as i32 + by).clamp(0, n - 1) as usize;
        }
    }
    /// Put copy `k` back on the clipboard and get out of the way, so that Ctrl+V lands where you were.
    pub fn clip_choose(&mut self, k: usize) {
        let Some(id) = self.clips.get(k).map(|c| c.id) else { return };
        self.events.push(ShellEvent::UseClip(id));
        self.clip_selected = 0;
        if let Some(w) = self.windows.iter_mut().rev().find(|w| w.app == AppKind::Clipboard && !w.closing) {
            w.closing = true;
        }
        self.notify("Ready to paste", "Press Ctrl+V where you want it.");
    }
    /// Row `k` of the open history window, if it fits.
    pub fn clip_row_rect(&self, k: usize) -> Option<Rect> {
        let w = self.windows.iter().rev().find(|w| w.app == AppKind::Clipboard && !w.closing)?;
        let content = content_rect(w.rect);
        let shown = self.clip_shown(content);
        let first = self.clip_selected.saturating_sub(shown.saturating_sub(1));
        (k >= first && k < (first + shown).min(self.clips.len())).then(|| Rect::new(content.x + 12.0, content.y + HEAD + (k - first) as f32 * ROW, content.w - 24.0, ROW - 6.0))
    }
    fn clip_shown(&self, content: Rect) -> usize {
        (((content.h - HEAD - 8.0) / ROW).floor() as usize).max(1)
    }
    pub(super) fn draw_clipboard(&mut self, c: &mut Canvas, content: Rect) {
        let t = self.tokens.clone();
        self.clip_selected = self.clip_selected.min(self.clips.len().saturating_sub(1));
        c.text(content.x + 18.0, content.y + 32.0, "Clipboard history", 17.0, true, t.text);
        let clear = Rect::new(content.right() - 102.0, content.y + 12.0, 90.0, 30.0);
        if !self.clips.is_empty() && self.ui.button(c, &t, 9400, clear, "Clear all", false) {
            self.events.push(ShellEvent::ForgetClips(None));
            self.clips.clear();
        }
        if self.clips.is_empty() {
            c.text(content.x + 18.0, content.y + HEAD + 30.0, "Nothing copied yet.", 14.0, false, t.text);
            let hint = c.ellipsize("The last ten things you copy appear here.", 12.5, false, content.w - 36.0);
            c.text(content.x + 18.0, content.y + HEAD + 54.0, &hint, 12.5, false, t.text_dim);
            return;
        }
        let (mut choose, mut forget) = (None, None);
        for k in 0..self.clips.len() {
            let Some(r) = self.clip_row_rect(k) else { continue };
            let item = self.clips[k].clone();
            let over = r.contains(self.ui.mx, self.ui.my);
            let on = k == self.clip_selected;
            c.fill_rrect(r, 10.0, if on { [t.accent[0], t.accent[1], t.accent[2], 54] } else { t.wash(if over { 28 } else { 14 }) });
            let x = Rect::new(r.right() - 30.0, r.y + 8.0, 22.0, 22.0);
            let on_x = x.contains(self.ui.mx, self.ui.my);
            if on_x {
                c.fill_circle(x.x + 11.0, x.y + 11.0, 11.0, t.wash(60));
            }
            for (a, b) in [((-3.5, -3.5), (3.5, 3.5)), ((-3.5, 3.5), (3.5, -3.5))] {
                c.polyline(&[(x.x + 11.0 + a.0, x.y + 11.0 + a.1), (x.x + 11.0 + b.0, x.y + 11.0 + b.1)], 1.6, t.text_dim);
            }
            let mut left = r.x + 14.0;
            let (first, second, what) = match &item.kind {
                ClipKind::Text(text) => {
                    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
                    (lines.next().unwrap_or("").to_string(), lines.next().unwrap_or("").to_string(), if item.formatted { "Formatted text" } else { "Text" })
                }
                ClipKind::Image(thumb, w, h) => {
                    if let Some(pm) = thumb {
                        c.draw_image_fit(Rect::new(left, r.y + 6.0, 72.0, r.h - 12.0), pm);
                        left += 84.0;
                    }
                    ("Picture".to_string(), if *w > 0 { format!("{w} × {h} pixels") } else { String::new() }, "Image")
                }
                ClipKind::Files(names) => (names[0].clone(), if names.len() > 1 { format!("and {} more", names.len() - 1) } else { String::new() }, if names.len() > 1 { "Files" } else { "File" }),
                ClipKind::Other(forms) => ("Something only its application understands".to_string(), forms.first().cloned().unwrap_or_default(), "Other"),
            };
            let room = (r.right() - 40.0 - left).max(20.0);
            let first = c.ellipsize(&first, 13.5, false, room);
            c.text(left, r.y + 20.0, &first, 13.5, false, t.text);
            let second = c.ellipsize(&second, 12.0, false, r.right() - 14.0 - left);
            c.text(left, r.y + 37.0, &second, 12.0, false, t.text_dim);
            let size = if item.bytes >= 1 << 20 { format!("{:.1} MB", item.bytes as f32 / (1 << 20) as f32) } else if item.bytes >= 1024 { format!("{} KB", item.bytes / 1024) } else { format!("{} bytes", item.bytes) };
            let about = c.ellipsize(&format!("{what} · {size} · {}", extras::ago(item.at)), 11.0, false, r.right() - 14.0 - left);
            c.text(left, r.y + 53.0, &about, 11.0, false, t.text_dim);
            if over && self.ui.clicked {
                if on_x {
                    forget = Some(item.id);
                } else {
                    choose = Some(k);
                }
            }
        }
        if let Some(id) = forget {
            self.ui.clicked = false;
            self.events.push(ShellEvent::ForgetClips(Some(id)));
            self.clips.retain(|c| c.id != id);
        } else if let Some(k) = choose {
            self.ui.clicked = false;
            self.clip_choose(k);
        }
    }
}
