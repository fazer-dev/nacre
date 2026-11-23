//! Application icons from icon themes: lookup order, PNG and SVG decoding, and drawing.
use glass_shell::iconload::{find, load, theme_roots};

fn fixture(tag: &str) -> std::path::PathBuf {
    let base = std::env::temp_dir().join(format!("glass-icons-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let icons = base.join("icons");
    for d in ["hicolor/48x48/apps", "hicolor/scalable/apps", "breeze/apps/48", "Adwaita/64x64/apps"] {
        std::fs::create_dir_all(icons.join(d)).unwrap();
    }
    let mut pm = tiny_skia::Pixmap::new(48, 48).unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(200, 30, 30, 255));
    pm.save_png(icons.join("hicolor/48x48/apps/redapp.png")).unwrap();
    pm.save_png(icons.join("Adwaita/64x64/apps/redapp.png")).unwrap();
    pm.save_png(icons.join("breeze/apps/48/kdeapp.png")).unwrap();
    std::fs::write(icons.join("hicolor/scalable/apps/vector.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect width="24" height="12" fill="#00ff00"/></svg>"##).unwrap();
    base
}

#[test]
fn lookup_prefers_hicolor_and_understands_both_theme_layouts() {
    let base = fixture("lookup");
    let roots = theme_roots(&[base.join("icons")]);
    assert_eq!(roots[0].file_name().unwrap(), "hicolor", "hicolor is always searched first");
    let p = find("redapp", &roots).unwrap();
    assert!(p.starts_with(base.join("icons/hicolor")), "found {p:?}");
    let k = find("kdeapp", &roots).expect("KDE/Breeze layout: <theme>/apps/<size>/name");
    assert!(k.ends_with("breeze/apps/48/kdeapp.png"));
    assert!(find("vector", &roots).unwrap().extension().unwrap() == "svg");
    assert!(find("nothing-here", &roots).is_none());
    assert!(find("", &roots).is_none());
    let abs = base.join("icons/hicolor/48x48/apps/redapp.png");
    assert_eq!(find(abs.to_str().unwrap(), &roots), Some(abs), "an absolute Icon= path is used as is");
    assert!(find("redapp.png", &roots).is_some(), "a stray extension in Icon= is tolerated");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn png_and_svg_icons_decode_to_pixels() {
    let base = fixture("decode");
    let roots = theme_roots(&[base.join("icons")]);
    let png = load(&find("redapp", &roots).unwrap(), 128).unwrap();
    assert_eq!((png.width(), png.height()), (48, 48));
    assert_eq!(&png.data()[(10 * 48 + 10) * 4..(10 * 48 + 10) * 4 + 4], &[200, 30, 30, 255]);
    let svg = load(&find("vector", &roots).unwrap(), 64).unwrap();
    assert_eq!((svg.width(), svg.height()), (64, 64));
    let px = |x: usize, y: usize| svg.data()[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4].to_vec();
    assert_eq!(px(32, 12), vec![0, 255, 0, 255], "the green top half is rendered");
    assert_eq!(px(32, 44)[3], 0, "the empty bottom half stays transparent");
    // garbage is rejected, not a crash
    let bad = base.join("bad.svg");
    std::fs::write(&bad, "not svg").unwrap();
    assert!(load(&bad, 64).is_none());
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn canvas_scales_an_icon_to_fit_without_distortion() {
    let mut c = glass_ui::Canvas::new(100, 100);
    let mut wide = tiny_skia::Pixmap::new(40, 20).unwrap();
    wide.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
    c.draw_image_fit(glass_ui::Rect::new(10.0, 10.0, 80.0, 80.0), &wide);
    let a = |x: usize, y: usize| c.pm.data()[(y * 100 + x) * 4 + 3];
    assert_eq!(a(50, 50), 255, "centre is painted");
    assert_eq!(a(50, 20), 0, "a 2:1 icon in a square leaves the top margin empty (aspect kept)");
    assert_eq!(a(50, 80), 0);
    assert!(a(15, 50) > 0 && a(85, 50) > 0, "full width used");
}
