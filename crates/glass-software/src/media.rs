//! Flathub's icons and pictures in the Software app. Icons come from the catalogue on this computer; screenshots are
//! downloaded when they are looked at, once, into the cache folder.
use glass_pkg::System;
use std::path::PathBuf;
use std::sync::Arc;
use tiny_skia::Pixmap;

/// The widest a downloaded picture is kept.
const WIDEST: u32 = 752;

fn cached(url: &str) -> PathBuf {
    // FNV-1a: a stable name for the address
    let hash = url.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    glass_ui::settings::cache_dir().join("flathub").join(format!("{hash:016x}.img"))
}

/// Decode picture bytes of the usual kinds, bounded in size, scaled to be no wider than `widest`.
pub fn decode(bytes: &[u8], widest: u32) -> Option<Pixmap> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(8000), Some(8000), Some(200 << 20));
    reader.limits(limits);
    let mut picture = reader.decode().ok()?;
    if picture.width() > widest {
        picture = picture.resize(widest, u32::MAX >> 1, image::imageops::FilterType::Triangle);
    }
    let rgba = picture.to_rgba8();
    let mut out = Pixmap::new(rgba.width(), rgba.height())?;
    for (to, from) in out.data_mut().chunks_exact_mut(4).zip(rgba.pixels()) {
        let a = u32::from(from[3]);
        let m = |v: u8| (u32::from(v) * a / 255) as u8;
        to.copy_from_slice(&[m(from[0]), m(from[1]), m(from[2]), from[3]]);
    }
    Some(out)
}

/// A screenshot, from the cache or the network.
pub fn screenshot(s: &dyn System, url: &str) -> Option<Arc<Pixmap>> {
    let file = cached(url);
    if !file.is_file() {
        std::fs::create_dir_all(file.parent()?).ok()?;
        s.fetch(url, &file).ok()?;
    }
    let picture = std::fs::read(&file).ok().and_then(|b| decode(&b, WIDEST));
    if picture.is_none() {
        // a broken download is tried again next time
        let _ = std::fs::remove_file(file);
    }
    picture.map(Arc::new)
}
