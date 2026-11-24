//! Design tokens. Every visual constant used by shell and apps lives here.
use crate::settings::Settings;

pub type Rgba = [u8; 4];

static DENSITY_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f800000); // 1.0
/// Layout density factor (Compact 0.86, Comfortable 1.0, Spacious 1.18): scales title bars, rows, taskbar spacing.
pub fn density() -> f32 {
    f32::from_bits(DENSITY_BITS.load(std::sync::atomic::Ordering::Relaxed))
}
static TITLE_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x42180000); // 38.0
/// Base title bar height in logical px (a setting); multiplied by the density.
pub fn title_base() -> f32 {
    f32::from_bits(TITLE_BITS.load(std::sync::atomic::Ordering::Relaxed))
}
pub fn set_title_base(px: f32) {
    TITLE_BITS.store(px.clamp(24.0, 64.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}
pub fn set_density(level: usize) {
    let k = [0.86f32, 1.0, 1.18][level.min(2)];
    DENSITY_BITS.store(k.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

#[derive(Clone, Debug)]
pub struct Tokens {
    pub radius_window: f32,
    /// Taskbar corner radius.
    pub radius_bar: f32,
    pub radius_control: f32,
    pub blur_radius: f32,
    pub glass_tint: Rgba,
    pub glass_border_hi: Rgba,
    pub glass_border_lo: Rgba,
    pub opaque_surface: Rgba,
    pub text: Rgba,
    pub text_dim: Rgba,
    pub accent: Rgba,
    pub accent_text: Rgba,
    pub control_fill: Rgba,
    pub control_hover: Rgba,
    pub danger: Rgba,
    pub opaque: bool,
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub legibility: bool,
    /// Specular rim strength 0..1 and light direction in degrees (0 = from the right, 90 = from below, 225 = top-left).
    pub specular: f32,
    pub clarity: f32,
    pub vibrancy: f32,
    pub depth: f32,
    pub light_angle: f32,
    pub refraction: f32,
    pub chromatic: f32,
    pub bezel: f32,
    pub anim_ms: f32,
    /// Dark palette in effect (false = light). `ink` is the colour overlays are made of: white on dark, black on light.
    pub dark: bool,
    pub ink: [u8; 3],
    pub win_border: f32,
    pub win_pad: f32,
}

/// Colour glass-aware apps paint their background with when they want the glass to show through (see the shell).
pub const GLASS_KEY: [u8; 3] = [1, 2, 3];
pub const DARK_STYLES: [&str; 4] = ["Midnight", "Graphite", "Ink", "Twilight"];
pub const LIGHT_STYLES: [&str; 4] = ["Daylight", "Paper", "Mist", "Blush"];
/// (glass tint rgb, solid surface rgb) per palette.
const DARK_TINTS: [([u8; 3], [u8; 3]); 4] = [([18, 24, 40], [30, 34, 46]), ([28, 28, 31], [40, 40, 44]), ([4, 4, 7], [15, 15, 18]), ([32, 18, 50], [42, 31, 62])];
const LIGHT_TINTS: [([u8; 3], [u8; 3]); 4] = [([244, 247, 252], [247, 249, 252]), ([250, 246, 238], [252, 249, 243]), ([234, 241, 242], [239, 245, 246]), ([252, 240, 245], [253, 245, 248])];

pub const ACCENTS: [(&str, Rgba); 4] = [
    ("Azure", [64, 156, 255, 255]),
    ("Violet", [150, 110, 255, 255]),
    ("Mint", [52, 199, 160, 255]),
    ("Amber", [255, 176, 64, 255]),
];

impl Tokens {
    /// A panel/menu radius designed for the default window radius (14), scaled to the user's corner setting.
    pub fn rad(&self, base: f32) -> f32 {
        (base * self.radius_window / 14.0).clamp(0.0, 34.0)
    }
    /// An overlay of the theme's ink (white on dark, black on light) with alpha `a` as authored for dark mode;
    /// light mode uses roughly half the strength so washes stay gentle.
    pub fn wash(&self, a: u8) -> Rgba {
        let k = if self.dark { 1.0 } else { 0.5 };
        [self.ink[0], self.ink[1], self.ink[2], (a as f32 * k) as u8]
    }
    pub fn from_settings(s: &Settings) -> Tokens {
        let accent = ACCENTS[s.accent.min(ACCENTS.len() - 1)].1;
        let hc = s.high_contrast;
        let dark = s.is_dark();
        let (tint, surface) = if dark { DARK_TINTS[s.dark_style.min(3)] } else { LIGHT_TINTS[s.light_style.min(3)] };
        let ink: [u8; 3] = if dark { [255, 255, 255] } else { [14, 20, 34] };
        let bs = s.win_border.clamp(0.0, 1.0);
        Tokens {
            radius_window: s.win_radius.clamp(0.0, 32.0),
            radius_bar: s.bar_radius.clamp(0.0, 32.0),
            radius_control: 9.0,
            blur_radius: s.blur,
            // Tint is dark-leaning to keep white text above 4.5:1 contrast on bright wallpaper.
            glass_tint: match (hc, dark) {
                (true, true) => [6, 8, 16, 238],
                (true, false) => [255, 255, 255, 240],
                _ => [tint[0], tint[1], tint[2], (40.0 + 190.0 * s.glass_opacity.clamp(0.0, 1.0)) as u8],
            },
            glass_border_hi: if hc { [255, 255, 255, 255] } else { [255, 255, 255, (220.0 * bs) as u8] },
            glass_border_lo: if hc { [255, 255, 255, 200] } else { [255, 255, 255, (56.0 * bs) as u8] },
            opaque_surface: [surface[0], surface[1], surface[2], 255],
            text: match (hc, dark) {
                (true, true) => [255, 255, 255, 255],
                (true, false) => [0, 0, 0, 255],
                (false, true) => [244, 247, 252, 255],
                (false, false) => [22, 27, 38, 255],
            },
            text_dim: match (hc, dark) {
                (true, true) => [232, 236, 244, 255],
                (true, false) => [24, 28, 40, 255],
                (false, true) => [190, 198, 214, 255],
                (false, false) => [78, 86, 104, 255],
            },
            accent,
            accent_text: [8, 14, 28, 255],
            control_fill: [ink[0], ink[1], ink[2], if dark { 34 } else { 20 }],
            control_hover: [ink[0], ink[1], ink[2], if dark { 62 } else { 38 }],
            danger: [255, 95, 96, 255],
            opaque: s.opaque,
            reduced_motion: s.reduced_motion,
            high_contrast: hc,
            legibility: s.legibility,
            specular: s.specular.clamp(0.0, 1.0),
            clarity: s.clarity.clamp(0.0, 1.0),
            vibrancy: s.vibrancy.clamp(0.0, 1.0),
            depth: s.depth.clamp(0.0, 1.0),
            light_angle: s.light_angle,
            // Optics are bypassed in opaque and high-contrast modes (legibility first).
            refraction: if hc || s.opaque { 0.0 } else { s.refraction.clamp(0.0, 1.0) },
            chromatic: s.chromatic.clamp(0.0, 1.0),
            bezel: s.bezel.clamp(4.0, 32.0),
            anim_ms: 180.0,
            dark,
            ink,
            win_border: bs,
            win_pad: s.win_pad.clamp(0.0, 14.0),
        }
    }
}
