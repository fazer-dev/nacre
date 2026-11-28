//! Other scripts and emoji draw with the system's fonts.
use glass_ui::intl::{self, Run};
use glass_ui::{Canvas, Rect};

fn ink(c: &Canvas) -> usize {
    c.pm.data().chunks_exact(4).filter(|p| p[3] > 40).count()
}
fn drawn(s: &str) -> (Canvas, f32) {
    let mut c = Canvas::new(520, 40);
    let w = c.text(6.0, 28.0, s, 20.0, false, [240, 240, 240, 255]);
    (c, w)
}

#[test]
fn many_scripts_and_emoji_are_drawn_not_boxed() {
    if !std::path::Path::new("/usr/share/fonts/noto-cjk").exists() {
        println!("skipped: the CJK fonts are not installed");
        return;
    }
    let (tofu, _) = drawn("\u{E000}\u{E001}");
    for (name, s) in [("Chinese", "中文显示正常"), ("Japanese", "日本語のかな"), ("Korean", "한국어 글자"), ("Arabic", "مرحبا بالعالم"), ("Hebrew", "שלום עולם"), ("Hindi", "नमस्ते दुनिया"), ("Thai", "สวัสดีชาวโลก"), ("Bengali", "ওহে বিশ্ব"), ("Tamil", "வணக்கம்"), ("Georgian", "გამარჯობა"), ("emoji", "😀🎉🚀"), ("mixed", "Files — 文件 😀 abc")] {
        let (c, w) = drawn(s);
        assert!(w > 30.0 && ink(&c) > 150, "{name}: width {w}, ink {}", ink(&c));
        assert_ne!(c.pm.data(), tofu.pm.data(), "{name}");
        let mut m = Canvas::new(1, 1);
        assert!((m.text_width(s, 20.0, false) - w).abs() < 0.01, "{name}: measured and drawn width agree");
    }
    // Arabic letters join: a word is narrower than its letters drawn one by one
    let word = drawn("مرحبا").1;
    let apart: f32 = "مرحبا".chars().map(|ch| drawn(&ch.to_string()).1).sum();
    assert!(word < apart * 0.9, "joined {word} vs separate {apart}");
    // emoji keep their own colours
    let (c, _) = drawn("🍎");
    assert!(c.pm.data().chunks_exact(4).any(|p| p[3] > 200 && p[0] > 150 && p[1] < 90), "a red apple");
    // joined emoji, flags and key caps are one picture each
    let width = |s: &str| drawn(s).1;
    let one = width("😀");
    for s in ["👨‍👩‍👧‍👦", "🇯🇵", "1️⃣", "❤️", "👍🏽"] {
        assert!(width(s) < one * 1.5, "{s}: {} vs {one}", width(s));
    }
    // right-to-left text is laid out right to left, and Latin words in it stay readable
    let r = intl::runs("abc שלום def", |c| c.is_ascii());
    assert!(matches!(&r[0], Run::Own(t) if t.starts_with("abc")) && r.iter().any(|x| matches!(x, Run::Other { rtl: true, .. })) && matches!(r.last(), Some(Run::Own(t)) if t.ends_with("def")), "{r:?}");
    // clipping holds for other scripts and pictures
    let mut c = Canvas::new(200, 40);
    c.push_clip(Rect::new(0.0, 0.0, 20.0, 40.0));
    c.text(0.0, 28.0, "中文中文😀😀", 20.0, false, [255, 255, 255, 255]);
    c.pop_clip();
    assert!(c.pm.data().chunks_exact(4).enumerate().all(|(i, p)| i % 200 < 20 || p[3] == 0));
    if let Ok(dir) = std::env::var("GLASS_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = Canvas::new(760, 330);
        c.fill_rrect(Rect::new(0.0, 0.0, 760.0, 330.0), 0.0, [30, 34, 48, 255]);
        let lines = ["English — Glass reads many languages", "中文：玻璃桌面  日本語：ガラスのデスクトップ", "한국어: 유리 데스크톱", "العربية: مرحبا بالعالم، سطح المكتب", "עברית: שלום עולם", "हिन्दी: नमस्ते दुनिया  বাংলা: ওহে বিশ্ব", "தமிழ்: வணக்கம்  ไทย: สวัสดีชาวโลก", "ქართული: გამარჯობა  Ελληνικά  Русский", "Emoji: 😀 🎉 🚀 ❤️ 👨‍👩‍👧‍👦 🇯🇵 👍🏽 1️⃣ ☕"];
        for (k, l) in lines.iter().enumerate() {
            c.text(20.0, 36.0 + k as f32 * 33.0, l, 20.0, false, [240, 242, 248, 255]);
        }
        c.save_png(&std::path::Path::new(&dir).join("140-languages.png")).unwrap();
    }
}
