//! Persistent settings. Missing fields fall back to defaults, UNKNOWN fields written by newer versions are kept
//! across saves, values are clamped to sane ranges, and an unreadable file is backed up (never silently destroyed).
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub opaque: bool,
    pub reduced_motion: bool,
    pub accent: usize,
    pub blur: f32,
    pub dock_icon: f32,
    pub dnd: bool,
    /// 0 small, 1 normal, 2 large
    pub text_scale: usize,
    pub high_contrast: bool,
    /// Liquid-glass optics: edge refraction 0..1, chromatic aberration 0..1, bezel width in px.
    pub refraction: f32,
    pub chromatic: f32,
    pub bezel: f32,
    /// Glass tint strength 0..1 (low = clearer glass).
    pub glass_opacity: f32,
    /// Taskbar edge: 0 bottom, 1 left, 2 top, 3 right.
    pub dock_pos: usize,
    /// 24-hour clock instead of 12-hour (AM/PM).
    pub clock_24h: bool,
    /// Show the date under the time in the taskbar.
    pub clock_show_date: bool,
    /// Automatically strengthen the glass tint where the backdrop would make text hard to read (WCAG AA).
    pub legibility: bool,
    /// Applications pinned to the dock, as desktop-file ids. Pins that are not installed are simply not shown.
    pub dock_pins: Vec<String>,
    /// Specular rim strength 0..1.
    pub specular: f32,
    /// 0 = fully frosted interior, 1 = nearly clear glass (the backdrop stays sharp).
    pub clarity: f32,
    /// Colour boost of what is seen through the glass, 0..1 (Apple-style vibrancy).
    pub vibrancy: f32,
    /// Inner edge shadow that gives the glass thickness, 0..1.
    pub depth: f32,
    /// Light direction in degrees (0 = light from the right, 90 = from below, 225 = from the top-left).
    pub light_angle: f32,
    /// Appearance mode: 0 light, 1 dark, 2 automatic (dark between 19:00 and 07:00).
    pub theme: usize,
    /// Dark palette: 0 Midnight, 1 Graphite, 2 Ink (OLED black), 3 Twilight.
    pub dark_style: usize,
    /// Light palette: 0 Daylight, 1 Paper, 2 Mist, 3 Blush.
    pub light_style: usize,
    /// Wallpaper: 0 Silk (follows mode and palette), 1 Aurora (soft colour blobs), 2 Solid (palette colour).
    pub wallpaper: usize,
    /// Which built-in picture when `wallpaper` is 3 (Picture).
    pub wallpaper_pic: usize,
    /// Window frame: corner radius px, border strength 0..1, padding between frame and app content px.
    pub win_radius: f32,
    pub win_border: f32,
    pub win_pad: f32,
    /// Window buttons on the left (macOS-style traffic lights) instead of the right (Windows-style).
    pub win_buttons_left: bool,
    /// Hide the taskbar until the pointer touches its screen edge.
    pub dock_autohide: bool,
    /// Centre the app icons along the taskbar (they never run into the status area).
    pub dock_center: bool,
    /// Taskbar corner radius in px (0 = square).
    pub bar_radius: f32,
    /// UI scale: automatic from the display (times `scale_adjust`), or the fixed `ui_scale` when off.
    /// Show the desktop widgets.
    pub widgets_show: bool,
    /// Number of virtual desktops (1..8).
    pub desktops: usize,
    /// Lock the screen after this many idle minutes (0 = never).
    pub autolock_min: u32,
    pub scale_auto: bool,
    pub ui_scale: f32,
    /// Nudge for the automatic scale (0.7 = 30% smaller .. 1.5 = 50% larger).
    pub scale_adjust: f32,
    /// Title bar height in logical px (24..64).
    pub title_height: f32,
    /// Layout density: 0 compact, 1 comfortable, 2 spacious (title bars, rows, taskbar spacing).
    pub density: usize,
    /// Default web browser as a desktop-file id ("" = first installed browser). Used for every link opened in the session.
    pub default_browser: String,
    /// Fields this version does not know (from a newer version or hand edits): preserved on save.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            opaque: false,
            reduced_motion: false,
            accent: 0,
            blur: 18.0,
            dock_icon: 36.0,
            dnd: false,
            text_scale: 1,
            high_contrast: false,
            refraction: 0.45,
            chromatic: 0.2,
            bezel: 14.0,
            glass_opacity: 0.2,
            dock_pos: 0,
            clock_24h: false,
            clock_show_date: true,
            legibility: true,
            dock_pins: vec!["glass-files.desktop".into()],
            specular: 0.18,
            clarity: 0.55,
            vibrancy: 0.25,
            depth: 0.15,
            light_angle: 225.0,
            theme: 1,
            dark_style: 0,
            light_style: 0,
            wallpaper: 0,
            wallpaper_pic: 8,
            win_radius: 14.0,
            win_border: 0.3,
            win_pad: 4.0,
            default_browser: String::new(),
            density: 1,
            title_height: 38.0,
            widgets_show: true,
            desktops: 4,
            autolock_min: 0,
            scale_auto: true,
            ui_scale: 1.0,
            scale_adjust: 1.0,
            bar_radius: 14.0,
            win_buttons_left: false,
            dock_autohide: false,
            dock_center: false,
            extra: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Whether the dark palette is in effect (automatic mode follows the local clock).
    pub fn is_dark(&self) -> bool {
        match self.theme {
            0 => false,
            1 => true,
            _ => {
                use chrono::Timelike;
                let h = chrono::Local::now().hour();
                !(7..19).contains(&h)
            }
        }
    }
    /// Clamp every value to its valid range (NaN/inf fall back to the default).
    pub fn sanitize(&mut self) {
        let d = Settings::default();
        let fix = |v: f32, lo: f32, hi: f32, dflt: f32| if v.is_finite() { v.clamp(lo, hi) } else { dflt };
        self.desktops = self.desktops.clamp(1, 8);
        self.wallpaper = self.wallpaper.min(3);
        self.wallpaper_pic = self.wallpaper_pic.min(15);
        self.autolock_min = self.autolock_min.min(240);
        self.blur = fix(self.blur, 0.0, 40.0, d.blur);
        self.dock_icon = fix(self.dock_icon, 28.0, 64.0, d.dock_icon);
        self.refraction = fix(self.refraction, 0.0, 1.0, d.refraction);
        self.chromatic = fix(self.chromatic, 0.0, 1.0, d.chromatic);
        self.glass_opacity = fix(self.glass_opacity, 0.0, 1.0, d.glass_opacity);
        self.bezel = fix(self.bezel, 4.0, 32.0, d.bezel);
        self.accent = self.accent.min(3);
        self.text_scale = self.text_scale.min(2);
        self.dock_pos = self.dock_pos.min(3);
        self.specular = fix(self.specular, 0.0, 1.0, d.specular);
        self.clarity = fix(self.clarity, 0.0, 1.0, d.clarity);
        self.vibrancy = fix(self.vibrancy, 0.0, 1.0, d.vibrancy);
        self.depth = fix(self.depth, 0.0, 1.0, d.depth);
        self.light_angle = fix(self.light_angle, 0.0, 360.0, d.light_angle);
        self.theme = self.theme.min(2);
        self.density = self.density.min(2);
        self.ui_scale = fix(self.ui_scale, 0.75, 3.0, d.ui_scale);
        self.scale_adjust = fix(self.scale_adjust, 0.7, 1.5, d.scale_adjust);
        self.title_height = fix(self.title_height, 24.0, 64.0, d.title_height);
        self.dark_style = self.dark_style.min(3);
        self.light_style = self.light_style.min(3);
        self.wallpaper = self.wallpaper.min(2);
        self.win_radius = fix(self.win_radius, 0.0, 32.0, d.win_radius);
        self.bar_radius = fix(self.bar_radius, 0.0, 32.0, d.bar_radius);
        self.win_border = fix(self.win_border, 0.0, 1.0, d.win_border);
        self.win_pad = fix(self.win_pad, 0.0, 14.0, d.win_pad);
        if self.default_browser.len() > 200 || self.default_browser.contains(['/', '\0', '\n']) {
            self.default_browser.clear();
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(d) = std::env::var("GLASS_CONFIG_DIR") {
        return PathBuf::from(d);
    }
    let base = std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| {
        PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config")
    });
    base.join("glass-desktop")
}

/// User data (notes etc.). Override with GLASS_DATA_DIR; defaults to $XDG_DATA_HOME or ~/.local/share.
pub fn data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("GLASS_DATA_DIR") {
        return PathBuf::from(d);
    }
    let base = std::env::var("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|_| {
        PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".local/share")
    });
    base.join("glass-desktop")
}

/// Result of loading: the settings plus a human-readable note when recovery happened.
pub struct Loaded {
    pub settings: Settings,
    pub notice: Option<String>,
}

fn unique_backup(path: &Path, tag: &str) -> PathBuf {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let base = path.with_file_name(format!("{}.{tag}-{secs}", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    let mut p = base.clone();
    let mut n = 2;
    while p.exists() {
        p = PathBuf::from(format!("{}-{n}", base.display()));
        n += 1;
    }
    p
}

impl Settings {
    pub fn path() -> PathBuf {
        config_dir().join("settings.json")
    }
    pub fn load() -> Settings {
        Self::load_checked().settings
    }
    pub fn load_checked() -> Loaded {
        Self::load_checked_in(&config_dir())
    }
    pub fn save(&self) -> std::io::Result<()> {
        self.save_in(&config_dir())
    }
    /// Back up the current file (if any) and start over from the defaults. Returns the backup path.
    pub fn reset_with_backup() -> std::io::Result<Option<PathBuf>> {
        Self::reset_with_backup_in(&config_dir())
    }

    /// Missing file -> defaults. Unreadable/corrupt file -> copied to `settings.json.corrupt-<time>` and defaults used.
    pub fn load_checked_in(dir: &Path) -> Loaded {
        let path = dir.join("settings.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            let notice = if path.exists() { Self::quarantine(&path, "unreadable") } else { None };
            return Loaded { settings: Settings::default(), notice };
        };
        match serde_json::from_str::<Settings>(&text) {
            Ok(mut s) => {
                s.sanitize();
                Loaded { settings: s, notice: None }
            }
            Err(_) => Loaded { settings: Settings::default(), notice: Self::quarantine(&path, "corrupt") },
        }
    }
    fn quarantine(path: &Path, why: &str) -> Option<String> {
        let backup = unique_backup(path, "corrupt");
        match std::fs::copy(path, &backup) {
            Ok(_) => Some(format!("Your settings file was {why}; defaults are in use. The old file was kept as {}", backup.display())),
            Err(e) => Some(format!("Your settings file was {why} and could not be backed up ({e}); defaults are in use.")),
        }
    }
    pub fn save_in(&self, dir: &Path) -> std::io::Result<()> {
        let mut s = self.clone();
        s.sanitize();
        std::fs::create_dir_all(dir)?;
        let p = dir.join("settings.json");
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&s).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, p)
    }
    pub fn reset_with_backup_in(dir: &Path) -> std::io::Result<Option<PathBuf>> {
        let path = dir.join("settings.json");
        if !path.exists() {
            return Ok(None);
        }
        let backup = unique_backup(&path, "bak");
        std::fs::rename(&path, &backup)?;
        Ok(Some(backup))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("glass-settings-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn roundtrip_and_partial() {
        let d = tmpdir("rt");
        let s = Settings { opaque: true, accent: 2, blur: 10.0, ..Default::default() };
        s.save_in(&d).unwrap();
        assert_eq!(Settings::load_checked_in(&d).settings, s);
        // an older file missing newer fields keeps the stored ones and defaults the rest
        std::fs::write(d.join("settings.json"), r#"{"opaque":true}"#).unwrap();
        let l = Settings::load_checked_in(&d);
        assert!(l.settings.opaque && l.settings.accent == 0 && l.notice.is_none());
        assert!(!d.join("settings.json.tmp").exists(), "atomic save leaves no temp file");
    }

    #[test]
    fn corrupt_file_is_backed_up_not_destroyed() {
        let d = tmpdir("corrupt");
        std::fs::write(d.join("settings.json"), "garbage{{").unwrap();
        let l = Settings::load_checked_in(&d);
        assert_eq!(l.settings, Settings::default());
        let note = l.notice.expect("user must be told");
        assert!(note.contains("corrupt") && note.contains("settings.json.corrupt-"), "{note}");
        let backups: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("corrupt-")).collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(backups[0].path()).unwrap(), "garbage{{", "backup is byte-identical");
        // a second corruption in the same second must not overwrite the first backup
        std::fs::write(d.join("settings.json"), "other garbage").unwrap();
        let _ = Settings::load_checked_in(&d);
        let n = std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("corrupt-")).count();
        assert_eq!(n, 2);
    }

    #[test]
    fn unknown_fields_survive_a_save() {
        let d = tmpdir("extra");
        std::fs::write(d.join("settings.json"), r#"{"accent":2,"future_theme":"aurora","profile":{"name":"work","n":[1,2]}}"#).unwrap();
        let s = Settings::load_checked_in(&d).settings;
        assert_eq!(s.accent, 2);
        s.save_in(&d).unwrap();
        let text = std::fs::read_to_string(d.join("settings.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["future_theme"], "aurora");
        assert_eq!(v["profile"]["n"], serde_json::json!([1, 2]));
        assert_eq!(v["accent"], 2);
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let d = tmpdir("clamp");
        std::fs::write(d.join("settings.json"), r#"{"blur":9999,"dock_icon":-5,"accent":99,"text_scale":7,"refraction":3.5,"bezel":0,"dock_pos":5,"glass_opacity":-1}"#).unwrap();
        let s = Settings::load_checked_in(&d).settings;
        assert_eq!((s.blur, s.dock_icon, s.accent, s.text_scale, s.refraction, s.bezel, s.dock_pos, s.glass_opacity), (40.0, 28.0, 3, 2, 1.0, 4.0, 3, 0.0));
        let mut n = Settings { blur: f32::NAN, chromatic: f32::INFINITY, ..Default::default() };
        n.sanitize();
        let dflt = Settings::default();
        assert_eq!((n.blur, n.chromatic), (dflt.blur, dflt.chromatic));
        n.save_in(&d).expect("NaN must never make saving fail");
    }

    #[test]
    fn reset_keeps_a_backup() {
        let d = tmpdir("reset");
        assert_eq!(Settings::reset_with_backup_in(&d).unwrap(), None);
        Settings { accent: 3, ..Default::default() }.save_in(&d).unwrap();
        let b = Settings::reset_with_backup_in(&d).unwrap().expect("backup path");
        assert!(b.exists() && !d.join("settings.json").exists());
        assert_eq!(Settings::load_checked_in(&d).settings, Settings::default());
        assert_eq!(serde_json::from_str::<Settings>(&std::fs::read_to_string(b).unwrap()).unwrap().accent, 3);
    }
}
