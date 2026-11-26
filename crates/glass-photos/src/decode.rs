//! Decoding pictures and animations into frames. PNG/APNG, JPEG, GIF, WebP, BMP, TIFF, ICO, TGA, PNM and QOI are read
//! here; anything else (AVIF, HEIC, JPEG XL, SVG…) is converted by `ffmpeg` or `rsvg-convert` when installed.
use image::{AnimationDecoder, ImageDecoder};
use std::path::Path;
use std::sync::Arc;
use tiny_skia::Pixmap;

/// Memory all frames of one picture may use; larger animations are scaled down to fit.
const BUDGET: usize = 512 * 1024 * 1024;
/// Longest side kept in memory.
const MAX_SIDE: u32 = 8192;
const MAX_FRAMES: usize = 1200;

#[derive(Clone)]
pub struct Frame {
    pub pixels: Arc<Pixmap>,
    /// How long it is shown (animations), milliseconds.
    pub delay_ms: u32,
}
#[derive(Clone)]
pub struct Picture {
    pub frames: Vec<Frame>,
    /// The size of the file's picture (frames may be stored smaller).
    pub width: u32,
    pub height: u32,
    /// e.g. "GIF"
    pub format: String,
    /// Something was left out (very long or very large animations).
    pub note: Option<String>,
}
impl Picture {
    pub fn animated(&self) -> bool {
        self.frames.len() > 1
    }
}

/// Image types the viewer and the library show.
pub fn is_picture(path: &Path) -> bool {
    path.extension().is_some() && glass_ui::mime::mime_of(path).starts_with("image/")
}

fn premultiplied(img: image::RgbaImage) -> Option<Pixmap> {
    let (w, h) = img.dimensions();
    let mut data = img.into_raw();
    for p in data.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(w, h)?)
}
/// Premultiply and keep within `max_side`.
fn frame(img: image::RgbaImage, max_side: u32, delay_ms: u32) -> Option<Frame> {
    let (w, h) = img.dimensions();
    let pm = premultiplied(img)?;
    let long = w.max(h);
    let pm = if long > max_side {
        let k = max_side as f32 / long as f32;
        glass_ui::wallpaper::render_crop(&pm, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1), Default::default())
    } else {
        pm
    };
    Some(Frame { pixels: Arc::new(pm), delay_ms })
}

fn animation<'a>(frames: image::Frames<'a>, w: u32, h: u32, format: &str) -> Result<Picture, String> {
    // pick a size at which a generous number of frames fits in memory
    let per = |side: u32| {
        let k = (side as f32 / w.max(h) as f32).min(1.0);
        (w as f32 * k) as usize * (h as f32 * k) as usize * 4
    };
    let mut side = MAX_SIDE.min(w.max(h)).max(1);
    while side > 480 && per(side) * 240 > BUDGET {
        side = side * 3 / 4;
    }
    let mut out = vec![];
    let mut used = 0;
    let mut note = (side < w.max(h)).then(|| "Shown smaller to keep the animation in memory".to_string());
    for f in frames {
        let f = match f {
            Ok(f) => f,
            Err(e) if out.is_empty() => return Err(e.to_string()),
            Err(_) => {
                note = Some("The file is damaged; showing the frames before the damage".into());
                break;
            }
        };
        let (n, d) = f.delay().numer_denom_ms();
        let ms = if d == 0 { 100 } else { n / d };
        // like browsers: absurdly short delays mean "about ten frames a second"
        let ms = if ms < 11 { 100 } else { ms };
        let Some(fr) = frame(f.into_buffer(), side, ms) else { return Err("A frame could not be read".into()) };
        used += fr.pixels.data().len();
        out.push(fr);
        if out.len() >= MAX_FRAMES || used >= BUDGET {
            note = Some(format!("Only the first {} frames are shown", out.len()));
            break;
        }
    }
    if out.is_empty() {
        return Err("The animation has no frames".into());
    }
    Ok(Picture { frames: out, width: w, height: h, format: format.into(), note })
}

fn native(path: &Path) -> Result<Picture, String> {
    use image::ImageFormat as F;
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    if data.len() > 600 * 1024 * 1024 {
        return Err("The file is too large to open".into());
    }
    let format = image::guess_format(&data).or_else(|_| F::from_path(path)).map_err(|e| e.to_string())?;
    let name = format!("{format:?}").to_uppercase().replace("PNM", "PNM").replace("WEBP", "WebP").replace("JPEG", "JPEG");
    let err = |e: image::ImageError| e.to_string();
    let cursor = || std::io::Cursor::new(&data[..]);
    match format {
        F::Gif => {
            let d = image::codecs::gif::GifDecoder::new(cursor()).map_err(err)?;
            let (w, h) = d.dimensions();
            return animation(d.into_frames(), w, h, &name);
        }
        F::Png => {
            let d = image::codecs::png::PngDecoder::new(cursor()).map_err(err)?;
            if d.is_apng().map_err(err)? {
                let (w, h) = d.dimensions();
                return animation(d.apng().map_err(err)?.into_frames(), w, h, "APNG");
            }
        }
        F::WebP => {
            let d = image::codecs::webp::WebPDecoder::new(cursor()).map_err(err)?;
            if d.has_animation() {
                let (w, h) = d.dimensions();
                return animation(d.into_frames(), w, h, &name);
            }
        }
        _ => {}
    }
    let mut reader = image::ImageReader::with_format(cursor(), format);
    reader.no_limits();
    let mut d = reader.into_decoder().map_err(err)?;
    let (w, h) = d.dimensions();
    if w as u64 * h as u64 > 400_000_000 {
        return Err("The picture is too large to open".into());
    }
    // photos taken sideways say so in their metadata
    let turn = d.orientation().ok();
    let mut img = image::DynamicImage::from_decoder(d).map_err(err)?;
    if let Some(o) = turn {
        img.apply_orientation(o);
    }
    let (w, h) = (img.width(), img.height());
    let fr = frame(img.into_rgba8(), MAX_SIDE, 0).ok_or("The picture could not be read")?;
    Ok(Picture { frames: vec![fr], width: w, height: h, format: name, note: None })
}

/// A square thumbnail (cached on disk), turned the way the photo says it was taken.
pub fn thumbnail(path: &Path, side: u32) -> Option<Pixmap> {
    let side = side.max(16);
    let pm = glass_ui::library::thumbnail(path, side, side)?;
    let turn = image::ImageReader::open(path).ok().and_then(|r| r.with_guessed_format().ok()).and_then(|r| r.into_decoder().ok()).and_then(|mut d| d.orientation().ok());
    match turn {
        Some(o) if o != image::metadata::Orientation::NoTransforms => {
            // the thumbnail is square, so turning it keeps its size
            let mut img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(side, side, pm.data().to_vec())?);
            img.apply_orientation(o);
            Pixmap::from_vec(img.into_rgba8().into_raw(), tiny_skia::IntSize::from_wh(side, side)?)
        }
        _ => Some(pm),
    }
}

/// Ask another program to turn it into a PNG.
fn converted(path: &Path) -> Option<Picture> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    let mut cmd = if ext == "svg" || ext == "svgz" {
        let mut c = std::process::Command::new("rsvg-convert");
        c.args(["--keep-aspect-ratio", "-w", "2048", "-h", "2048"]).arg(path);
        c
    } else {
        let mut c = std::process::Command::new("ffmpeg");
        c.args(["-v", "error", "-i"]).arg(path).args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"]);
        c
    };
    let o = cmd.stdin(std::process::Stdio::null()).output().ok()?;
    if !o.status.success() || o.stdout.is_empty() {
        return None;
    }
    let img = image::load_from_memory_with_format(&o.stdout, image::ImageFormat::Png).ok()?;
    let (w, h) = (img.width(), img.height());
    Some(Picture { frames: vec![frame(img.into_rgba8(), MAX_SIDE, 0)?], width: w, height: h, format: ext.to_uppercase(), note: None })
}

pub fn decode(path: &Path) -> Result<Picture, String> {
    if !path.is_file() {
        return Err("The file does not exist".into());
    }
    match native(path) {
        Ok(p) => Ok(p),
        Err(e) => converted(path).ok_or(format!("This picture cannot be shown ({e})")),
    }
}
