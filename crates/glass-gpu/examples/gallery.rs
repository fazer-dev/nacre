//! Renders the glass material with each option at several values (GPU renderer) into one PNG.
//!   cargo run --release -p glass-gpu --example gallery -- out.png [--software]
use glass_gpu::{open_gpu, Renderer};
use glass_ui::{tokens::Tokens, Canvas, Rect, Settings};

fn backdrop(w: u32, h: u32) -> tiny_skia::Pixmap {
    let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(22, 26, 70, 255));
    let mut c = Canvas::new(w, h);
    for k in 0..90 {
        let (x, y) = ((k * 47 % w as i32) as f32, (k * 83 % h as i32) as f32);
        let col = [[64, 156, 255, 255], [255, 110, 170, 255], [255, 200, 80, 255], [90, 220, 170, 255]][k as usize % 4];
        c.fill_circle(x, y, 14.0 + (k % 5) as f32 * 4.0, col);
        c.line(x - 30.0, y + 30.0, x + 30.0, y - 30.0, 3.0, [255, 255, 255, 200]);
    }
    pm.draw_pixmap(0, 0, c.pm.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
    pm
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).cloned().unwrap_or_else(|| "gallery.png".into());
    let software = args.iter().any(|a| a == "--software");
    let (w, h) = (1280u32, 1300u32);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let (attempts, chosen) = open_gpu(&instance, None, software);
    let Some((gpu, _)) = chosen else {
        eprintln!("no usable GPU adapter: {:?}", attempts.iter().map(|a| (&a.name, a.result.as_ref().err())).collect::<Vec<_>>());
        std::process::exit(1);
    };
    println!("GPU: {}", gpu.describe());
    let mut r = Renderer::new(gpu, (w, h));
    let bg = backdrop(w, h);
    let mut c = Canvas::new(w, h);
    c.begin_recording();
    c.begin_layer(Rect::new(0.0, 0.0, w as f32, h as f32), 1.0);
    // (label, settings tweak) rows of 3 variants
    type Tweak = fn(&mut Settings, f32);
    let rows: [(&str, [f32; 3], Tweak); 8] = [
        ("Clarity", [0.0, 0.6, 1.0], |s, v| s.clarity = v),
        ("Vibrancy", [0.0, 0.4, 1.0], |s, v| s.vibrancy = v),
        ("Depth", [0.0, 0.4, 1.0], |s, v| s.depth = v),
        ("Refraction", [0.0, 0.5, 1.0], |s, v| s.refraction = v),
        ("Chromatic aberration", [0.0, 0.5, 1.0], |s, v| s.chromatic = v),
        ("Frost (blur px)", [0.0, 14.0, 40.0], |s, v| s.blur = v),
        ("Light direction", [45.0, 225.0, 315.0], |s, v| s.light_angle = v),
        ("Specular highlight", [0.0, 0.5, 1.0], |s, v| s.specular = v),
    ];
    let t0 = Tokens::from_settings(&Settings::default());
    for (ri, (name, vals, tweak)) in rows.iter().enumerate() {
        for (ci, v) in vals.iter().enumerate() {
            let mut s = Settings::default();
            tweak(&mut s, *v);
            let t = Tokens::from_settings(&s);
            let rect = Rect::new(36.0 + ci as f32 * 410.0, 28.0 + ri as f32 * 158.0, 380.0, 128.0);
            c.glass(rect, 28.0, &t);
            c.text(rect.x + 22.0, rect.y + 54.0, name, 18.0, true, t0.text);
            c.text(rect.x + 22.0, rect.y + 84.0, &format!("{v}"), 16.0, false, t0.text_dim);
        }
    }
    c.end_layer();
    let t = std::time::Instant::now();
    r.render(&bg, &c.layers, None);
    r.wait_idle();
    println!("rendered {} glass ops in {:.1} ms (first frame, includes uploads)", r.stats.glass_ops, t.elapsed().as_secs_f32() * 1000.0);
    let data = r.read_fb();
    let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
    pm.data_mut().copy_from_slice(&data);
    pm.save_png(&out).unwrap();
    println!("wrote {out}");
}
