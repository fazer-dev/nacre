//! Runs the real GPU renderer (on whatever adapter exists; software Vulkan counts for correctness, not for speed).
use glass_gpu::{open_gpu, Renderer, SHADER};
use glass_shell::desktop::{AppKind, Desktop};
use glass_ui::{a11y::contrast, tokens::Tokens, Canvas, Rect, Settings};

fn renderer(size: (u32, u32)) -> Renderer {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let (attempts, chosen) = open_gpu(&instance, None, true);
    for a in &attempts {
        println!("adapter {} [{} / {}]: {}", a.name, a.device_type, a.backend, a.result.as_ref().err().cloned().unwrap_or_default());
    }
    let (gpu, _) = chosen.unwrap_or_else(|| panic!("no usable adapter: {:?}", attempts.iter().map(|a| (&a.name, a.result.as_ref().err())).collect::<Vec<_>>()));
    println!("using {}", gpu.describe());
    Renderer::new(gpu, size)
}

fn save(name: &str, data: &[u8], w: u32, h: u32) {
    if let Ok(dir) = std::env::var("GLASS_GPU_OUT") {
        std::fs::create_dir_all(&dir).ok();
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        pm.data_mut().copy_from_slice(data);
        pm.save_png(std::path::Path::new(&dir).join(name)).unwrap();
    }
}

#[test]
fn shader_validates_without_a_gpu() {
    let module = naga::front::wgsl::parse_str(SHADER).expect("WGSL parses");
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).expect("WGSL validates");
}

fn scene() -> Desktop {
    let mut d = Desktop::new(1280, 800, Settings { reduced_motion: true, ..Default::default() });
    d.open_app(AppKind::Notes);
    d.type_notes_for_screenshot();
    d.open_app(AppKind::Settings);
    d.windows.last_mut().unwrap().page = glass_shell::desktop::P_GLASS;
    d.notify("Notes saved", "Your note was written to disk.");
    d
}

#[test]
fn gpu_frame_matches_the_cpu_frame() {
    let (w, h) = (1280u32, 800u32);
    let mut d = scene();
    let mut cpu = Canvas::new(w, h);
    for _ in 0..4 {
        d.frame(16.0, &mut cpu);
    }
    let mut rec = Canvas::new(w, h);
    rec.begin_recording();
    d.frame(16.0, &mut rec);
    rec.end_layer();
    let layers = std::mem::take(&mut rec.layers);
    println!("{} layers, {} glass ops", layers.len(), layers.iter().flat_map(|l| &l.ops).filter(|o| matches!(o, glass_ui::canvas::Op::Glass(_))).count());
    let mut r = renderer((w, h));
    r.render(d.wallpaper_image(), &layers, None);
    let gpu = r.read_fb();
    save("gpu-frame.png", &gpu, w, h);
    save("cpu-frame.png", cpu.pm.data(), w, h);
    let mad: f64 = gpu.iter().zip(cpu.pm.data()).map(|(a, b)| (*a as i32 - *b as i32).abs() as f64).sum::<f64>() / gpu.len() as f64;
    println!("mean |GPU-CPU| over the full 1280x800 frame = {mad:.2}/255 ({} passes, {} glass ops)", r.stats.passes, r.stats.glass_ops);
    assert!(mad < 7.0, "GPU frame differs too much from the CPU frame: {mad}");
    // the wallpaper far from any window is identical (same source pixels)
    let px = |v: &[u8], x: usize, y: usize| -> [u8; 3] { let i = (y * w as usize + x) * 4; [v[i], v[i + 1], v[i + 2]] };
    for (x, y) in [(40usize, 700usize), (1200, 600), (1100, 400)] {
        let (g, c) = (px(&gpu, x, y), px(cpu.pm.data(), x, y));
        assert!((0..3).all(|k| (g[k] as i32 - c[k] as i32).abs() <= 2), "wallpaper at ({x},{y}): gpu {g:?} cpu {c:?}");
    }
}

#[test]
fn gpu_glass_keeps_text_readable_over_white_per_pixel() {
    let (w, h) = (640u32, 400u32);
    let mut white = tiny_skia::Pixmap::new(w, h).unwrap();
    white.fill(tiny_skia::Color::WHITE);
    for (name, opacity) in [("default", 0.42f32), ("clear", 0.12)] {
        let s = Settings { glass_opacity: opacity, ..Default::default() };
        let t = Tokens::from_settings(&s);
        let mut c = Canvas::new(w, h);
        c.begin_recording();
        c.begin_layer(Rect::new(40.0, 40.0, 400.0, 260.0), 1.0);
        c.glass(Rect::new(60.0, 60.0, 360.0, 220.0), 18.0, &t);
        c.end_layer();
        let mut r = renderer((w, h));
        r.render(&white, &c.layers, None);
        let img = r.read_fb();
        save(&format!("gpu-white-{name}.png"), &img, w, h);
        let text = [t.text_dim[0], t.text_dim[1], t.text_dim[2]];
        let mut worst = f32::MAX;
        for y in (72..268).step_by(4) {
            for x in (72..408).step_by(6) {
                let i = (y * w as usize + x) * 4;
                worst = worst.min(contrast(text, [img[i], img[i + 1], img[i + 2]]));
            }
        }
        println!("{name}: worst text contrast over a white backdrop on the GPU = {worst:.2}:1");
        assert!(worst >= 4.5, "{name}: {worst}");
        // and it is NOT darkened needlessly over a dark backdrop
    }
    let mut dark = tiny_skia::Pixmap::new(w, h).unwrap();
    dark.fill(tiny_skia::Color::from_rgba8(30, 30, 50, 255));
    let t = Tokens::from_settings(&Settings { glass_opacity: 0.12, ..Default::default() });
    let mut c = Canvas::new(w, h);
    c.begin_recording();
    c.begin_layer(Rect::new(40.0, 40.0, 400.0, 260.0), 1.0);
    c.glass(Rect::new(60.0, 60.0, 360.0, 220.0), 18.0, &t);
    c.end_layer();
    let mut r = renderer((w, h));
    r.render(&dark, &c.layers, None);
    let img = r.read_fb();
    let i = (170 * w as usize + 240) * 4;
    // expected: backdrop*(1-a) + tint*a, then the soft top sheen
    let a = t.glass_tint[3] as f32 / 255.0;
    let tinted = 30.0 * (1.0 - a) + 18.0 * a;
    // the shader's sheen: 5.5% white at the top fading out, softened further by clarity (y=170 is half way down)
    let sheen = 0.055 * 0.5 * (0.4 + 0.6 * (1.0 - t.clarity * 0.5));
    let exp = tinted + (255.0 - tinted) * sheen;
    assert!((img[i] as f32 - exp).abs() < 8.0, "dark backdrop keeps the user's clear tint: got {} expected ~{exp}", img[i]);
}

#[test]
fn gpu_timing_harness() {
    // Not a pass/fail speed claim: llvmpipe is a CPU. Prints the numbers the same harness gives on a real GPU.
    let (w, h) = (1280u32, 800u32);
    let mut d = scene();
    let mut rec = Canvas::new(w, h);
    let mut r = renderer((w, h));
    let mut times = vec![];
    for _ in 0..6 {
        rec.begin_recording();
        d.frame(16.0, &mut rec);
        rec.end_layer();
        let layers = std::mem::take(&mut rec.layers);
        let t = std::time::Instant::now();
        r.render(d.wallpaper_image(), &layers, None);
        r.wait_idle();
        times.push(t.elapsed().as_secs_f32() * 1000.0);
    }
    println!("GPU frame times on {}: {:?} ms (first frame includes uploads)", r.gpu.describe(), times.iter().map(|t| (t * 10.0).round() / 10.0).collect::<Vec<_>>());
    assert!(times.iter().all(|t| t.is_finite()));
}

#[test]
fn window_opens_out_of_its_taskbar_icon_on_the_gpu() {
    let (w, h) = (1280u32, 800u32);
    let mut d = Desktop::new(w, h, Settings { reduced_motion: false, ..Default::default() });
    for _ in 0..3 {
        let mut c = Canvas::new(w, h);
        d.frame(16.0, &mut c);
    }
    d.open_app(AppKind::Notes);
    d.type_notes_for_screenshot();
    let icon = {
        let k = d.dock_slots().iter().position(|s| matches!(s, glass_shell::desktop::DockSlot::App(1))).unwrap();
        let r = d.dock_item(k);
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let mut rec = Canvas::new(w, h);
    let mut r = renderer((w, h));
    let mut scales = vec![];
    let mut frames = vec![];
    for f in 0..14 {
        rec.begin_recording();
        d.frame(16.0, &mut rec);
        rec.end_layer();
        let layers = std::mem::take(&mut rec.layers);
        // the Notes window is the layer(s) with a glass op of window size
        let win = layers.iter().find(|l| l.ops.iter().any(|o| matches!(o, glass_ui::canvas::Op::Glass(g) if g.rect.w > 300.0 && g.rect.h > 200.0))).expect("window layer");
        scales.push((win.scale, win.anchor, win.alpha));
        r.render(d.wallpaper_image(), &layers, None);
        if matches!(f, 1 | 3 | 5 | 8 | 13) {
            frames.push(r.read_fb());
        }
    }
    println!("layer scale over time: {:?}", scales.iter().map(|s| (s.0 * 100.0).round() / 100.0).collect::<Vec<_>>());
    assert!(scales[0].0 < 0.5, "starts small: {}", scales[0].0);
    assert!(scales.windows(2).take(8).all(|p| p[1].0 >= p[0].0 - 1e-3), "grows monotonically while opening: {:?}", scales);
    assert!((scales.last().unwrap().0 - 1.0).abs() < 0.03, "ends at full size");
    assert!(((scales[0].1).0 - icon.0).abs() < 1.0 && ((scales[0].1).1 - icon.1).abs() < 1.0, "anchored on the taskbar icon");
    assert!(scales[0].2 < 0.6 && scales.last().unwrap().2 > 0.99, "fades in");
    if let Ok(dir) = std::env::var("GLASS_GPU_OUT") {
        std::fs::create_dir_all(&dir).ok();
        let mut sheet = tiny_skia::Pixmap::new(w * 3 / 2, h / 2 + h / 4).unwrap();
        for (i, fr) in frames.iter().enumerate() {
            let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
            pm.data_mut().copy_from_slice(fr);
            let (cx, cy) = ((i % 3) as i32 * (w as i32 / 2), (i / 3) as i32 * (h as i32 / 4 + 0));
            sheet.draw_pixmap(cx, cy, pm.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::from_scale(0.5, 0.5).post_translate(0.0, 0.0), None);
        }
        let _ = sheet.save_png(std::path::Path::new(&dir).join("open-from-taskbar-sheet.png"));
        for (i, fr) in frames.iter().enumerate() {
            save(&format!("open-frame-{i}.png"), fr, w, h);
        }
    }
}

/// Light mode on the GPU: dark text must stay readable over a *black* backdrop (the shader pushes the tint toward the
/// light palette colour per pixel) and the whole light frame must agree with the CPU renderer.
#[test]
fn gpu_light_mode_matches_cpu_and_keeps_dark_text_readable() {
    let (w, h) = (1280u32, 800u32);
    let mut d = Desktop::new(w, h, Settings { reduced_motion: true, theme: 0, ..Default::default() });
    d.open_app(AppKind::Settings);
    d.windows.last_mut().unwrap().page = glass_shell::desktop::P_APPEARANCE;
    let mut cpu = Canvas::new(w, h);
    for _ in 0..4 {
        d.frame(16.0, &mut cpu);
    }
    let mut rec = Canvas::new(w, h);
    rec.begin_recording();
    d.frame(16.0, &mut rec);
    rec.end_layer();
    let layers = std::mem::take(&mut rec.layers);
    let mut r = renderer((w, h));
    r.render(d.wallpaper_image(), &layers, None);
    let gpu = r.read_fb();
    save("gpu-light.png", &gpu, w, h);
    save("cpu-light.png", cpu.pm.data(), w, h);
    let mad: f64 = gpu.iter().zip(cpu.pm.data()).map(|(a, b)| (*a as i32 - *b as i32).abs() as f64).sum::<f64>() / gpu.len() as f64;
    println!("light mode mean |GPU-CPU| = {mad:.2}/255");
    assert!(mad < 7.0, "light frame differs: {mad}");

    // dark text over a black backdrop
    let (bw, bh) = (640u32, 400u32);
    let black = tiny_skia::Pixmap::new(bw, bh).unwrap(); // transparent black = black
    let mut black_opaque = black.clone();
    for p in black_opaque.data_mut().chunks_exact_mut(4) {
        p.copy_from_slice(&[0, 0, 0, 255]);
    }
    let t = Tokens::from_settings(&Settings { theme: 0, ..Default::default() });
    let mut c = Canvas::new(bw, bh);
    c.begin_recording();
    c.begin_layer(Rect::new(40.0, 40.0, 560.0, 320.0), 1.0);
    c.glass(Rect::new(60.0, 60.0, 520.0, 280.0), 24.0, &t);
    c.end_layer();
    let mut r2 = renderer((bw, bh));
    r2.render(&black_opaque, &c.layers, None);
    let fb = r2.read_fb();
    save("gpu-light-over-black.png", &fb, bw, bh);
    let mut worst = 99.0f32;
    for y in (110..290).step_by(6) {
        for x in (110..530).step_by(6) {
            let i = ((y * bw + x) * 4) as usize;
            worst = worst.min(contrast([t.text_dim[0], t.text_dim[1], t.text_dim[2]], [fb[i], fb[i + 1], fb[i + 2]]));
        }
    }
    println!("worst dim-text contrast over black (light mode, GPU) = {worst:.2}:1");
    assert!(worst >= 4.5, "dark text unreadable over a dark backdrop in light mode: {worst}");
}

/// Glass drawn inside a scrolling area must not spill out of it (it used to scroll right over the title bar).
#[test]
fn glass_and_shadows_stay_inside_their_scrolling_area() {
    let (w, h) = (400u32, 300u32);
    let t = Tokens::from_settings(&Settings::default());
    let mut wall = tiny_skia::Pixmap::new(w, h).unwrap();
    wall.fill(tiny_skia::Color::from_rgba8(30, 160, 90, 255));
    let mut r = renderer((w, h));
    let draw = |clip: bool| {
        let mut c = Canvas::new(w, h);
        c.begin_recording();
        c.begin_layer(Rect::new(0.0, 0.0, w as f32, h as f32), 1.0);
        if clip {
            c.push_clip(Rect::new(40.0, 100.0, 320.0, 150.0));
        }
        // the surface starts above the area, as when a page is scrolled
        let lens = Rect::new(60.0, 20.0, 280.0, 180.0);
        c.soft_shadow(lens, 20.0, 20.0, 1.0);
        c.glass(lens, 20.0, &t);
        if clip {
            c.pop_clip();
        }
        c.end_layer();
        std::mem::take(&mut c.layers)
    };
    r.render(&wall, &draw(false), None);
    let open = r.read_fb();
    r.render(&wall, &draw(true), None);
    let clipped = r.read_fb();
    let px = |v: &[u8], x: usize, y: usize| -> [u8; 3] { let i = (y * w as usize + x) * 4; [v[i], v[i + 1], v[i + 2]] };
    let green = [30u8, 160, 90];
    let same = |a: [u8; 3], b: [u8; 3]| (0..3).all(|k| (a[k] as i32 - b[k] as i32).abs() <= 2);
    assert!(!same(px(&open, 200, 60), green), "without a clip the glass covers this spot");
    for (x, y) in [(200usize, 60usize), (200, 30), (30, 150), (200, 98)] {
        assert!(same(px(&clipped, x, y), green), "({x},{y}) is outside the area but changed: {:?}", px(&clipped, x, y));
    }
    assert!(!same(px(&clipped, 200, 160), green), "inside the area the glass is drawn");
}

/// Frame cost of the parts the processor does (scene drawing into layers) and of the whole GPU frame; run with
/// `cargo test --release -p glass-gpu --test gpu_render -- --ignored frame_cost --nocapture`.
#[test]
#[ignore]
fn frame_cost() {
    for variant in ["all", "no-widgets", "no-hosted", "no-settings", "desktop-only"] {
    let (w, h) = (1280u32, 800u32);
    let mut d = scene();
    if variant != "no-hosted" && variant != "desktop-only" {
    d.add_external(7, "Hosted app");
    d.update_external(7, 900, 600, [40u8, 44, 60, 255].repeat(900 * 600));
    }
    if variant == "no-widgets" || variant == "desktop-only" { d.settings.widgets_show = false; }
    if variant == "no-settings" { d.windows.retain(|w| w.app != AppKind::Settings); }
    if variant == "desktop-only" { d.windows.clear(); }
    let mut c = Canvas::new(w, h);
    for _ in 0..4 {
        d.frame(16.0, &mut c);
    }
    let mut r = renderer((w, h));
    let (mut scene_t, mut gpu_t) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    let n = 200;
    for k in 0..n {
        d.pointer_move(200.0 + (k % 50) as f32 * 12.0, 300.0 + (k % 7) as f32 * 20.0);
        let t = std::time::Instant::now();
        c.begin_recording();
        d.frame(16.0, &mut c);
        c.end_layer();
        let layers = std::mem::take(&mut c.layers);
        scene_t += t.elapsed();
        let t = std::time::Instant::now();
        r.render(d.wallpaper_image(), &layers, None);
        let _ = r.read_fb();
        gpu_t += t.elapsed();
        c.recycle(layers);
    }
    println!("{variant}: per frame over {n}: scene {:.2} ms, GPU send + read back {:.2} ms", scene_t.as_secs_f64() * 1000.0 / n as f64, gpu_t.as_secs_f64() * 1000.0 / n as f64);
    }
}
