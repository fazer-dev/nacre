//! Photos and the viewer without a window: every format, animations, zoom/pan/rotate, folder browsing.
use glass_photos::{decode, turn, Key, Photos, Request};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use image::{Delay, Frame, ImageFormat, Rgba, RgbaImage};
use std::path::{Path, PathBuf};

fn two_tone(w: u32, h: u32, left: [u8; 4], right: [u8; 4]) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, _| Rgba(if x < w / 2 { left } else { right }))
}
const RED: [u8; 4] = [220, 30, 30, 255];
const BLUE: [u8; 4] = [30, 40, 220, 255];
const GREEN: [u8; 4] = [30, 200, 60, 255];

fn fixture(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("glass-photos-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("Pictures/Trip")).unwrap();
    let p = root.join("Pictures");
    let img = two_tone(80, 40, RED, BLUE);
    for (name, f) in [("a.png", ImageFormat::Png), ("b.bmp", ImageFormat::Bmp), ("c.webp", ImageFormat::WebP), ("d.tiff", ImageFormat::Tiff), ("e.qoi", ImageFormat::Qoi), ("f.tga", ImageFormat::Tga)] {
        img.save_with_format(p.join(name), f).unwrap();
    }
    image::DynamicImage::ImageRgba8(img.clone()).into_rgb8().save_with_format(p.join("g.jpg"), ImageFormat::Jpeg).unwrap();
    // an animation: red, green, blue; 50 ms, 200 ms, 100 ms
    let mut enc = image::codecs::gif::GifEncoder::new(std::fs::File::create(p.join("h.gif")).unwrap());
    enc.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap();
    for (c, ms) in [(RED, 50u32), (GREEN, 200), (BLUE, 100)] {
        enc.encode_frame(Frame::from_parts(RgbaImage::from_pixel(40, 30, Rgba(c)), 0, 0, Delay::from_numer_denom_ms(ms, 1))).unwrap();
    }
    drop(enc);
    two_tone(3000, 1500, RED, BLUE).save(p.join("big.png")).unwrap();
    RgbaImage::from_pixel(10, 10, Rgba([0, 0, 0, 0])).save(p.join("clear.png")).unwrap();
    img.save(p.join("Trip/z.png")).unwrap();
    std::fs::write(p.join("broken.png"), b"not a picture").unwrap();
    std::fs::write(p.join("notes.txt"), "x").unwrap();
    std::fs::write(p.join(".hidden.png"), "x").unwrap();
    unsafe { std::env::set_var("GLASS_CACHE_DIR", root.join("cache")) };
    root
}
fn tokens() -> Tokens {
    Tokens::from_settings(&Settings::default())
}
fn px(c: &Canvas, x: f32, y: f32) -> [u8; 3] {
    let p = c.pm.pixel(x as u32, y as u32).unwrap();
    [p.red(), p.green(), p.blue()]
}
fn near(a: [u8; 3], b: [u8; 4]) -> bool {
    (0..3).all(|k| (a[k] as i32 - b[k] as i32).abs() < 40)
}
fn shot(c: &Canvas, name: &str) {
    if let Ok(d) = std::env::var("GLASS_PHOTOS_OUT") {
        std::fs::create_dir_all(&d).ok();
        c.save_png(&Path::new(&d).join(name)).unwrap();
    }
}

#[test]
fn every_format_decodes_and_animations_keep_their_timing() {
    let root = fixture("formats");
    let p = root.join("Pictures");
    for name in ["a.png", "b.bmp", "c.webp", "d.tiff", "e.qoi", "f.tga", "g.jpg"] {
        let d = decode::decode(&p.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((d.width, d.height, d.frames.len()), (80, 40, 1), "{name}");
        let at = d.frames[0].pixels.pixel(10, 20).unwrap();
        assert!(near([at.red(), at.green(), at.blue()], RED), "{name}: {at:?}");
    }
    let g = decode::decode(&p.join("h.gif")).unwrap();
    assert!(g.animated() && g.format == "GIF");
    assert_eq!(g.frames.iter().map(|f| f.delay_ms).collect::<Vec<_>>(), [50, 200, 100]);
    assert!(decode::decode(&p.join("broken.png")).is_err() && decode::decode(&p.join("missing.png")).is_err());
    // a transparent picture stays transparent
    assert_eq!(decode::decode(&p.join("clear.png")).unwrap().frames[0].pixels.pixel(5, 5).unwrap().alpha(), 0);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn viewer_zoom_pan_rotate_step_and_animation() {
    let root = fixture("viewer");
    let p = root.join("Pictures");
    let mut v = Photos::viewer(tokens(), &p.join("big.png"), true);
    v.resize(960.0, 640.0);
    let mut c = Canvas::new(960, 640);
    v.tick(0.0);
    v.render(&mut c);
    shot(&c, "viewer-fit.png");
    // fitted: the whole picture is visible, left red, right blue
    assert!((v.zoom() - 0.32).abs() < 0.001, "{}", v.zoom());
    assert!(near(px(&c, 250.0, 346.0), RED) && near(px(&c, 700.0, 346.0), BLUE));
    assert_eq!(px(&c, 480.0, 70.0), [0, 0, 0], "outside the picture is see-through");
    // wheel zoom keeps the point under the pointer
    v.mouse_move(200.0, 346.0);
    for _ in 0..10 {
        v.wheel(-1.0);
    }
    assert!(v.zoom() > 0.9);
    v.render(&mut c);
    assert!(near(px(&c, 200.0, 346.0), RED));
    // drag to pan, never past the edge
    v.click(500.0, 300.0, 1000.0);
    v.mouse_move(5000.0, 300.0);
    v.mouse_up();
    let max = (3000.0 * v.zoom() - 960.0) / 2.0;
    assert!((v.pan().0 - max).abs() < 0.5, "{} {max}", v.pan().0);
    v.key(Key::Char('0'));
    assert!((v.zoom() - 0.32).abs() < 0.001 && v.pan() == (0.0, 0.0));
    // double click: actual size and back
    v.click(480.0, 346.0, 2000.0);
    v.mouse_up();
    v.click(480.0, 346.0, 2100.0);
    v.mouse_up();
    assert_eq!(v.zoom(), 1.0);
    v.key(Key::Char('0'));
    // rotate: the red half is now on top
    v.key(Key::Char('r'));
    v.render(&mut c);
    shot(&c, "viewer-rotated.png");
    assert!(near(px(&c, 480.0, 150.0), RED) && near(px(&c, 480.0, 560.0), BLUE), "{:?} {:?}", px(&c, 480.0, 150.0), px(&c, 480.0, 560.0));
    // small pictures are not blown up to fit
    v.show(&p.join("a.png"));
    v.tick(0.0);
    assert_eq!(v.zoom(), 1.0);
    // arrows walk the folder (and wrap)
    let at = |v: &Photos| v.viewer.as_ref().unwrap().files[v.viewer.as_ref().unwrap().index].file_name().unwrap().to_string_lossy().to_string();
    v.key(Key::Right);
    assert_eq!(at(&v), "b.bmp");
    v.key(Key::Left);
    v.key(Key::Left);
    assert_eq!(at(&v), "h.gif", "wraps backwards past the first");
    // the animation plays with its own timing, pauses and steps
    v.tick(0.0);
    let frame = |v: &Photos| v.viewer.as_ref().unwrap().frame;
    assert_eq!((frame(&v), v.tick(10.0)), (0, Some(40.0)));
    v.tick(45.0);
    assert_eq!(frame(&v), 1);
    v.render(&mut c);
    assert!(near(px(&c, 480.0, 346.0), GREEN));
    shot(&c, "viewer-gif.png");
    v.tick(200.0);
    assert_eq!(frame(&v), 2);
    v.key(Key::Space);
    assert_eq!(v.tick(5000.0), None);
    assert_eq!(frame(&v), 2);
    v.key(Key::Char('.'));
    assert_eq!(frame(&v), 0);
    v.key(Key::Char(','));
    assert_eq!(frame(&v), 2);
    // details, full screen, errors, closing
    v.key(Key::Char('i'));
    v.render(&mut c);
    shot(&c, "viewer-info.png");
    v.key(Key::Char('f'));
    assert_eq!(v.requests, [Request::Fullscreen(true)]);
    v.key(Key::Escape);
    v.requests.clear();
    v.show(&p.join("broken.png"));
    v.render(&mut c);
    assert!(matches!(v.viewer.as_ref().unwrap().picture, Some(Err(_))));
    v.key(Key::Escape);
    assert_eq!(v.requests, [Request::Close], "a viewer without a library closes");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn library_browses_folders_and_opens_pictures() {
    let root = fixture("library");
    let mut l = Photos::library(tokens(), glass_photos::default_places(&root));
    l.synchronous = true;
    l.resize(960.0, 640.0);
    let mut c = Canvas::new(960, 640);
    l.render(&mut c);
    shot(&c, "library.png");
    let lib = l.library.as_ref().unwrap();
    assert_eq!(lib.places[0].0, "Pictures");
    assert_eq!(lib.folders.len(), 1);
    let names: Vec<String> = lib.pictures.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect();
    assert_eq!(names, ["a.png", "b.bmp", "big.png", "broken.png", "c.webp", "clear.png", "d.tiff", "e.qoi", "f.tga", "g.jpg", "h.gif"], "pictures only, by name, hidden ones left out");
    let click = |l: &mut Photos, c: &mut Canvas, label: &str| {
        let r: Rect = l.hit(label).unwrap_or_else(|| panic!("no {label}"));
        l.click(r.x + r.w / 2.0, r.y + r.h / 2.0, 10_000.0);
        l.mouse_up();
        l.render(c);
    };
    click(&mut l, &mut c, "tile:0");
    assert!(l.library.as_ref().unwrap().folder.ends_with("Trip"));
    click(&mut l, &mut c, "up");
    assert!(l.library.as_ref().unwrap().folder.ends_with("Pictures"));
    click(&mut l, &mut c, "tile:1");
    assert!(l.viewer.is_some(), "a click opens the picture");
    click(&mut l, &mut c, "back");
    assert!(l.viewer.is_none());
    // keyboard
    l.key(Key::Right);
    l.key(Key::Right);
    l.key(Key::Enter);
    assert!(l.viewer.is_some());
    l.key(Key::Escape);
    assert!(l.viewer.is_none() && l.requests.is_empty());
    // the mouse's side buttons: up and down the folders, out of a picture and back into it
    click(&mut l, &mut c, "tile:0");
    l.side_button(false);
    assert!(l.library.as_ref().unwrap().folder.ends_with("Pictures"));
    l.side_button(true);
    assert!(l.library.as_ref().unwrap().folder.ends_with("Trip"));
    l.side_button(false);
    l.render(&mut c);
    click(&mut l, &mut c, "tile:1");
    l.side_button(false);
    assert!(l.viewer.is_none());
    l.side_button(true);
    assert!(l.viewer.is_some());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn turning_a_picture() {
    let img = two_tone(4, 2, RED, BLUE);
    let pm = tiny_skia::Pixmap::from_vec(img.into_raw(), tiny_skia::IntSize::from_wh(4, 2).unwrap()).unwrap();
    let once = turn(&pm, 1);
    assert_eq!((once.width(), once.height()), (2, 4));
    assert!(once.pixel(0, 0).unwrap().red() > 200 && once.pixel(0, 3).unwrap().blue() > 200);
    assert_eq!(turn(&turn(&once, 1), 2).data(), pm.data(), "four quarter turns are no turn");
}

#[test]
fn thumbnails_arrive_from_the_background() {
    let root = fixture("thumbs");
    let mut l = Photos::library(tokens(), glass_photos::default_places(&root));
    l.resize(960.0, 640.0);
    let mut c = Canvas::new(960, 640);
    assert!(l.render(&mut c), "the first frame does not wait for decoding");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while l.render(&mut c) {
        assert!(std::time::Instant::now() < until, "thumbnails never finished");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // the second tile (after the folder) is a.png: red on the left
    let r = l.hit("tile:1").unwrap();
    assert!(near(px(&c, r.x + 30.0, r.y + r.h / 2.0), RED));
    let _ = std::fs::remove_dir_all(root);
}
