//! Wallpapers beyond the built-in ones: the library (shipped + your own pictures and videos), automatic and manual cropping,
//! animated wallpapers, the cropper and the "add a picture" browser.
use super::*;
use glass_ui::picker;
use glass_ui::caret::Style;
use glass_ui::library::{self, Entry, Kind};
use glass_ui::video::Player;
use glass_ui::wallpaper::{self, Crop};
use std::path::PathBuf;
use std::sync::Arc;

/// Shapes the cropper can preview.
pub const ASPECTS: [(&str, f32); 6] = [("This screen", 0.0), ("16:9", 16.0 / 9.0), ("16:10", 1.6), ("21:9", 21.0 / 9.0), ("4:3", 4.0 / 3.0), ("9:16", 9.0 / 16.0)];

pub struct CropEditor {
    pub id: String,
    pub name: String,
    pub src: Arc<Pixmap>,
    pub crop: Crop,
    pub aspect: usize,
    drag: Option<(f32, f32, Crop)>,
    /// Where the crop window was drawn last frame (screen coordinates).
    pub win: Rect,
}

pub struct AddPicker {
    pub files: Vec<PathBuf>,
    pub path: String,
    pub msg: Option<String>,
    thumbs: std::collections::HashMap<PathBuf, Option<Arc<Pixmap>>>,
}

pub struct Anim {
    player: Player,
    id: String,
    size: (u32, u32),
    crop: Crop,
    fps: u32,
}

/// Folders searched by "Add a picture".
pub fn picture_dirs() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("GLASS_PICTURE_DIRS") {
        return v.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    }
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    ["Pictures", "Downloads", "Desktop", "Videos", "Pictures/Wallpapers"].iter().map(|d| home.join(d)).collect()
}
/// Pictures and videos in those folders (one level deep), newest first.
pub fn find_pictures(dirs: &[PathBuf], limit: usize) -> Vec<PathBuf> {
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = vec![];
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && library::kind_of(&p).is_some() {
                v.push((e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p));
            }
        }
    }
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|(_, p)| p).take(limit).collect()
}

impl Desktop {
    pub(super) fn ensure_library(&mut self) {
        if !self.library_ready {
            // tests that name their own folders get exactly those
            let dirs = library::dirs();
            self.library = if std::env::var_os("GLASS_WALLPAPER_DIRS").is_some() { library::scan(&dirs) } else { library::all(&dirs) };
            self.library_ready = true;
        }
    }
    pub fn rescan_library(&mut self) {
        self.library_ready = false;
        self.wp_thumbs2.clear();
        self.ensure_library();
    }
    pub fn library_entry(&mut self, id: &str) -> Option<Entry> {
        self.ensure_library();
        let found = self.library.iter().find(|e| e.id == id).cloned();
        // your pictures were once also listed as "pictures/…": a choice saved that way still finds its picture
        let found = found.or_else(|| {
            let mine = format!("mine/{}", id.strip_prefix("pictures/")?);
            self.library.iter().find(|e| e.id == mine).cloned()
        });
        found.or_else(|| library::generated().into_iter().find(|e| e.id == id))
    }
    /// The decoded picture behind a library entry (first frame for a video), kept so a resize does not decode it again.
    fn wp_source(&mut self, e: &Entry) -> Option<Arc<Pixmap>> {
        if let Some((id, pm)) = &self.wp_src {
            if *id == e.id {
                return Some(pm.clone());
            }
        }
        let pm = Arc::new(library::load(&e.path, 4096)?);
        self.wp_src = Some((e.id.clone(), pm.clone()));
        Some(pm)
    }
    /// The crop in effect for a wallpaper on a screen of this shape: yours if you set one, else the smart automatic one.
    pub fn crop_for(&mut self, id: &str, src: &Pixmap, aspect: f32) -> Crop {
        self.settings.wallpaper_crops.get(id).copied().unwrap_or_else(|| wallpaper::auto_crop(src, aspect))
    }
    /// The wallpaper image for the chosen library picture on a `w` x `h` screen (the built-in picture if it is not in the library).
    pub(super) fn wallpaper_picture(&mut self, w: u32, h: u32) -> Pixmap {
        let id = self.shown_wallpaper().1;
        // a generated one is drawn for exactly this screen (unless the user cropped it)
        if !self.settings.wallpaper_crops.contains_key(&id) {
            if let Some(pm) = glass_ui::art::render(&id, w, h) {
                return pm;
            }
        }
        if !id.is_empty() {
            if let Some(e) = self.library_entry(&id) {
                if let Some(src) = self.wp_source(&e) {
                    let crop = self.crop_for(&id, &src, w as f32 / h as f32);
                    return wallpaper::render_crop(&src, w, h, crop);
                }
            }
        }
        wallpaper::picture(w, h, self.settings.wallpaper_pic)
    }
    /// A key that changes when the picture or its crop does.
    pub(super) fn wallpaper_pic_key(&self) -> u64 {
        let (kind, shown) = self.shown_wallpaper();
        if kind != 3 {
            return 0;
        }
        let id = &shown;
        if id.is_empty() {
            return self.settings.wallpaper_pic as u64;
        }
        let mut h: u64 = 1469598103934665603;
        for b in format!("{id}|{:?}|{}", self.settings.wallpaper_crops.get(id), self.library.len()).bytes() {
            h = (h ^ b as u64).wrapping_mul(1099511628211);
        }
        h | 1
    }
    pub fn take_wallpaper_dirty(&mut self) -> bool {
        std::mem::take(&mut self.wallpaper_dirty)
    }

    // ------------------------------------------------------------------ animated wallpapers
    /// Run, pause or stop the animated wallpaper and copy its newest frame into the wallpaper. Returns true while it plays.
    pub(super) fn tick_animated(&mut self, fullscreen: bool) -> bool {
        let want = self.settings.wallpaper == 3 && !self.settings.wallpaper_id.is_empty() && !self.kiosk;
        let entry = if want { let id = self.settings.wallpaper_id.clone(); self.library_entry(&id).filter(|e| e.kind == Kind::Animated) } else { None };
        let Some(e) = entry else {
            self.anim = None;
            return false;
        };
        let (w, h) = self.phys;
        if w == 0 || h == 0 {
            return false;
        }
        let aspect = w as f32 / h as f32;
        let src = self.wp_source(&e);
        let crop = match &src {
            Some(s) => self.crop_for(&e.id, s, aspect),
            None => Crop::default(),
        };
        let fps = self.settings.wallpaper_fps;
        let stale = self.anim.as_ref().is_none_or(|a| a.id != e.id || a.size != (w, h) || a.crop != crop || a.fps != fps);
        if stale {
            self.anim = Player::start(&e.path, w, h, crop, fps).map(|player| Anim { player, id: e.id.clone(), size: (w, h), crop, fps });
        }
        // paused only when no part of the desktop shows (it stays alive behind glass windows and in gaps)
        // slivers at the screen's edges (rounded corners, thin gaps around a maximized window) are not worth decoding for
        let sliver = (self.tokens.radius_window * 0.3).ceil() + self.settings.win_gap_edge.max(self.settings.win_gap_bar).min(8.0) + 1.0;
        let covered = fullscreen || occlusion::covered(self.work_bounds().inset(sliver), &self.opaque_rects());
        let on_battery = self.settings.wallpaper_pause_battery && matches!(self.sys.battery, Some((_, false)));
        let Some(a) = self.anim.as_mut() else { return false };
        // hidden behind windows, locked, or on battery: no decoding
        a.player.set_paused(covered || self.locked || on_battery);
        if let Some(frame) = a.player.take_frame() {
            if !self.locked {
                if let Some(wp) = self.wallpaper.as_mut() {
                    if wp.data().len() == frame.len() {
                        wp.data_mut().copy_from_slice(&frame);
                        self.wallpaper_dirty = true;
                        self.wallpaper_version += 1;
                    }
                }
            }
        }
        !a.player.paused()
    }
    /// Is an animated wallpaper decoding right now? (tests)
    pub fn animated_wallpaper_running(&self) -> bool {
        self.anim.as_ref().is_some_and(|a| !a.player.paused())
    }
    pub fn animated_frames_decoded(&self) -> u64 {
        self.anim.as_ref().map(|a| a.player.frames_decoded()).unwrap_or(0)
    }

    // ------------------------------------------------------------------ picking, adding, removing
    pub fn select_wallpaper(&mut self, id: &str) {
        self.settings.wallpaper = 3;
        self.settings.wallpaper_id = id.to_string();
        self.wp_src = None;
        self.settings_dirty = true;
    }
    /// Copy (or link, for big videos) a picture into your wallpaper folder and choose it.
    pub fn import_wallpaper(&mut self, path: &std::path::Path) -> Result<String, String> {
        if library::kind_of(path).is_none() || !path.is_file() {
            return Err("That file is not a picture or a video".into());
        }
        let dir = library::user_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "wallpaper".into());
        let ext = path.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let mut target = dir.join(format!("{stem}.{ext}"));
        let mut n = 2;
        while target.exists() {
            target = dir.join(format!("{stem}-{n}.{ext}"));
            n += 1;
        }
        let big = std::fs::metadata(path).map(|m| m.len() > 200 * 1024 * 1024).unwrap_or(false);
        if big {
            std::os::unix::fs::symlink(path, &target).map_err(|e| e.to_string())?;
        } else {
            std::fs::copy(path, &target).map_err(|e| e.to_string())?;
        }
        self.rescan_library();
        let id = format!("mine/{}", target.file_name().unwrap().to_string_lossy());
        self.select_wallpaper(&id);
        Ok(id)
    }
    pub fn remove_wallpaper(&mut self, id: &str) {
        if let Some(e) = self.library_entry(id) {
            if !e.builtin {
                let _ = std::fs::remove_file(&e.path);
                self.settings.wallpaper_crops.remove(id);
                if self.settings.wallpaper_id == id {
                    self.settings.wallpaper_id.clear();
                    self.settings.wallpaper_pic = 8;
                }
                self.rescan_library();
            }
        }
    }

    // ------------------------------------------------------------------ the cropper
    pub fn open_cropper(&mut self, id: &str) {
        let Some(e) = self.library_entry(id) else { return };
        let Some(src) = self.wp_source(&e) else {
            self.notify("Cannot open that picture", &e.name);
            return;
        };
        let aspect = self.phys.0 as f32 / self.phys.1.max(1) as f32;
        let crop = self.settings.wallpaper_crops.get(id).copied().unwrap_or_else(|| wallpaper::auto_crop(&src, aspect));
        self.crop_ui = Some(CropEditor { id: id.into(), name: e.name, src, crop, aspect: 0, drag: None, win: Rect::new(0.0, 0.0, 0.0, 0.0) });
        self.launcher_open = false;
        self.qs_open = false;
        self.power_open = false;
    }
    pub fn crop_apply(&mut self) {
        if let Some(c) = self.crop_ui.take() {
            self.settings.wallpaper_crops.insert(c.id, c.crop.clamped());
            self.settings_dirty = true;
        }
    }
    pub fn crop_cancel(&mut self) {
        self.crop_ui = None;
    }
    /// Zoom the cropper (mouse wheel).
    pub(super) fn crop_wheel(&mut self, lines: f32) -> bool {
        if let Some(c) = self.crop_ui.as_mut() {
            c.crop.zoom = (c.crop.zoom * (1.0 - lines * 0.06)).clamp(1.0, 8.0);
            return true;
        }
        false
    }
    pub(super) fn draw_cropper(&mut self, c: &mut Canvas) {
        let Some(ed) = self.crop_ui.as_ref() else { return };
        let (id, name, src, mut crop, aspect_i) = (ed.id.clone(), ed.name.clone(), ed.src.clone(), ed.crop, ed.aspect);
        let mut drag = ed.drag;
        let t = self.tokens.clone();
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 140]);
        let p = self.primary();
        let (cw, chh) = ((p.w - 60.0).min(860.0), (p.h - 60.0).min(620.0));
        let card = Rect::new(p.x + (p.w - cw) / 2.0, p.y + (p.h - chh) / 2.0, cw, chh);
        c.soft_shadow(card, 22.0, 28.0, 0.8);
        c.glass(card, t.rad(22.0), &t);
        c.text(card.x + 26.0, card.y + 38.0, "Crop wallpaper", 19.0, true, t.text);
        let nm = c.ellipsize(&name, 13.0, false, card.w - 60.0);
        c.text(card.x + 26.0, card.y + 58.0, &nm, 13.0, false, t.text_dim);
        // the picture, fitted into its area
        let area = Rect::new(card.x + 26.0, card.y + 72.0, card.w - 52.0, card.h - 72.0 - 160.0);
        let (iw, ih) = (src.width() as f32, src.height() as f32);
        let s = (area.w / iw).min(area.h / ih);
        let ir = Rect::new(area.x + (area.w - iw * s) / 2.0, area.y + (area.h - ih * s) / 2.0, iw * s, ih * s);
        c.draw_image_k(ir.x, ir.y, &src, ir.w * c.scale() / iw, 8.0);
        let aspect = if ASPECTS[aspect_i].1 > 0.0 { ASPECTS[aspect_i].1 } else { self.phys.0 as f32 / self.phys.1.max(1) as f32 };
        let (x, y, w, h) = wallpaper::crop_rect(iw, ih, aspect, crop);
        let win = Rect::new(ir.x + x * s, ir.y + y * s, w * s, h * s);
        // everything outside the window is dimmed
        for r in [Rect::new(ir.x, ir.y, ir.w, win.y - ir.y), Rect::new(ir.x, win.bottom(), ir.w, ir.bottom() - win.bottom()), Rect::new(ir.x, win.y, win.x - ir.x, win.h), Rect::new(win.right(), win.y, ir.right() - win.right(), win.h)] {
            if r.w > 0.5 && r.h > 0.5 {
                c.fill_rrect(r, 0.0, [0, 0, 0, 150]);
            }
        }
        c.stroke_rrect(win.inset(0.5), 3.0, 2.0, [255, 255, 255, 240]);
        for k in 1..3 {
            let f = k as f32 / 3.0;
            c.line(win.x + win.w * f, win.y, win.x + win.w * f, win.bottom(), 1.0, [255, 255, 255, 70]);
            c.line(win.x, win.y + win.h * f, win.right(), win.y + win.h * f, 1.0, [255, 255, 255, 70]);
        }
        for (hx, hy) in [(win.x, win.y), (win.right(), win.y), (win.x, win.bottom()), (win.right(), win.bottom())] {
            c.fill_circle(hx, hy, 4.5, [255, 255, 255, 255]);
        }
        // dragging the window moves the crop
        let (mx, my) = (self.ui.mx, self.ui.my);
        if self.ui.clicked && win.contains(mx, my) {
            drag = Some((mx, my, crop));
            self.ui.clicked = false;
        }
        if let Some((sx, sy, start)) = drag {
            if self.ui.down {
                crop = Crop { cx: start.cx + (mx - sx) / ir.w, cy: start.cy + (my - sy) / ir.h, zoom: crop.zoom }.clamped();
                // keep the window inside the picture
                let (nx, ny, nw, nh) = wallpaper::crop_rect(iw, ih, aspect, crop);
                crop.cx = (nx + nw / 2.0) / iw;
                crop.cy = (ny + nh / 2.0) / ih;
            } else {
                drag = None;
            }
        }
        // controls
        let cy0 = card.bottom() - 146.0;
        let zr = Rect::new(card.x + 110.0, cy0 + 14.0, 300.0, 10.0);
        c.text(card.x + 26.0, cy0 + 24.0, "Zoom", 13.0, false, t.text_dim);
        crop.zoom = self.ui.slider(c, &t, 9820, zr, crop.zoom, 1.0, 6.0);
        let zl = format!("{:.1}×", crop.zoom);
        c.text(zr.right() + 14.0, cy0 + 24.0, &zl, 13.0, true, t.text);
        // preview shape
        c.text(card.x + 26.0, cy0 + 64.0, "Shape", 13.0, false, t.text_dim);
        let mut x = card.x + 110.0;
        let mut new_aspect = aspect_i;
        for (i, (label, _)) in ASPECTS.iter().enumerate() {
            let bw = c.text_width(label, 12.5, true) + 24.0;
            let b = Rect::new(x, cy0 + 46.0, bw, 30.0);
            if self.ui.button(c, &t, 9830 + i as u32, b, label, i == aspect_i) {
                new_aspect = i;
            }
            x += bw + 6.0;
        }
        // buttons
        let by = card.bottom() - 52.0;
        let mut done = None;
        for (i, (label, primary)) in [("Automatic", false), ("Reset", false), ("Cancel", false), ("Save", true)].iter().enumerate() {
            let bw = if i == 0 { 112.0 } else { 90.0 };
            let bx = if i < 2 { card.x + 26.0 + i as f32 * 120.0 } else { card.right() - 26.0 - (4 - i) as f32 * 98.0 };
            let b = Rect::new(bx, by, bw, 36.0);
            self.reg_crop(&format!("crop {}", label.to_lowercase()), b);
            if self.ui.button(c, &t, 9810 + i as u32, b, label, *primary) {
                done = Some(i);
            }
        }
        if let Some(ed) = self.crop_ui.as_mut() {
            ed.crop = crop;
            ed.drag = drag;
            ed.aspect = new_aspect;
            ed.win = win;
        }
        match done {
            Some(0) => {
                // forget the manual crop: the automatic one is used again
                self.settings.wallpaper_crops.remove(&id);
                self.settings_dirty = true;
                self.crop_ui = None;
            }
            Some(1) => {
                if let Some(ed) = self.crop_ui.as_mut() {
                    ed.crop = Crop::default();
                }
            }
            Some(2) => self.crop_ui = None,
            Some(_) => self.crop_apply(),
            None => {}
        }
        self.settings_busy = true;
    }
    pub(super) fn reg_crop(&mut self, label: &str, r: Rect) {
        self.polkit_rects_extra.retain(|(l, _)| l != label);
        self.polkit_rects_extra.push((label.to_string(), r));
    }
    pub fn crop_rect_of(&self, label: &str) -> Option<Rect> {
        self.polkit_rects_extra.iter().find(|(l, _)| l == label).map(|(_, r)| *r)
    }

    // ------------------------------------------------------------------ add a picture
    pub fn open_add_picker(&mut self) {
        let files = find_pictures(&picture_dirs(), 36);
        self.add_ui = Some(AddPicker { files, path: String::new(), msg: None, thumbs: Default::default() });
    }
    pub(super) fn add_key_text(&mut self, s: &str) {
        for (n, line) in s.split(['\n', '\r']).enumerate() {
            if n > 0 {
                return self.add_submit_path();
            }
            let Some(a) = self.add_ui.as_mut() else { return };
            if line.is_empty() {
                continue;
            }
            a.msg = None;
            let mut path = std::mem::take(&mut a.path);
            self.caret("wallpaper path").insert(&mut path, line, 1024);
            if let Some(a) = self.add_ui.as_mut() {
                a.path = path;
            }
        }
    }
    pub(super) fn add_key_backspace(&mut self) {
        self.add_edit(glass_ui::edit::Key::Backspace, Default::default());
    }
    pub(super) fn add_edit(&mut self, key: glass_ui::edit::Key, m: glass_ui::edit::Mods) {
        let Some(a) = self.add_ui.as_mut() else { return };
        let mut path = std::mem::take(&mut a.path);
        let o = self.caret("wallpaper path").key(&mut path, key, m, 1024, false);
        if let Some(a) = self.add_ui.as_mut() {
            a.path = path;
        }
        self.clipboard_of(o);
    }
    pub fn add_submit_path(&mut self) {
        let Some(a) = self.add_ui.as_ref() else { return };
        let p = PathBuf::from(a.path.trim().trim_matches('"').replace("~/", &format!("{}/", std::env::var("HOME").unwrap_or_default())));
        self.add_pick(&p);
    }
    pub(super) fn add_pick(&mut self, p: &std::path::Path) {
        match self.import_wallpaper(p) {
            Ok(id) => {
                self.add_ui = None;
                self.open_cropper(&id);
            }
            Err(e) => {
                if let Some(a) = self.add_ui.as_mut() {
                    a.msg = Some(e);
                }
            }
        }
    }
    pub(super) fn draw_add_picker(&mut self, c: &mut Canvas) {
        let Some(a) = self.add_ui.as_ref() else { return };
        let (files, path, msg) = (a.files.clone(), a.path.clone(), a.msg.clone());
        let t = self.tokens.clone();
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 140]);
        let p = self.primary();
        let (cw, chh) = ((p.w - 60.0).min(800.0), (p.h - 60.0).min(600.0));
        let card = Rect::new(p.x + (p.w - cw) / 2.0, p.y + (p.h - chh) / 2.0, cw, chh);
        c.soft_shadow(card, 22.0, 28.0, 0.8);
        c.glass(card, t.rad(22.0), &t);
        c.text(card.x + 26.0, card.y + 38.0, "Add a wallpaper", 19.0, true, t.text);
        c.text(card.x + 26.0, card.y + 58.0, "Choose from your folders, browse for a file, or type its path", 13.0, false, t.text_dim);
        // path field + Browse + Add
        let field = Rect::new(card.x + 26.0, card.y + 74.0, card.w - 52.0 - 196.0, 36.0);
        c.fill_rrect(field, 10.0, if t.opaque { t.opaque_field } else { t.wash(22) });
        c.stroke_rrect(field.inset(0.5), 10.0, 2.0, t.accent);
        let mut words = path.clone();
        let area = Rect::new(field.x + 12.0, field.y, field.w - 24.0, field.h);
        // its typing arrives through `add_key_text`
        self.line_box(c, "wallpaper path", field, area, &mut words, true, 1024, Style::new(&t, 14.0, "/path/to/picture.jpg  or  ~/Videos/loop.mp4"));
        let browse = Rect::new(field.right() + 10.0, field.y, 90.0, 36.0);
        self.reg_crop("add browse", browse);
        if self.ui.button(c, &t, 9849, browse, "Browse…", false) {
            let r = picker::Request::open("Choose a picture or video").with_filter("Pictures and videos", &["image/*", "video/*"]).with_filter("All files", &["*"]).from_typed(&path);
            // the dialog covers the screen: it steps aside while the picker is open
            if self.browse_for(boxes::Asked::Wallpaper, r) {
                self.add_ui = None;
            }
            return;
        }
        let addb = Rect::new(browse.right() + 10.0, field.y, 86.0, 36.0);
        self.reg_crop("add path", addb);
        if self.ui.button(c, &t, 9850, addb, "Add", true) {
            self.add_submit_path();
            return;
        }
        if let Some(m) = &msg {
            c.text(card.x + 26.0, card.y + 128.0, m, 13.0, false, t.danger);
        }
        // thumbnails of what is in your folders
        let (cols, gap) = (6usize, 10.0f32);
        let tw = ((card.w - 52.0 - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let th = (tw * 9.0 / 16.0).floor();
        let top = card.y + 140.0;
        if files.is_empty() {
            c.text(card.x + 26.0, top + 30.0, "No pictures found in Pictures, Downloads, Desktop or Videos.", 14.0, false, t.text_dim);
        }
        let mut picked: Option<PathBuf> = None;
        let mut budget = 3;
        for (i, f) in files.iter().enumerate() {
            let (col, row) = (i % cols, i / cols);
            let r = Rect::new(card.x + 26.0 + col as f32 * (tw + gap), top + row as f32 * (th + gap + 18.0), tw, th);
            if r.bottom() + 18.0 > card.bottom() - 16.0 {
                break;
            }
            let have = self.add_ui.as_ref().and_then(|a| a.thumbs.get(f).cloned());
            let thumb = match have {
                Some(t) => t,
                None if budget > 0 => {
                    budget -= 1;
                    let pm = library::thumbnail(f, (tw * 2.0) as u32, (th * 2.0) as u32).map(Arc::new);
                    if let Some(a) = self.add_ui.as_mut() {
                        a.thumbs.insert(f.clone(), pm.clone());
                    }
                    pm
                }
                None => None,
            };
            match &thumb {
                Some(pm) => c.draw_image_k(r.x, r.y, pm, tw * c.scale() / pm.width() as f32, 8.0),
                None => c.fill_rrect(r, 8.0, t.wash(20)),
            }
            let hov = r.contains(self.ui.mx, self.ui.my);
            if hov {
                c.stroke_rrect(r.inset(-1.0), 9.0, 2.0, t.accent);
            }
            let name = c.ellipsize(&f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), 11.0, false, tw);
            c.text(r.x, r.bottom() + 14.0, &name, 11.0, false, t.text_dim);
            self.reg_crop(&format!("add file:{}", f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()), r);
            if hov && self.ui.clicked {
                picked = Some(f.clone());
                self.ui.clicked = false;
            }
        }
        let cancel = Rect::new(card.right() - 26.0 - 90.0, card.bottom() - 52.0, 90.0, 36.0);
        if files.len() > 18 {
            // (the list is long; Cancel stays reachable at the bottom)
        }
        self.reg_crop("add cancel", cancel);
        if self.ui.button(c, &t, 9851, cancel, "Cancel", false) {
            self.add_ui = None;
            return;
        }
        if let Some(p) = picked {
            self.add_pick(&p);
        }
        self.settings_busy = true;
    }
}
