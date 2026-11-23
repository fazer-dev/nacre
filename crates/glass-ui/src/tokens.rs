//! Design tokens. Every visual constant used by shell and apps lives here.
use crate::settings::Settings;

pub type Rgba = [u8; 4];

#[derive(Clone, Debug)]
pub struct Tokens {
    pub radius_window: f32,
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
}

pub const ACCENTS: [(&str, Rgba); 4] = [
    ("Azure", [64, 156, 255, 255]),
    ("Violet", [150, 110, 255, 255]),
    ("Mint", [52, 199, 160, 255]),
    ("Amber", [255, 176, 64, 255]),
];

impl Tokens {
    pub fn from_settings(s: &Settings) -> Tokens {
        let accent = ACCENTS[s.accent.min(ACCENTS.len() - 1)].1;
        let hc = s.high_contrast;
        Tokens {
            radius_window: 18.0,
            radius_control: 9.0,
            blur_radius: s.blur,
            // Tint is dark-leaning to keep white text above 4.5:1 contrast on bright wallpaper.
            glass_tint: if hc { [6, 8, 16, 238] } else { [18, 24, 40, (40.0 + 190.0 * s.glass_opacity.clamp(0.0, 1.0)) as u8] },
            glass_border_hi: if hc { [255, 255, 255, 255] } else { [255, 255, 255, 110] },
            glass_border_lo: if hc { [255, 255, 255, 200] } else { [255, 255, 255, 28] },
            opaque_surface: [30, 34, 46, 255],
            text: if hc { [255, 255, 255, 255] } else { [244, 247, 252, 255] },
            text_dim: if hc { [232, 236, 244, 255] } else { [190, 198, 214, 255] },
            accent,
            accent_text: [8, 14, 28, 255],
            control_fill: [255, 255, 255, 34],
            control_hover: [255, 255, 255, 62],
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
        }
    }
}
