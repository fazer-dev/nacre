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
    /// Solid-mode tones: a card / title-bar tone, a text-field tone and the edge colour.
    pub opaque_card: Rgba,
    pub opaque_field: Rgba,
    pub opaque_edge: Rgba,
    /// When set, app icons are recoloured with this colour.
    pub icon_tint: Option<[u8; 3]>,
    pub icon_style: u8,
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
/// Per palette: glass tint rgb and the solid tones (surface, card, field, edge).
#[derive(Clone, Copy)]
struct Pal {
    glass: [u8; 3],
    surface: [u8; 3],
    card: [u8; 3],
    field: [u8; 3],
    edge: [u8; 3],
}
const fn pal(glass: [u8; 3], surface: [u8; 3], card: [u8; 3], field: [u8; 3], edge: [u8; 3]) -> Pal {
    Pal { glass, surface, card, field, edge }
}
const DARK_PALS: [Pal; 4] = [
    pal([18, 24, 40], [29, 34, 48], [38, 44, 61], [19, 22, 33], [62, 71, 96]),
    pal([28, 28, 31], [38, 38, 42], [48, 48, 53], [28, 28, 32], [72, 72, 80]),
    pal([4, 4, 7], [14, 14, 17], [22, 22, 27], [7, 7, 9], [44, 44, 54]),
    pal([32, 18, 50], [41, 30, 62], [52, 39, 77], [29, 21, 46], [88, 68, 126]),
];
const LIGHT_PALS: [Pal; 4] = [
    pal([244, 247, 252], [249, 251, 254], [237, 242, 250], [255, 255, 255], [207, 216, 232]),
    pal([250, 246, 238], [253, 250, 244], [244, 238, 226], [255, 254, 250], [226, 213, 190]),
    pal([234, 241, 242], [243, 248, 248], [228, 239, 240], [251, 254, 254], [190, 212, 215]),
    pal([252, 240, 245], [254, 247, 250], [247, 231, 239], [255, 252, 254], [233, 204, 218]),
];

/// HSL (hue in degrees, saturation and lightness 0..1) -> opaque RGBA.
pub fn hsl(h: f32, s: f32, l: f32) -> [u8; 4] {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8, 255]
}
/// The colour of this hue and saturation whose relative luminance is `lum` (so a yellow and a blue tone read equally dark).
pub fn tone(h: f32, s: f32, lum: f32) -> [u8; 4] {
    let l_of = |c: [u8; 4]| {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..18 {
        let mid = (lo + hi) / 2.0;
        if l_of(hsl(h, s, mid)) < lum { lo = mid } else { hi = mid }
    }
    hsl(h, s, (lo + hi) / 2.0)
}
fn mix3(a: [u8; 3], b: [u8; 4], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// New ones go at the end: settings remember an accent by its place. All are light enough for dark text on top.
pub const ACCENTS: [(&str, Rgba); 12] = [
    ("Azure", [64, 156, 255, 255]),
    ("Violet", [150, 110, 255, 255]),
    ("Mint", [52, 199, 160, 255]),
    ("Amber", [255, 176, 64, 255]),
    ("Rose", [255, 130, 162, 255]),
    ("Coral", [255, 128, 92, 255]),
    ("Crimson", [244, 86, 100, 255]),
    ("Emerald", [62, 196, 112, 255]),
    ("Cyan", [40, 196, 228, 255]),
    ("Gold", [232, 190, 72, 255]),
    ("Magenta", [232, 100, 220, 255]),
    ("Silver", [182, 194, 214, 255]),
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
        let p = if dark { DARK_PALS[s.dark_style.min(3)] } else { LIGHT_PALS[s.light_style.min(3)] };
        let (mut tint, mut surface, mut card, mut field, mut edge) = (p.glass, p.surface, p.card, p.field, p.edge);
        let mut alpha_boost = 0.0;
        let mut icon_tint = None;
        if s.tint_on && !hc {
            // a colour wash over everything: stronger for glass (which is mostly backdrop), gentler for solid tones
            let k = s.tint_amount.clamp(0.0, 1.0);
            let (hue, sat) = (s.tint_hue, s.tint_sat.clamp(0.0, 1.0));
            // tones are picked by luminance, so a yellow tint is as dark (dark mode) or as light (light mode) as a blue one
            tint = mix3(tint, tone(hue, sat, if dark { 0.05 } else { 0.62 }), 0.25 + 0.65 * k);
            surface = mix3(surface, tone(hue, sat * 0.55, if dark { 0.022 } else { 0.90 }), 0.85 * k);
            card = mix3(card, tone(hue, sat * 0.6, if dark { 0.034 } else { 0.78 }), 0.85 * k);
            field = mix3(field, tone(hue, sat * 0.4, if dark { 0.012 } else { 0.96 }), 0.5 * k);
            edge = mix3(edge, tone(hue, sat * 0.5, if dark { 0.11 } else { 0.50 }), 0.85 * k);
            alpha_boost = 55.0 * k;
            if s.tint_icons {
                let c = hsl(hue, (sat * 1.15).min(1.0), 0.52);
                icon_tint = Some([c[0], c[1], c[2]]);
            }
        }
        // the icon style: its own choice, or "tinted" when the colour tint asks for tinted icons
        let icon_style = if s.icon_style != 0 { s.icon_style.min(3) as u8 } else if icon_tint.is_some() { 1 } else { 0 };
        if s.icon_style != 0 && !hc {
            let col = if s.icon_match_accent { accent } else { hsl(s.icon_hue, 0.75, 0.56) };
            icon_tint = Some([col[0], col[1], col[2]]);
        }
        let icon_style = if hc { 0 } else { icon_style };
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
                _ => [tint[0], tint[1], tint[2], (40.0 + 190.0 * s.glass_opacity.clamp(0.0, 1.0) + alpha_boost).min(255.0) as u8],
            },
            glass_border_hi: if hc { [255, 255, 255, 255] } else { [255, 255, 255, (220.0 * bs) as u8] },
            glass_border_lo: if hc { [255, 255, 255, 200] } else { [255, 255, 255, (56.0 * bs) as u8] },
            opaque_surface: [surface[0], surface[1], surface[2], 255],
            opaque_card: [card[0], card[1], card[2], 255],
            opaque_field: [field[0], field[1], field[2], 255],
            opaque_edge: [edge[0], edge[1], edge[2], 255],
            icon_tint,
            icon_style,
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

#[cfg(test)]
mod solid_tests {
    use super::*;
    use crate::a11y::contrast;

    fn all_settings() -> Vec<Settings> {
        let mut v = vec![];
        for dark in [false, true] {
            for style in 0..4 {
                let mut s = Settings { theme: if dark { 1 } else { 0 }, opaque: true, ..Default::default() };
                if dark { s.dark_style = style } else { s.light_style = style }
                v.push(s);
            }
        }
        v
    }
    fn rgb(c: Rgba) -> [u8; 3] {
        [c[0], c[1], c[2]]
    }

    #[test]
    fn solid_text_is_readable_on_every_tone_of_every_palette_with_and_without_tint() {
        for base in all_settings() {
            for tint in [None, Some(0.0f32), Some(60.0), Some(120.0), Some(180.0), Some(240.0), Some(300.0)] {
                for amount in [0.5, 1.0] {
                    let mut s = base.clone();
                    if let Some(h) = tint {
                        s.tint_on = true;
                        s.tint_hue = h;
                        s.tint_sat = 1.0;
                        s.tint_amount = amount;
                    }
                    let t = Tokens::from_settings(&s);
                    for (name, bg) in [("surface", t.opaque_surface), ("card", t.opaque_card), ("field", t.opaque_field)] {
                        let (cd, ct) = (contrast(rgb(t.text_dim), rgb(bg)), contrast(rgb(t.text), rgb(bg)));
                        assert!(cd >= 4.5 && ct >= 7.0, "dark={} style={}/{} tint={tint:?}x{amount} on {name}: dim {cd:.1} text {ct:.1}", s.is_dark(), s.dark_style, s.light_style);
                    }
                }
            }
        }
    }

    #[test]
    fn solid_palettes_have_layers_and_each_palette_has_its_own_character() {
        let mut seen = vec![];
        for s in all_settings() {
            let t = Tokens::from_settings(&s);
            // surface, card and field are three different tones and the edge separates them
            assert!(t.opaque_surface != t.opaque_card && t.opaque_card != t.opaque_field && t.opaque_edge != t.opaque_surface);
            let lum = |c: Rgba| c[0] as i32 + c[1] as i32 + c[2] as i32;
            assert!((lum(t.opaque_edge) - lum(t.opaque_surface)).abs() > 40, "the edge must be visible");
            seen.push((t.opaque_surface, t.opaque_card));
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 8, "all eight palettes differ");
        // the light palettes are tinted differently (warm paper, cool mist, pink blush), not near-identical whites
        let light: Vec<Rgba> = all_settings().iter().filter(|s| !s.is_dark()).map(|s| Tokens::from_settings(s).opaque_card).collect();
        let spread = |i: usize| light.iter().map(|c| c[i] as i32).max().unwrap() - light.iter().map(|c| c[i] as i32).min().unwrap();
        assert!(spread(0) + spread(1) + spread(2) > 30, "light palettes need character");
    }

    #[test]
    fn the_colour_tint_moves_glass_solid_and_icons_toward_the_chosen_hue() {
        let off = Tokens::from_settings(&Settings::default());
        assert!(off.icon_tint.is_none());
        for (hue, ch) in [(0.0f32, 0usize), (120.0, 1), (240.0, 2)] {
            let s = Settings { tint_on: true, tint_hue: hue, tint_sat: 1.0, tint_amount: 1.0, tint_icons: true, ..Default::default() };
            let t = Tokens::from_settings(&s);
            let others: Vec<usize> = (0..3).filter(|&k| k != ch).collect();
            assert!(t.glass_tint[ch] > off.glass_tint[ch] + 20, "glass should gain {ch}: {:?} vs {:?}", t.glass_tint, off.glass_tint);
            assert!(others.iter().all(|&k| t.glass_tint[ch] > t.glass_tint[k]), "glass leans to hue {hue}: {:?}", t.glass_tint);
            assert!(t.glass_tint[3] > off.glass_tint[3], "the tint frosts the glass a little more");
            let ic = t.icon_tint.expect("icons tinted");
            assert!(others.iter().all(|&k| ic[ch] > ic[k]), "icon colour {ic:?} for hue {hue}");
        }
        // tint on but icons off: icons stay as they are; high contrast ignores the tint
        let s = Settings { tint_on: true, tint_icons: false, ..Default::default() };
        assert!(Tokens::from_settings(&s).icon_tint.is_none());
        let hc = Settings { tint_on: true, high_contrast: true, ..Default::default() };
        assert_eq!(Tokens::from_settings(&hc).glass_tint, Tokens::from_settings(&Settings { high_contrast: true, ..Default::default() }).glass_tint);
    }
}
