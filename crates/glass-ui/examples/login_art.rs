//! The login screen theme's pictures: `cargo run --release -p glass-ui --example login_art -- OUTDIR`
//! writes `background.png` (the release wallpaper) and `logo.png` (the mark).
use glass_ui::{Canvas, Rect};

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("an output folder"));
    std::fs::create_dir_all(&out).unwrap();
    let wall = glass_ui::art::render(glass_ui::art::RELEASE, 2560, 1440).expect("the release wallpaper");
    wall.save_png(out.join("background.png")).unwrap();
    let mut c = Canvas::new(192, 192);
    c.clear();
    glass_ui::brand::mark(&mut c, Rect::new(0.0, 0.0, 192.0, 192.0));
    c.save_png(&out.join("logo.png")).unwrap();
}
