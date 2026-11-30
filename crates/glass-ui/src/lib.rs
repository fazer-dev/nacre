//! glass-ui: shared tokens, glass material, text, icons, widgets, animation and settings.
pub mod a11y;
pub mod anim;
pub mod canvas;
pub mod caret;
pub mod display;
pub mod icons;
pub mod input;
pub mod apps;
pub mod brand;
pub mod mime;
pub mod drives;
pub mod dropdown;
pub mod fonts;
pub mod library;
pub mod video;
pub mod settings;
pub mod tokens;
pub mod wallpaper;
pub mod ui;

pub use canvas::{Canvas, Face};
pub mod markdown;
pub mod edit;
pub mod field;
pub mod glyphs;
pub mod shortcuts;
pub mod intl;
pub mod emoji;
pub mod effects;
pub mod art;
pub mod hello;
pub mod sound;
pub mod soundpack;
pub mod picker;
pub mod tailnet;
pub mod cursors;
pub mod wifi;
pub mod presets;

/// The Nacre program `name` beside the running one (the same build), else whatever the PATH finds.
pub fn beside_program(name: &str) -> String {
    let near = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(name))).filter(|e| e.is_file());
    near.map_or_else(|| name.to_string(), |e| e.display().to_string())
}
pub use settings::Settings;
pub use tokens::Tokens;
pub use ui::Ui;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}
