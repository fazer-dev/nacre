//! Pictures for the loading screen theme (Plymouth): the mark, the bar, the password box and its dots.
use glass_ui::{Canvas, Rect};
use std::path::Path;

pub fn write(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let save = |name: &str, w: u32, h: u32, draw: &dyn Fn(&mut Canvas)| -> Result<(), String> {
        let mut c = Canvas::new(w, h);
        c.clear();
        draw(&mut c);
        c.save_png(&dir.join(name)).map_err(|e| format!("{name}: {e}"))
    };
    // twice the drawn size, so the script can scale down cleanly on any screen
    save("mark.png", 208, 208, &|c| glass_ui::brand::silhouette(c, Rect::new(12.0, 12.0, 184.0, 184.0), [255, 255, 255, 255]))?;
    save("track.png", 360, 10, &|c| c.fill_rrect(Rect::new(0.0, 0.0, 360.0, 10.0), 5.0, [255, 255, 255, 46]))?;
    save("fill.png", 360, 10, &|c| c.fill_rrect(Rect::new(0.0, 0.0, 360.0, 10.0), 5.0, [255, 255, 255, 235]))?;
    save("entry.png", 560, 76, &|c| {
        c.fill_rrect(Rect::new(0.0, 0.0, 560.0, 76.0), 22.0, [255, 255, 255, 30]);
        c.stroke_rrect(Rect::new(1.0, 1.0, 558.0, 74.0), 21.0, 2.0, [255, 255, 255, 90]);
    })?;
    save("dot.png", 18, 18, &|c| c.fill_circle(9.0, 9.0, 8.0, [255, 255, 255, 240]))?;
    // text is drawn here too, so the theme needs no fonts inside the start-up image
    for (name, text) in [("prompt.png", "Enter your passphrase to unlock this computer"), ("wrong.png", "That passphrase is not right. Try again.")] {
        save(name, 900, 48, &|c| {
            let col = if name == "wrong.png" { [255, 170, 120, 255] } else { [255, 255, 255, 215] };
            let w = c.text_width(text, 28.0, false);
            c.text(450.0 - w / 2.0, 34.0, text, 28.0, false, col);
        })?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    #[test]
    fn every_picture_the_script_names_is_written() {
        let dir = std::env::temp_dir().join(format!("nacre-theme-{}", std::process::id()));
        super::write(&dir).unwrap();
        let script = include_str!("../../../assets/boot/plymouth/nacre.script");
        let mut named = 0;
        for part in script.split("Image(\"").skip(1) {
            let file = part.split('"').next().unwrap();
            assert!(dir.join(file).is_file(), "{file}");
            named += 1;
        }
        assert!(named >= 7, "{named}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
