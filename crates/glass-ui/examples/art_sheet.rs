//! Render contact sheets of the generated wallpapers: `art_sheet OUT_DIR [ID WIDTH HEIGHT]`.
use glass_ui::art;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = std::path::PathBuf::from(args.first().map(String::as_str).unwrap_or("."));
    std::fs::create_dir_all(&out).unwrap();
    if let (Some(id), Some(w), Some(h)) = (args.get(1), args.get(2).and_then(|v| v.parse().ok()), args.get(3).and_then(|v| v.parse().ok())) {
        let t = std::time::Instant::now();
        let pm = art::render(id, w, h).expect("unknown id");
        println!("{id} at {w}x{h} in {:?}", t.elapsed());
        pm.save_png(out.join(format!("{}.png", id.replace('/', "-")))).unwrap();
        return;
    }
    let all = art::catalog();
    println!("{} wallpapers", all.len());
    for (family, name) in art::FAMILIES {
        let list: Vec<_> = all.iter().filter(|a| a.1 == name).collect();
        let (cols, tw, th) = (6u32, 320u32, 180u32);
        let rows = (list.len() as u32).div_ceil(cols);
        let mut sheet = Pixmap::new(cols * (tw + 4), rows * (th + 4)).unwrap();
        for (i, a) in list.iter().enumerate() {
            let pm = art::render(&a.0, tw, th).unwrap();
            sheet.draw_pixmap(((i as u32 % cols) * (tw + 4)) as i32, ((i as u32 / cols) * (th + 4)) as i32, pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
        sheet.save_png(out.join(format!("{family}.png"))).unwrap();
    }
}
