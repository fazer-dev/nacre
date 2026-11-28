//! Render the welcome screen: `hello_sheet OUT_DIR` (a sheet of every greeting, and one full screen).
use glass_ui::{Canvas, Rect, hello};

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out).unwrap();
    let mut sheet = Canvas::new(1500, 1400);
    sheet.fill_rrect(Rect::new(0.0, 0.0, 1500.0, 1400.0), 0.0, [14, 12, 24, 255]);
    for (i, g) in hello::GREETINGS.iter().enumerate() {
        let r = Rect::new((i % 3) as f32 * 500.0 + 20.0, (i / 3) as f32 * 280.0 + 20.0, 460.0, 240.0);
        hello::write(&mut sheet, g, r, 1.0, 1.0);
        sheet.text(r.x, r.y + 10.0, g.word, 15.0, false, [200, 200, 220, 255]);
    }
    sheet.save_png(&out.join("greetings.png")).unwrap();
    for (name, t) in [("hello-writing.png", 1.1f32), ("hello-written.png", 3.4)] {
        let mut c = Canvas::new(1280, 800);
        c.draw_image(0, 0, &hello::backdrop(1280, 800));
        hello::draw(&mut c, (1280.0, 800.0), t);
        c.save_png(&out.join(name)).unwrap();
    }
}
