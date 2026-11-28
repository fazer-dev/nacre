//! What is being printed: a PDF (drawn by poppler for the preview), a picture, or text. Pictures and text are laid out
//! on the chosen paper here and written as a PDF, so the preview is what the printer gets.
use glass_ui::field::wrap;
use glass_ui::{Canvas, Face, Rect};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tiny_skia::Pixmap;

/// (name, width, height) in points (1/72 inch), upright.
pub const PAPERS: [(&str, f32, f32); 7] = [("A4", 595.0, 842.0), ("Letter", 612.0, 792.0), ("Legal", 612.0, 1008.0), ("A3", 842.0, 1191.0), ("A5", 420.0, 595.0), ("Tabloid", 792.0, 1224.0), ("4x6", 288.0, 432.0)];
pub fn paper_size(name: &str, landscape: bool) -> (f32, f32) {
    // printers also use names like "iso_a4_210x297mm" or "A4.Borderless"
    let n = name.to_ascii_lowercase();
    let p = PAPERS.iter().find(|p| n == p.0.to_ascii_lowercase()).or_else(|| PAPERS.iter().find(|p| n.starts_with(&p.0.to_ascii_lowercase()) || n.contains(&format!("_{}_", p.0.to_ascii_lowercase())))).unwrap_or(&PAPERS[0]);
    if landscape { (p.2, p.1) } else { (p.1, p.2) }
}
pub fn usual_paper() -> &'static str {
    let lang = std::env::var("LC_PAPER").or_else(|_| std::env::var("LANG")).unwrap_or_default();
    if ["en_US", "en_CA", "es_US", "es_MX", "fr_CA"].iter().any(|l| lang.starts_with(l)) { "Letter" } else { "A4" }
}
/// Page margins in points: none, normal, wide.
pub const MARGINS: [f32; 3] = [0.0, 40.0, 72.0];
const TEXT_PT: f32 = 10.0;
const MAX_PAGES: usize = 300;
const DPI: f32 = 150.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The paper in points, turned as chosen.
    pub paper: (f32, f32),
    pub margin: f32,
}

pub enum Document {
    Pdf { path: PathBuf, pages: usize, size: (f32, f32) },
    Picture(Pixmap),
    Text(String),
}

fn picture(path: &Path) -> Result<Pixmap, String> {
    let mut reader = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(512 << 20);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| format!("The picture could not be read: {e}"))?;
    // more pixels than any paper needs are only slower
    let img = if img.width().max(img.height()) > 6000 { img.thumbnail(6000, 6000) } else { img }.to_rgba8();
    let mut pm = Pixmap::new(img.width(), img.height()).ok_or("The picture is empty")?;
    for (d, s) in pm.pixels_mut().iter_mut().zip(img.pixels()) {
        // on white paper
        let a = u32::from(s[3]);
        let on_white = |c: u8| ((u32::from(c) * a + 255 * (255 - a)) / 255) as u8;
        *d = tiny_skia::ColorU8::from_rgba(on_white(s[0]), on_white(s[1]), on_white(s[2]), 255).premultiply();
    }
    Ok(pm)
}

fn pdf_info(path: &Path) -> Result<(usize, (f32, f32)), String> {
    let out = Command::new("pdfinfo").arg(path).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).output().map_err(|_| "PDF files need poppler (pdfinfo), which is not installed".to_string())?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        return Err(if said.contains("password") { "This PDF is protected with a password".into() } else { "This PDF could not be read".into() });
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let field = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)).map(str::trim);
    let pages = field("Pages:").and_then(|v| v.parse().ok()).filter(|n| *n > 0).ok_or("This PDF has no pages")?;
    let mut size = field("Page size:").unwrap_or("").split_whitespace().filter_map(|w| w.parse::<f32>().ok());
    let size = match (size.next(), size.next()) {
        (Some(w), Some(h)) if w > 1.0 && h > 1.0 => (w, h),
        _ => (595.0, 842.0),
    };
    Ok((pages, size))
}

impl Document {
    pub fn load(path: &Path) -> Result<Document, String> {
        // an absolute path can never be taken for an option by the tools it is given to
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let meta = std::fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if !meta.is_file() {
            return Err("Only files can be printed".into());
        }
        let mut head = [0u8; 8];
        let n = std::io::Read::read(&mut std::fs::File::open(&path).map_err(|e| e.to_string())?, &mut head).map_err(|e| e.to_string())?;
        if head[..n].starts_with(b"%PDF-") {
            let (pages, size) = pdf_info(&path)?;
            return Ok(Document::Pdf { path, pages, size });
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if ["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "qoi", "pnm", "ppm"].contains(&ext.as_str()) {
            return picture(&path).map(Document::Picture);
        }
        if meta.len() > 4 << 20 {
            return Err("The file is too large to print as text".into());
        }
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        match String::from_utf8(bytes) {
            Ok(t) if !t.contains('\0') => Ok(Document::Text(t)),
            _ => Err("Nacre can print PDF files, pictures and text. Open this file in its application and export it as PDF.".into()),
        }
    }

    /// Text lines of each page.
    fn text_pages(text: &str, l: Layout, measure: &mut Canvas) -> Vec<Vec<String>> {
        let (w, h) = (l.paper.0 - 2.0 * l.margin.max(8.0), l.paper.1 - 2.0 * l.margin.max(8.0));
        let per_page = ((h / (TEXT_PT * 1.35)) as usize).max(1);
        let advance = measure.text_width_face("M", TEXT_PT * 4.0, Face::Mono) / 4.0;
        let mut lines: Vec<String> = vec![];
        'all: for line in text.lines() {
            let line = line.replace('\t', "    ");
            let ranges = wrap(&line, w, |c| if c.is_ascii() { advance } else { measure.text_width_face(c.encode_utf8(&mut [0; 4]), TEXT_PT, Face::Mono) });
            if ranges.is_empty() {
                lines.push(String::new());
            }
            for (a, b) in ranges {
                lines.push(line[a..b].to_string());
                if lines.len() >= per_page * MAX_PAGES {
                    break 'all;
                }
            }
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines.chunks(per_page).map(<[String]>::to_vec).collect()
    }

    pub fn pages(&self, l: Layout) -> usize {
        match self {
            Document::Pdf { pages, .. } => *pages,
            Document::Picture(_) => 1,
            Document::Text(t) => Self::text_pages(t, l, &mut Canvas::new(1, 1)).len(),
        }
    }
    /// The size of a page in points.
    pub fn page_size(&self, l: Layout) -> (f32, f32) {
        match self {
            Document::Pdf { size, .. } => *size,
            _ => l.paper,
        }
    }
    /// Page `n` (from 1) drawn on white at `dpi` dots per inch.
    pub fn render(&self, n: usize, l: Layout, dpi: f32) -> Result<Pixmap, String> {
        match self {
            Document::Pdf { path, .. } => render_pdf(path, n, dpi),
            Document::Picture(img) => {
                let k = dpi / 72.0;
                let mut c = blank(l.paper, dpi)?;
                let m = l.margin * k;
                let (w, h) = (c.pm.width() as f32 - 2.0 * m, c.pm.height() as f32 - 2.0 * m);
                let s = (w / img.width() as f32).min(h / img.height() as f32).max(0.0001);
                let (iw, ih) = (img.width() as f32 * s, img.height() as f32 * s);
                c.draw_image_fit(Rect::new(m + (w - iw) / 2.0, m + (h - ih) / 2.0, iw, ih), img);
                Ok(c.pm)
            }
            Document::Text(t) => {
                let k = dpi / 72.0;
                let mut c = blank(l.paper, dpi)?;
                let pages = Self::text_pages(t, l, &mut c);
                let m = l.margin.max(8.0) * k;
                for (i, line) in pages.get(n.saturating_sub(1)).ok_or("There is no such page")?.iter().enumerate() {
                    c.text_face(m, m + (i as f32 * 1.35 + 1.0) * TEXT_PT * k, line, TEXT_PT * k, Face::Mono, [0, 0, 0, 255]);
                }
                Ok(c.pm)
            }
        }
    }
    /// Write pictures and text, laid out on the paper, as a PDF.
    pub fn write_pdf(&self, l: Layout, pages: &[usize], to: &Path) -> Result<(), String> {
        let mut images = vec![];
        for &n in pages {
            let pm = self.render(n, l, DPI)?;
            let rgb: Vec<u8> = pm.pixels().iter().flat_map(|p| [p.red(), p.green(), p.blue()]).collect();
            images.push((pm.width(), pm.height(), miniz_oxide::deflate::compress_to_vec_zlib(&rgb, 6)));
        }
        write_images(to, l.paper, &images).map_err(|e| format!("{}: {e}", to.display()))
    }
}

fn blank(paper: (f32, f32), dpi: f32) -> Result<Canvas, String> {
    let (w, h) = ((paper.0 * dpi / 72.0).round() as u32, (paper.1 * dpi / 72.0).round() as u32);
    if w == 0 || h == 0 || w > 8000 || h > 8000 {
        return Err("The paper size is out of range".into());
    }
    let mut c = Canvas::new(w, h);
    c.fill_rrect(Rect::new(0.0, 0.0, w as f32, h as f32), 0.0, [255, 255, 255, 255]);
    Ok(c)
}

pub fn render_pdf(path: &Path, page: usize, dpi: f32) -> Result<Pixmap, String> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let prefix = glass_ui::settings::cache_dir().join("print").join(format!("page-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(prefix.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
    let n = page.to_string();
    let ok = Command::new("pdftoppm").args(["-f", &n, "-l", &n, "-r", &format!("{:.0}", dpi.clamp(8.0, 300.0)), "-png", "-singlefile"]).arg(path).arg(&prefix).stdin(Stdio::null()).stderr(Stdio::null()).status().map_err(|_| "The preview needs poppler (pdftoppm)".to_string())?;
    let png = prefix.with_extension("png");
    let pm = Pixmap::load_png(&png).map_err(|_| "This page could not be drawn".to_string());
    let _ = std::fs::remove_file(png);
    if ok.success() { pm } else { Err("This page could not be drawn".into()) }
}

/// A PDF whose pages are the given zlib-compressed RGB images, each covering its page.
fn write_images(to: &Path, paper: (f32, f32), images: &[(u32, u32, Vec<u8>)]) -> std::io::Result<()> {
    let mut out: Vec<u8> = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut at: Vec<usize> = vec![];
    let obj = |out: &mut Vec<u8>, at: &mut Vec<usize>, body: &str, stream: Option<&[u8]>| {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\n", at.len()).into_bytes());
        if let Some(s) = stream {
            out.extend(b"stream\n");
            out.extend(s);
            out.extend(b"\nendstream\n");
        }
        out.extend(b"endobj\n");
    };
    let kids: Vec<String> = (0..images.len()).map(|i| format!("{} 0 R", 3 + i * 3)).collect();
    obj(&mut out, &mut at, "<< /Type /Catalog /Pages 2 0 R >>", None);
    obj(&mut out, &mut at, &format!("<< /Type /Pages /Count {} /Kids [{}] >>", images.len(), kids.join(" ")), None);
    let (w, h) = paper;
    for (i, (iw, ih, data)) in images.iter().enumerate() {
        let (content, image) = (4 + i * 3, 5 + i * 3);
        obj(&mut out, &mut at, &format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.2} {h:.2}] /Contents {content} 0 R /Resources << /XObject << /P {image} 0 R >> >> >>"), None);
        let draw = format!("q {w:.2} 0 0 {h:.2} 0 0 cm /P Do Q");
        obj(&mut out, &mut at, &format!("<< /Length {} >>", draw.len()), Some(draw.as_bytes()));
        obj(&mut out, &mut at, &format!("<< /Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>", data.len()), Some(data));
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).into_bytes());
    for o in &at {
        out.extend(format!("{o:010} 00000 n \n").into_bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", at.len() + 1).into_bytes());
    std::fs::File::create(to)?.write_all(&out)
}
