//! Theme presets: one choice for how the whole desktop looks. A preset sets the wallpaper, light or dark, colours,
//! the glass, the taskbar, windows, animations, the font, the lock screen and a widget layout. It never touches
//! accessibility choices (text size, contrast, motion, solid surfaces), pinned applications or anything that is not a
//! matter of looks.
use crate::settings::Settings;

/// Where a widget goes: counted from the left or right edge, or centred.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
    Middle,
}

/// One widget of a preset's layout. `col` is cells from that side, `row` cells from the top (negative: from the
/// bottom, -1 touching it), `size` one of the widget's own sizes.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub kind: &'static str,
    pub side: Side,
    pub col: u8,
    pub row: i8,
    pub size: u8,
    /// The widget's own choices, as it saves them.
    pub config: &'static str,
}
const fn at(kind: &'static str, side: Side, col: u8, row: i8, size: u8) -> Spot {
    Spot { kind, side, col, row, size, config: "" }
}
const fn with(spot: Spot, config: &'static str) -> Spot {
    Spot { config, ..spot }
}
use Side::{Left, Middle, Right};

pub struct Preset {
    pub name: &'static str,
    /// The shelf it is listed on.
    pub group: &'static str,
    pub about: &'static str,
    pub wallpaper: &'static str,
    /// A font family ("" = the built-in one). Families not on the computer are downloaded when first used.
    pub font: &'static str,
    pub widgets: &'static [Spot],
    style: fn(&mut Settings),
}

pub const GROUPS: [&str; 4] = ["Nacre", "Light", "Familiar", "Moods"];

/// Everything a preset decides, copied from one set of settings to another. Nothing else is touched.
pub fn copy_look(from: &Settings, to: &mut Settings) {
    macro_rules! take {
        ($($field:ident),* $(,)?) => { $( to.$field = from.$field.clone(); )* };
    }
    take!(
        theme, dark_style, light_style, accent, wallpaper, wallpaper_pic, wallpaper_id, font_family, widget_font, widget_text, widget_bold,
        blur, refraction, chromatic, bezel, glass_opacity, specular, clarity, vibrancy, depth, light_angle,
        tint_on, tint_hue, tint_sat, tint_amount, tint_icons, icon_style, icon_hue, icon_match_accent,
        bar_style, dock_pos, dock_icon, bar_floating, bar_length, bar_fit, bar_align, dock_center, bar_radius,
        bar_magnify, icon_gap, bar_indicator, panel_height, dock_autohide, launcher_logo, clock_show_date,
        win_radius, win_border, win_pad, win_gap_edge, win_gap_bar, win_gap_split, win_square_snapped,
        win_button_size, win_title_size, win_shadow, win_buttons_left, title_height, density,
        anim_window, anim_drag, anim_hover, anim_press, anim_speed, anim_bounce, electric_color, slider_waves,
        lock_style, lock_clock_scale, lock_clock_bold, lock_blur, lock_dim, widgets_show,
    );
}

impl Preset {
    /// Put this look into `s`. The result depends only on the preset, not on the look before it.
    pub fn apply(&self, s: &mut Settings) {
        copy_look(&Settings::default(), s);
        (self.style)(s);
        s.wallpaper = 3;
        s.wallpaper_id = self.wallpaper.into();
        s.font_family = self.font.into();
    }
    /// Is the desktop looking exactly like this preset?
    pub fn matches(&self, s: &Settings) -> bool {
        let mut mine = s.clone();
        self.apply(&mut mine);
        mine == *s
    }
}

pub fn find(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.name == name)
}

// accents, by place in `tokens::ACCENTS`
const AZURE: usize = 0;
const VIOLET: usize = 1;
const MINT: usize = 2;
const AMBER: usize = 3;
const ROSE: usize = 4;
const CORAL: usize = 5;
const CRIMSON: usize = 6;
const EMERALD: usize = 7;
const CYAN: usize = 8;
const GOLD: usize = 9;
const MAGENTA: usize = 10;
const SILVER: usize = 11;

// ---------------------------------------------------------------- shared pieces of a look
fn dark(s: &mut Settings, palette: usize, accent: usize) {
    (s.theme, s.dark_style, s.accent) = (1, palette, accent);
}
fn light(s: &mut Settings, palette: usize, accent: usize) {
    (s.theme, s.light_style, s.accent) = (0, palette, accent);
}
fn tint(s: &mut Settings, hue: f32, sat: f32, amount: f32) {
    (s.tint_on, s.tint_hue, s.tint_sat, s.tint_amount) = (true, hue, sat, amount);
}
/// blur, how clear, how tinted, edge bending, colour fringe
fn glass(s: &mut Settings, blur: f32, clarity: f32, opacity: f32, refraction: f32, chromatic: f32) {
    (s.blur, s.clarity, s.glass_opacity, s.refraction, s.chromatic) = (blur, clarity, opacity, refraction, chromatic);
}
/// Thick, clear lens glass.
fn lens(s: &mut Settings) {
    glass(s, 8.0, 0.9, 0.05, 0.8, 0.45);
    (s.bezel, s.depth, s.specular, s.vibrancy) = (24.0, 0.35, 0.12, 0.42);
}
/// Heavy, calm frost.
fn frost(s: &mut Settings) {
    glass(s, 30.0, 0.15, 0.35, 0.25, 0.05);
    (s.bezel, s.depth, s.specular, s.vibrancy) = (12.0, 0.1, 0.2, 0.2);
}
/// window corner radius, border, shadow
fn windows(s: &mut Settings, radius: f32, border: f32, shadow: f32) {
    (s.win_radius, s.win_border, s.win_shadow) = (radius, border, shadow);
}
/// A small pill that hugs its icons.
fn pill(s: &mut Settings, icon: f32, radius: f32) {
    s.apply_bar_style(0);
    (s.bar_fit, s.dock_icon, s.bar_radius) = (true, icon, radius);
}
/// Nothing between windows and the edges.
fn flush(s: &mut Settings) {
    (s.win_gap_edge, s.win_gap_bar, s.win_gap_split, s.win_square_snapped) = (0.0, 0.0, 2.0, true);
}

// ---------------------------------------------------------------- widget layouts
const CLOCK: &[Spot] = &[at("clock", Right, 0, 0, 0)];
const CLOCK_LEFT: &[Spot] = &[at("clock", Left, 0, 0, 0)];
const GLANCE: &[Spot] = &[at("clock", Right, 0, 0, 1), at("calendar", Right, 0, 2, 0)];
const GLANCE_LEFT: &[Spot] = &[at("clock", Left, 0, 0, 1), at("calendar", Left, 0, 2, 0)];
const HEADLINE: &[Spot] = &[with(at("dayclock", Middle, 0, 0, 2), "card=0")];
const HEADLINE_LEFT: &[Spot] = &[with(at("dayclock", Left, 0, 0, 0), "card=0")];
/// The big clock on a card, for pale pictures.
const HEADLINE_CARD: &[Spot] = &[at("dayclock", Left, 0, 0, 0)];
const MUSIC: &[Spot] = &[at("media", Left, 0, -1, 0), with(at("visualizer", Right, 0, -1, 2), "style=1;card=0")];
const STAGE: &[Spot] = &[with(at("dayclock", Left, 0, 0, 0), "card=0"), with(at("visualizer", Middle, 0, -1, 3), "style=2;card=0")];
const ORBIT: &[Spot] = &[with(at("visualizer", Left, 0, 0, 1), "style=3;card=0"), at("media", Left, 0, 3, 0)];
const MONITOR: &[Spot] = &[at("system", Right, 0, 0, 1), at("clock", Right, 0, 2, 1), at("notifications", Right, 0, 4, 1)];
const DESK: &[Spot] = &[at("calendar", Right, 0, 0, 1), at("notifications", Right, 0, 3, 0), at("clock", Left, 0, 0, 0)];
const DASH: &[Spot] = &[at("clock", Left, 0, 0, 0), at("system", Left, 2, 0, 0), at("calendar", Left, 0, 2, 1), at("media", Left, 0, 5, 0)];
const NONE: &[Spot] = &[];

macro_rules! presets {
    ($( $group:literal $name:literal, $about:literal, $wall:literal, $font:literal, $widgets:expr, |$s:ident| $style:block )*) => {
        &[$( Preset { name: $name, group: $group, about: $about, wallpaper: $wall, font: $font, widgets: $widgets, style: |$s: &mut Settings| $style } ),*]
    };
}

pub static PRESETS: &[Preset] = presets! {
    // ------------------------------------------------------------ the nautilus, in each of its colours
    "Nacre" "Nacre", "The desktop's own look", "nacre/00-nacre.jpg", "", CLOCK, |s| { dark(s, 0, AZURE); }
    "Nacre" "Aurora", "Green light, frosted and calm", "nacre/01-aurora.jpg", "Nunito", MUSIC, |s| {
        dark(s, 0, MINT); tint(s, 165.0, 0.55, 0.35); lens(s); windows(s, 18.0, 0.3, 1.0); s.apply_bar_style(2);
    }
    "Nacre" "Ember", "Warm metal, square and solid", "nacre/02-ember.jpg", "Barlow", MONITOR, |s| {
        dark(s, 1, CORAL); tint(s, 18.0, 0.55, 0.4); frost(s); windows(s, 4.0, 0.25, 0.8); s.apply_bar_style(1); flush(s); s.electric_color = 4;
    }
    "Nacre" "Gilded", "Black and gold with a serif", "nacre/03-gold.jpg", "Lora", HEADLINE_LEFT, |s| {
        dark(s, 2, GOLD); tint(s, 42.0, 0.6, 0.3); glass(s, 18.0, 0.5, 0.18, 0.5, 0.1); windows(s, 10.0, 0.55, 1.2); pill(s, 40.0, 12.0); s.anim_window = 2; s.electric_color = 4;
    }
    "Nacre" "Rosewater", "Soft, round and rosy", "nacre/04-rose.jpg", "Quicksand", GLANCE_LEFT, |s| {
        dark(s, 3, ROSE); tint(s, 335.0, 0.45, 0.35); lens(s); windows(s, 24.0, 0.35, 1.0); pill(s, 42.0, 30.0); (s.win_buttons_left, s.anim_window, s.anim_bounce) = (true, 4, 1.4);
    }
    "Nacre" "Ultraviolet", "Deep violet with a live visualizer", "nacre/05-ultraviolet.jpg", "Space Grotesk", STAGE, |s| {
        dark(s, 2, VIOLET); lens(s); windows(s, 14.0, 0.5, 1.3); s.apply_bar_style(0); (s.dock_center, s.anim_hover, s.electric_color) = (true, 2, 2);
    }
    "Nacre" "Emerald City", "Green glass with a dock on the side", "nacre/06-emerald.jpg", "Manrope", DESK, |s| {
        dark(s, 1, EMERALD); tint(s, 140.0, 0.45, 0.3); glass(s, 16.0, 0.65, 0.12, 0.55, 0.2); windows(s, 12.0, 0.3, 1.0); s.apply_bar_style(4); s.electric_color = 3;
    }
    "Nacre" "Deep Lagoon", "Teal depths, a floating side bar", "nacre/07-lagoon.jpg", "Outfit", GLANCE, |s| {
        dark(s, 0, CYAN); tint(s, 190.0, 0.65, 0.45); lens(s); windows(s, 20.0, 0.35, 1.1); s.apply_bar_style(0); (s.dock_pos, s.bar_fit, s.dock_icon, s.bar_radius, s.bar_indicator) = (1, true, 40.0, 24.0, 1); s.electric_color = 1;
    }
    "Nacre" "Crimson Tide", "Red on black, bar on top", "nacre/08-crimson.jpg", "Rubik", CLOCK_LEFT, |s| {
        dark(s, 2, CRIMSON); glass(s, 12.0, 0.7, 0.1, 0.5, 0.25); windows(s, 8.0, 0.4, 1.4); s.apply_bar_style(1); (s.dock_pos, s.dock_center, s.anim_window) = (2, false, 3);
    }
    "Nacre" "Afterglow", "Magenta evening, a short floating bar", "nacre/09-sunset.jpg", "Poppins", MUSIC, |s| {
        dark(s, 3, MAGENTA); tint(s, 300.0, 0.5, 0.3); lens(s); windows(s, 18.0, 0.35, 1.1); s.apply_bar_style(0); (s.bar_length, s.bar_radius, s.dock_center, s.electric_color) = (0.6, 22.0, true, 5);
    }
    "Nacre" "Glacier", "Ice-blue frost", "nacre/10-glacier.jpg", "Inter", GLANCE, |s| {
        dark(s, 0, CYAN); tint(s, 205.0, 0.35, 0.3); frost(s); windows(s, 16.0, 0.45, 0.8); pill(s, 38.0, 18.0); (s.anim_window, s.icon_style) = (2, 2);
    }
    "Nacre" "Candy Pop", "Bright, bouncy and playful", "nacre/11-candy.jpg", "Nunito", ORBIT, |s| {
        dark(s, 3, MAGENTA); lens(s); (s.chromatic, s.vibrancy) = (0.7, 0.6); windows(s, 26.0, 0.5, 1.0); s.apply_bar_style(2); (s.anim_window, s.anim_bounce, s.anim_drag, s.bar_magnify) = (4, 1.8, 3, 0.55);
    }
    "Nacre" "Solar Flare", "Sunlit yellow, a GNOME-style layout", "nacre/12-solar.jpg", "Sora", DESK, |s| {
        dark(s, 1, GOLD); tint(s, 48.0, 0.55, 0.28); glass(s, 20.0, 0.45, 0.2, 0.4, 0.15); windows(s, 12.0, 0.25, 1.0); s.apply_bar_style(3);
    }
    "Nacre" "Mother of Pearl", "Silver shell, the clearest glass", "nacre/13-pearl.jpg", "Figtree", HEADLINE_LEFT, |s| {
        dark(s, 1, SILVER); lens(s); glass(s, 5.0, 1.0, 0.02, 0.95, 0.6); windows(s, 22.0, 0.5, 0.9); pill(s, 44.0, 26.0); s.icon_style = 2;
    }
    "Nacre" "Obsidian", "Monochrome and out of the way", "nacre/14-graphite.jpg", "IBM Plex Sans", NONE, |s| {
        dark(s, 2, SILVER); frost(s); windows(s, 6.0, 0.2, 0.6); pill(s, 32.0, 8.0); (s.dock_autohide, s.anim_window, s.icon_style, s.icon_match_accent, s.slider_waves) = (true, 2, 3, true, false); flush(s);
    }
    // ------------------------------------------------------------ light
    "Light" "Daylight", "Clean white and blue", "minimal/02-ocean-gradient.jpg", "Inter", GLANCE, |s| {
        light(s, 0, AZURE); glass(s, 22.0, 0.4, 0.3, 0.35, 0.1); windows(s, 14.0, 0.45, 0.7);
    }
    "Light" "Paper", "Quiet pages and a book serif", "minimal/08-pearl-gradient.jpg", "Source Serif 4", HEADLINE_CARD, |s| {
        light(s, 1, AMBER); frost(s); windows(s, 6.0, 0.35, 0.5); pill(s, 36.0, 8.0); (s.anim_window, s.icon_style) = (2, 0);
    }
    "Light" "Blossom", "Pink glass shapes, very round", "mesh-glass/05-rose-glass-shapes.jpg", "Quicksand", GLANCE_LEFT, |s| {
        light(s, 3, ROSE); lens(s); windows(s, 26.0, 0.5, 0.7); s.apply_bar_style(2); s.anim_window = 4;
    }
    "Light" "Mint Morning", "Fresh mint and open letters", "mesh-glass/03-mint-mesh.jpg", "Figtree", CLOCK, |s| {
        light(s, 2, EMERALD); tint(s, 155.0, 0.4, 0.25); glass(s, 18.0, 0.6, 0.15, 0.5, 0.15); windows(s, 18.0, 0.4, 0.7); pill(s, 40.0, 22.0);
    }
    "Light" "Citrus", "Orange and lively", "mesh-glass/06-citrus-mesh.jpg", "Poppins", GLANCE, |s| {
        light(s, 1, CORAL); lens(s); windows(s, 16.0, 0.4, 0.8); s.apply_bar_style(0); (s.dock_center, s.anim_hover, s.anim_bounce) = (true, 1, 1.4);
    }
    "Light" "Sandstone", "Warm dunes and a classic bar", "scenes/01-warm-dunes.jpg", "Lora", DESK, |s| {
        light(s, 1, AMBER); tint(s, 34.0, 0.45, 0.35); frost(s); windows(s, 4.0, 0.4, 0.6); s.apply_bar_style(1);
    }
    "Light" "Sage Studio", "Muted green, room to work", "minimal/10-sage-gradient.jpg", "DM Sans", DASH, |s| {
        light(s, 2, EMERALD); frost(s); windows(s, 10.0, 0.35, 0.6); s.apply_bar_style(3); (s.density, s.title_height) = (2, 44.0);
    }
    "Light" "Lavender Haze", "Lilac with a menu bar and dock", "minimal/09-lavender-gradient.jpg", "Plus Jakarta Sans", CLOCK, |s| {
        light(s, 3, VIOLET); tint(s, 260.0, 0.35, 0.25); lens(s); windows(s, 20.0, 0.4, 0.8); s.apply_bar_style(2); s.win_buttons_left = true;
    }
    "Light" "Cloud Nine", "Dawn sky, airy and bright", "scenes/03-dawn-clouds.jpg", "Nunito Sans", HEADLINE, |s| {
        light(s, 0, AZURE); glass(s, 10.0, 0.85, 0.08, 0.75, 0.3); windows(s, 22.0, 0.55, 0.7); pill(s, 42.0, 26.0);
    }
    // ------------------------------------------------------------ like desktops you may know
    "Familiar" "Orchard", "Menu bar, magnifying dock, buttons on the left", "mesh-glass/01-aurora-mesh.jpg", "Inter", CLOCK, |s| {
        dark(s, 1, AZURE); frost(s); windows(s, 12.0, 0.3, 1.2); s.apply_bar_style(2); (s.win_buttons_left, s.anim_window) = (true, 0);
    }
    "Familiar" "Panes", "A full-width bar and crisp corners", "abstract/03-blue-marble.jpg", "Open Sans", NONE, |s| {
        light(s, 0, AZURE); frost(s); windows(s, 8.0, 0.35, 0.8); s.apply_bar_style(1); flush(s); (s.anim_window, s.anim_hover, s.launcher_logo) = (1, 2, false);
    }
    "Familiar" "Activities", "A top bar and a small dock", "scenes/02-dusk-mountains.jpg", "Cabin", CLOCK_LEFT, |s| {
        dark(s, 1, AZURE); frost(s); windows(s, 14.0, 0.15, 1.0); s.apply_bar_style(3); (s.anim_window, s.launcher_logo) = (1, false);
    }
    "Familiar" "Harbour", "A dock down the left edge", "abstract/09-sunset-silk.jpg", "Ubuntu", GLANCE, |s| {
        dark(s, 3, CORAL); tint(s, 320.0, 0.35, 0.3); frost(s); windows(s, 12.0, 0.2, 1.0); s.apply_bar_style(4);
    }
    "Familiar" "Classic", "Square, plain and to the point", "colors/14-graphite.jpg", "", CLOCK, |s| {
        dark(s, 1, AZURE); glass(s, 14.0, 0.2, 0.55, 0.0, 0.0); windows(s, 0.0, 0.3, 0.3); s.apply_bar_style(1); flush(s);
        (s.dock_center, s.specular, s.depth, s.anim_window, s.anim_drag, s.anim_press, s.launcher_logo, s.slider_waves) = (false, 0.0, 0.0, 5, 6, false, false, false);
    }
    // ------------------------------------------------------------ moods
    "Moods" "Terminal", "Green on black, monospaced", "art/contour/midnight", "JetBrains Mono", MONITOR, |s| {
        dark(s, 2, EMERALD); tint(s, 135.0, 0.7, 0.5); glass(s, 10.0, 0.3, 0.4, 0.15, 0.0); windows(s, 2.0, 0.7, 0.4); s.apply_bar_style(1); flush(s);
        (s.dock_center, s.icon_style, s.electric_color, s.anim_window, s.slider_waves) = (false, 1, 3, 5, false);
    }
    "Moods" "Synthwave", "Neon horizon and hot pink", "art/horizon/sunset", "Space Grotesk", STAGE, |s| {
        dark(s, 3, MAGENTA); lens(s); (s.chromatic, s.vibrancy) = (0.8, 0.65); windows(s, 10.0, 0.8, 1.5); pill(s, 42.0, 10.0); (s.anim_hover, s.electric_color) = (2, 5);
    }
    "Moods" "Forest Cabin", "Misty trees, warm and slow", "scenes/04-forest-mist.jpg", "Karla", GLANCE_LEFT, |s| {
        dark(s, 1, MINT); tint(s, 120.0, 0.3, 0.35); frost(s); windows(s, 14.0, 0.2, 1.0); pill(s, 40.0, 14.0); (s.anim_window, s.anim_speed) = (2, 0.8);
    }
    "Moods" "Midnight Oil", "Late work: dim, hidden bar, few distractions", "art/nebula/midnight", "Work Sans", CLOCK_LEFT, |s| {
        dark(s, 2, AZURE); frost(s); (s.glass_opacity, s.vibrancy) = (0.5, 0.08); windows(s, 10.0, 0.15, 0.8); pill(s, 34.0, 12.0); (s.dock_autohide, s.anim_window, s.lock_style) = (true, 2, 2);
    }
    "Moods" "Northern Lights", "Polar sky with clear glass", "art/aurora/northern", "Lexend", HEADLINE, |s| {
        dark(s, 0, MINT); lens(s); windows(s, 20.0, 0.4, 1.0); pill(s, 42.0, 24.0); s.electric_color = 1;
    }
    "Moods" "Nebula", "Soft clouds of colour", "abstract/12-soft-nebula.jpg", "Urbanist", ORBIT, |s| {
        dark(s, 3, VIOLET); lens(s); windows(s, 22.0, 0.35, 1.2); s.apply_bar_style(2); s.electric_color = 2;
    }
    "Moods" "Deep Focus", "Nothing but your work", "colors/15-charcoal.jpg", "Public Sans", NONE, |s| {
        dark(s, 2, SILVER); glass(s, 20.0, 0.0, 0.7, 0.0, 0.0); windows(s, 6.0, 0.1, 0.2); pill(s, 30.0, 8.0); flush(s);
        (s.dock_autohide, s.density, s.title_height, s.win_button_size, s.win_title_size, s.anim_window, s.anim_drag, s.slider_waves, s.lock_style) = (true, 0, 30.0, 18.0, 13.0, 5, 6, false, 2);
    }
    "Moods" "Dashboard", "Everything at a glance", "abstract/10-graphite-contours.jpg", "Red Hat Display", DASH, |s| {
        dark(s, 0, CYAN); glass(s, 24.0, 0.35, 0.3, 0.3, 0.1); windows(s, 12.0, 0.4, 0.9); s.apply_bar_style(0); s.electric_color = 1;
    }
    "Moods" "Roomy", "Large icons, large controls, plenty of space", "minimal/03-dusk-gradient.jpg", "Nunito", CLOCK, |s| {
        dark(s, 3, AMBER); frost(s); windows(s, 20.0, 0.6, 1.0); s.apply_bar_style(0);
        (s.dock_icon, s.icon_gap, s.bar_radius, s.density, s.title_height, s.win_button_size, s.win_title_size, s.dock_center, s.lock_clock_scale, s.lock_clock_bold) = (56.0, 10.0, 26.0, 2, 50.0, 30.0, 17.0, true, 1.3, true);
    }
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_complete_distinct_and_in_range() {
        assert!(PRESETS.len() >= 25);
        let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/wallpapers");
        let mut looks: Vec<Settings> = vec![];
        for p in PRESETS {
            assert!(GROUPS.contains(&p.group), "{}", p.name);
            assert_eq!(PRESETS.iter().filter(|o| o.name == p.name).count(), 1, "{} twice", p.name);
            assert!(crate::art::exists(p.wallpaper) || shipped.join(p.wallpaper).is_file(), "{}: no wallpaper {}", p.name, p.wallpaper);
            assert!(p.font.is_empty() || crate::fonts::catalog().iter().any(|f| f.name == p.font && f.latin), "{}: {} cannot be downloaded", p.name, p.font);
            let mut s = Settings::default();
            p.apply(&mut s);
            assert!(s.accent < crate::tokens::ACCENTS.len());
            let mut clean = s.clone();
            clean.sanitize();
            assert!(clean == s, "{} has a value out of range", p.name);
            assert!(!looks.contains(&s), "{} looks like another", p.name);
            looks.push(s);
        }
    }

    #[test]
    fn a_preset_changes_looks_only_and_does_not_depend_on_what_came_before() {
        let mine = Settings { opaque: true, high_contrast: true, reduced_motion: true, text_scale: 2, clock_24h: true, desktops: 2, sounds: false, autolock_min: 9, default_browser: "x".into(), dock_pins: vec!["a".into()], kb_layouts: vec!["de".into()], ..Default::default() };
        let mut one = mine.clone();
        find("Obsidian").unwrap().apply(&mut one);
        let mut two = one.clone();
        find("Daylight").unwrap().apply(&mut two);
        let mut direct = mine.clone();
        find("Daylight").unwrap().apply(&mut direct);
        assert!(two == direct, "the order of presets mattered");
        assert!(find("Daylight").unwrap().matches(&two) && !find("Obsidian").unwrap().matches(&two));
        // everything that is not a look is as it was
        let mut back = two.clone();
        copy_look(&mine, &mut back);
        assert!(back == mine);
        assert!(two.opaque && two.high_contrast && two.reduced_motion && two.text_scale == 2 && two.clock_24h && !two.sounds && two.autolock_min == 9);
    }

    #[test]
    fn the_nacre_preset_is_the_look_a_new_installation_has() {
        assert!(find("Nacre").unwrap().matches(&Settings::default()));
    }
}
