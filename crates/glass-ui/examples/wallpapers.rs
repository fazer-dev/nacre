//! Renders every Silk palette (dark and light) into one contact sheet: `cargo run --release -p glass-ui --example wallpapers -- OUT.png`
use tiny_skia::{Pixmap, PixmapPaint, Transform};
fn main() {
    let out = std::env::args().nth(1).unwrap_or("wallpapers.png".into());
    let (w, h) = (640u32, 400u32);
    let mut sheet = Pixmap::new(w * 4, h * 2).unwrap();
    for (row, dark) in [(0, true), (1, false)] {
        for style in 0..4 {
            let pm = glass_ui::wallpaper::silk(w, h, dark, style);
            sheet.draw_pixmap((style as u32 * w) as i32, (row * h) as i32, pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
    }
    sheet.save_png(&out).unwrap();
    // one full-size 1920x1080 sample per mode for close inspection
    glass_ui::wallpaper::silk(1920, 1080, true, 0).save_png(out.replace(".png", "-dark-1080.png")).unwrap();
    glass_ui::wallpaper::silk(1920, 1080, false, 0).save_png(out.replace(".png", "-light-1080.png")).unwrap();
}
