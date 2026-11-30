//! Settings > Mouse & Touchpad > Pointer: the pointer theme and size, and installing packs (XCursor, as KDE's are).
use super::settings_ui::row_h;
use super::*;
use glass_ui::{cursors, picker};
use std::sync::Arc;

#[derive(Default)]
pub struct CursorUi {
    themes: Option<Vec<cursors::Theme>>,
    pub message: Option<(String, bool)>,
    /// Pictures of the chosen theme's arrow, hand and text bar.
    preview: Option<(String, Vec<Arc<Pixmap>>)>,
}

impl Desktop {
    pub fn install_cursor_pack(&mut self, file: &std::path::Path) {
        self.cursor_ui.message = Some(match cursors::install(file) {
            Ok(names) => {
                self.settings.cursor_theme = names[0].clone();
                self.settings_dirty = true;
                (format!("Installed {}.", names.join(", ")), false)
            }
            Err(e) => (e, true),
        });
        (self.cursor_ui.themes, self.cursor_ui.preview) = (None, None);
    }
    pub(super) fn cursor_section(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let themes = self.cursor_ui.themes.get_or_insert_with(cursors::themes).clone();
        self.caption(c, "Pointer");
        let chosen = themes.iter().position(|x| x.id == self.settings.cursor_theme);
        let own = chosen.is_some_and(|i| themes[i].own);
        self.card(c, row_h() * if own { 5.0 } else { 4.0 });
        let mut names = vec!["Nacre".to_string()];
        names.extend(themes.iter().map(|x| x.name.clone()));
        if let Some(k) = self.row_dropdown(c, "Pointer theme", "XCursor packs, including KDE's", names, chosen.map_or(0, |i| i + 1)) {
            self.settings.cursor_theme = if k == 0 { String::new() } else { themes[k - 1].id.clone() };
            self.settings_dirty = true;
        }
        const SIZES: [u32; 4] = [24, 32, 48, 64];
        let at = SIZES.iter().position(|&s| s >= self.settings.cursor_size).unwrap_or(3);
        if let Some(k) = self.row_segmented(c, "Pointer size", "", &["Normal", "Large", "Larger", "Huge"], at) {
            self.settings.cursor_size = SIZES[k];
            self.settings_dirty = true;
        }
        let r = self.row_begin(c, "Preview", "", row_h());
        let id = self.settings.cursor_theme.clone();
        let shown = if id.is_empty() { "Adwaita".to_string() } else { id };
        if self.cursor_ui.preview.as_ref().is_none_or(|p| p.0 != shown) {
            let pictures = ["default", "pointer", "text", "grabbing", "wait"].iter().filter_map(|s| {
                let f = cursors::load(&shown, s, 32)?.into_iter().next()?;
                let mut pm = Pixmap::new(f.w, f.h)?;
                pm.data_mut().copy_from_slice(&f.rgba);
                Some(Arc::new(pm))
            }).collect();
            self.cursor_ui.preview = Some((shown, pictures));
        }
        if let Some((_, pictures)) = self.cursor_ui.preview.clone() {
            for (k, pm) in pictures.iter().rev().enumerate() {
                let k_ = 32.0 / pm.width().max(pm.height()) as f32 * c.scale();
                c.draw_image_k(r.right() - 16.0 - 40.0 * (k as f32 + 1.0), r.y + (r.h - 32.0) / 2.0, pm, k_, 0.0);
            }
        }
        if self.row_button(c, "Install a cursor pack", "A .tar.gz, .tar.xz or .zip, as from the KDE store", "Choose…", false) {
            let r = picker::Request::open("Choose a cursor pack").with_filter("Cursor packs", &["*.tar.gz", "*.tar.xz", "*.tar.bz2", "*.zip", "*.tgz"]).with_filter("All files", &["*"]);
            self.browse_for(boxes::Asked::CursorPack, r);
        }
        if own && self.row_button(c, "Remove this pack", "Only packs you installed", "Remove", false) {
            self.cursor_ui.message = cursors::remove(&self.settings.cursor_theme).err().map(|e| (e, true));
            self.settings.cursor_theme.clear();
            self.settings_dirty = true;
            (self.cursor_ui.themes, self.cursor_ui.preview) = (None, None);
        }
        if let Some((m, bad)) = self.cursor_ui.message.clone() {
            let m = c.ellipsize(&m, 12.5, false, self.sp.w - 8.0);
            c.text(self.sp.x + 4.0, self.sp.y + 12.0, &m, 12.5, false, if bad { t.danger } else { t.text });
            self.sp.y += 26.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_pointer_changes_over_controls_and_bare_wallpaper_needs_no_redraw() {
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", std::env::temp_dir().join(format!("nacre-ptr-{}", std::process::id()))) };
        let mut d = Desktop::new(1280, 800, Settings { reduced_motion: true, widgets_show: false, ..Default::default() });
        let mut c = Canvas::new(1280, 800);
        let run = |d: &mut Desktop, c: &mut Canvas| (0..6).for_each(|_| {
            d.frame(40.0, c);
        });
        run(&mut d, &mut c);
        assert_eq!(d.cursor_shape(&c, 640.0, 300.0), "default");
        assert!(d.pointer_over_nothing((500.0, 300.0), (640.0, 320.0)));
        let bar = d.dock_item(0);
        assert_eq!(d.cursor_shape(&c, bar.x + bar.w / 2.0, bar.y + bar.h / 2.0), "pointer");
        assert!(!d.pointer_over_nothing((500.0, 300.0), (bar.x + 4.0, bar.y + 4.0)));
        d.open_settings_page(P_MOUSE);
        run(&mut d, &mut c);
        run(&mut d, &mut c);
        let r = d.srect("Pointer size:Large").expect("the size row");
        assert_eq!(d.cursor_shape(&c, r.x + r.w / 2.0, r.y + r.h / 2.0), "pointer");
        assert!(!d.pointer_over_nothing((r.x, r.y), (r.x + 2.0, r.y)));
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            c.save_png(&std::path::Path::new(&shots).join("pointer-settings.png")).unwrap();
        }
    }
}
