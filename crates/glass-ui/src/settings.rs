//! Persistent settings. Unknown/missing fields fall back to defaults so upgrades keep user values.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
    /// Dock edge: 0 bottom, 1 left.
    pub dock_pos: usize,
}
impl Default for Settings {
    fn default() -> Self {
        Self { opaque: false, reduced_motion: false, accent: 0, blur: 24.0, dock_icon: 52.0, dnd: false, text_scale: 1, high_contrast: false, refraction: 0.6, chromatic: 0.35, bezel: 16.0, glass_opacity: 0.42, dock_pos: 0 }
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

impl Settings {
    pub fn path() -> PathBuf {
        config_dir().join("settings.json")
    }
    pub fn load() -> Settings {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> std::io::Result<()> {
        let p = Self::path();
        std::fs::create_dir_all(p.parent().unwrap())?;
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).unwrap())?;
        std::fs::rename(tmp, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_and_partial() {
        let d = std::env::temp_dir().join(format!("glass-test-{}", std::process::id()));
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &d) };
        let s = Settings { opaque: true, accent: 2, blur: 10.0, ..Default::default() };
        s.save().unwrap();
        assert_eq!(Settings::load(), s);
        // older file missing new fields keeps the stored ones
        std::fs::write(Settings::path(), r#"{"opaque":true}"#).unwrap();
        let l = Settings::load();
        assert!(l.opaque && l.accent == 0);
        // corrupt file falls back to defaults rather than panicking
        std::fs::write(Settings::path(), "garbage").unwrap();
        assert_eq!(Settings::load(), Settings::default());
        let _ = std::fs::remove_dir_all(d);
    }
}
