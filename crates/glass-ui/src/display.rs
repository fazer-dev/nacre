//! What the shell knows about the screen, and how the UI scale is chosen from it.
//!
//! Automatic scale: from the pixel density when the panel reports its physical size (EDID), else from the resolution;
//! rounded to 25% steps, never below 100%, never so large that fewer than 960 logical pixels remain across. The user can
//! nudge the automatic value ("Adjust") or switch to a fixed manual scale; both are applied here.
use crate::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub w: u32,
    pub h: u32,
    pub hz: u32,
}

/// The name of the "screen" when Nacre runs in a window on another desktop.
pub const WINDOW: &str = "Nested window";
/// What Nacre in a window can be set to: the common sizes that fit the host's monitor (the monitor's own size fills the
/// screen), the size the window has now, and frame rates up to the monitor's.
pub fn window_modes(monitor: (u32, u32), monitor_hz: u32, now: (u32, u32)) -> Vec<Mode> {
    const SIZES: [(u32, u32); 12] = [(3840, 2160), (3440, 1440), (2560, 1600), (2560, 1440), (1920, 1200), (1920, 1080), (1680, 1050), (1600, 900), (1440, 900), (1366, 768), (1280, 800), (1280, 720)];
    const RATES: [u32; 12] = [240, 200, 180, 165, 144, 120, 100, 90, 75, 60, 50, 30];
    let mut sizes: Vec<(u32, u32)> = SIZES.into_iter().filter(|s| s.0 <= monitor.0 && s.1 <= monitor.1).collect();
    for s in [monitor, now] {
        if s.0 > 0 && s.1 > 0 && !sizes.contains(&s) {
            sizes.push(s);
        }
    }
    let mut rates: Vec<u32> = RATES.into_iter().filter(|&r| r < monitor_hz).collect();
    rates.push(monitor_hz.max(30));
    sizes.iter().flat_map(|&(w, h)| rates.iter().map(move |&hz| Mode { w, h, hz })).collect()
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DisplayInfo {
    pub name: String,
    /// Current size in physical pixels.
    pub width: u32,
    pub height: u32,
    /// Refresh rate in millihertz (60000 = 60 Hz); 0 when unknown.
    pub refresh_mhz: u32,
    /// Physical size in millimetres, if the panel reports it.
    pub mm: Option<(u32, u32)>,
    /// Modes the display supports (empty when the backend cannot switch, e.g. a nested window).
    pub modes: Vec<Mode>,
    /// The host's own scale factor when running inside another desktop.
    pub host_scale: Option<f32>,
}

/// What the night light does to red, green and blue at this hour (0..23), if it is on. Full warmth is about 3000 K.
pub fn night_factors(s: &Settings, hour: u32) -> Option<[f32; 3]> {
    if !s.night_light {
        return None;
    }
    let (from, to) = (s.night_from as u32, s.night_to as u32);
    // a span may cross midnight; equal hours mean the whole day
    let inside = !s.night_auto || from == to || if from < to { hour >= from && hour < to } else { hour >= from || hour < to };
    let w = s.night_warmth.clamp(0.0, 1.0);
    inside.then(|| [1.0, 1.0 - 0.3 * w, 1.0 - 0.57 * w])
}
/// The colour lookup table of `len` steps that multiplies by `f`.
pub fn gamma_ramp(len: usize, f: [f32; 3]) -> [Vec<u16>; 3] {
    let channel = |k: f32| (0..len).map(|i| (i as f32 / (len.max(2) - 1) as f32 * k.clamp(0.0, 1.0) * 65535.0).round() as u16).collect();
    [channel(f[0]), channel(f[1]), channel(f[2])]
}

pub const MIN_SCALE: f32 = 0.75;
pub const MAX_SCALE: f32 = 3.0;
/// Logical width the layout needs at least.
pub const MIN_LOGICAL_W: f32 = 960.0;

impl DisplayInfo {
    /// Pixels per inch across, if the physical size is known.
    pub fn dpi(&self) -> Option<f32> {
        let (mm_w, _) = self.mm?;
        (mm_w > 40 && self.width > 0).then(|| self.width as f32 / (mm_w as f32 / 25.4))
    }
    /// Diagonal in inches, if known.
    pub fn diagonal_inches(&self) -> Option<f32> {
        let (w, h) = self.mm?;
        (w > 40 && h > 40).then(|| ((w * w + h * h) as f32).sqrt() / 25.4)
    }
    /// The scale chosen automatically for this display (100%, 125%, 150%, ...).
    pub fn auto_scale(&self) -> f32 {
        let raw = if let Some(h) = self.host_scale {
            h
        } else if let Some(dpi) = self.dpi() {
            dpi / 96.0
        } else {
            // no physical size: judge by resolution
            match self.width {
                0 => 1.0,
                w if w >= 3200 => 2.0,
                w if w >= 2400 => 1.25,
                _ => 1.0,
            }
        };
        // 96 dpi is 100%; round to the nearest 25% step
        ((raw.max(1.0)) * 4.0).round() / 4.0
    }
    /// The scale in effect: automatic (times the user's adjustment) or the manual value, within what the screen can show.
    pub fn effective_scale(&self, s: &Settings) -> f32 {
        let base = if s.scale_auto { self.auto_scale() * s.scale_adjust } else { s.ui_scale };
        let mut v = base.clamp(MIN_SCALE, MAX_SCALE);
        if self.width > 0 {
            v = v.min((self.width as f32 / MIN_LOGICAL_W).max(MIN_SCALE));
        }
        (v * 20.0).round() / 20.0
    }
    /// The logical size (what the layout sees) for a scale.
    pub fn logical(&self, scale: f32) -> (u32, u32) {
        (((self.width as f32 / scale).floor() as u32).max(1), ((self.height as f32 / scale).floor() as u32).max(1))
    }
    /// One entry per resolution (the highest refresh rate), largest first.
    pub fn resolutions(&self) -> Vec<Mode> {
        let mut v: Vec<Mode> = vec![];
        for m in &self.modes {
            match v.iter_mut().find(|x| x.w == m.w && x.h == m.h) {
                Some(x) if m.hz > x.hz => *x = *m,
                Some(_) => {}
                None => v.push(*m),
            }
        }
        v.sort_by(|a, b| (b.w * b.h).cmp(&(a.w * a.h)).then(b.hz.cmp(&a.hz)));
        v
    }
    pub fn refresh_rates(&self, w: u32, h: u32) -> Vec<u32> {
        let mut r: Vec<u32> = self.modes.iter().filter(|m| m.w == w && m.h == h).map(|m| m.hz).collect();
        r.sort_unstable_by(|a, b| b.cmp(a));
        r.dedup();
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(w: u32, h: u32, mm: Option<(u32, u32)>) -> DisplayInfo {
        DisplayInfo { width: w, height: h, mm, ..Default::default() }
    }

    #[test]
    fn night_light_follows_its_hours_and_ramps_scale_each_colour() {
        let mut s = Settings::default();
        assert_eq!(night_factors(&s, 23), None);
        s.night_light = true;
        // 20:00 to 07:00, across midnight
        for (h, on) in [(19, false), (20, true), (0, true), (6, true), (7, false), (12, false)] {
            assert_eq!(night_factors(&s, h).is_some(), on, "{h}");
        }
        (s.night_from, s.night_to) = (9, 17);
        assert!(night_factors(&s, 10).is_some() && night_factors(&s, 20).is_none());
        s.night_auto = false;
        let f = night_factors(&s, 3).unwrap();
        assert!(f[0] > f[1] && f[1] > f[2] && f[2] > 0.5);
        let r = gamma_ramp(256, [1.0, 0.5, 0.25]);
        assert_eq!((r[0][0], r[0][255], r[1][255], r[2][255]), (0, 65535, 32768, 16384));
        assert!(r[1].windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(gamma_ramp(256, [1.0; 3])[2][128], (128.0f32 / 255.0 * 65535.0).round() as u16);
    }

    #[test]
    fn automatic_scale_follows_pixel_density() {
        // 24" 1080p (~92 dpi): 100%
        assert_eq!(d(1920, 1080, Some((531, 299))).auto_scale(), 1.0);
        // 34" 3440x1440 ultrawide (~110 dpi): 125%
        assert_eq!(d(3440, 1440, Some((797, 334))).auto_scale(), 1.25);
        // 27" 4K (~163 dpi): 175%
        assert_eq!(d(3840, 2160, Some((597, 336))).auto_scale(), 1.75);
        // 14" 2.8K laptop (~240 dpi): 250%
        assert_eq!(d(2880, 1800, Some((302, 189))).auto_scale(), 2.5);
        // a sparse panel never goes below 100%
        assert_eq!(d(1366, 768, Some((344, 193))).auto_scale(), 1.0);
    }

    #[test]
    fn without_a_physical_size_the_resolution_decides() {
        assert_eq!(d(1280, 800, None).auto_scale(), 1.0);
        assert_eq!(d(1920, 1080, None).auto_scale(), 1.0);
        assert_eq!(d(2560, 1440, None).auto_scale(), 1.25);
        assert_eq!(d(3840, 2160, None).auto_scale(), 2.0);
        assert_eq!(d(0, 0, None).auto_scale(), 1.0);
        let nested = DisplayInfo { width: 2560, height: 1600, host_scale: Some(2.0), ..Default::default() };
        assert_eq!(nested.auto_scale(), 2.0, "inside another desktop the host's scale factor is used");
    }

    #[test]
    fn user_settings_adjust_or_replace_the_automatic_value() {
        let disp = d(3440, 1440, Some((797, 334)));
        let mut s = Settings::default();
        assert!(s.scale_auto);
        assert_eq!(disp.effective_scale(&s), 1.25);
        s.scale_adjust = 1.2;
        assert_eq!(disp.effective_scale(&s), 1.5, "125% x 1.2 = 150%");
        s.scale_adjust = 0.8;
        assert_eq!(disp.effective_scale(&s), 1.0);
        s.scale_auto = false;
        s.ui_scale = 1.7;
        assert_eq!(disp.effective_scale(&s), 1.7, "manual wins, in 5% steps");
        s.ui_scale = 9.0;
        assert_eq!(disp.effective_scale(&s), 3.0, "clamped");
        s.ui_scale = 0.1;
        assert_eq!(disp.effective_scale(&s), 0.75);
    }

    #[test]
    fn the_layout_always_keeps_enough_logical_width() {
        let mut s = Settings::default();
        s.scale_auto = false;
        s.ui_scale = 3.0;
        let small = d(1280, 800, None);
        assert!(small.effective_scale(&s) <= 1280.0 / 960.0 + 0.05, "{}", small.effective_scale(&s));
        let (lw, _) = small.logical(small.effective_scale(&s));
        assert!(lw >= 940, "{lw}");
        let big = d(3840, 2160, None);
        assert_eq!(big.logical(2.0), (1920, 1080));
        assert_eq!(big.logical(1.5), (2560, 1440));
    }

    #[test]
    fn mode_lists_are_deduplicated_and_ordered() {
        let mut disp = d(3440, 1440, None);
        disp.modes = vec![Mode { w: 1920, h: 1080, hz: 60 }, Mode { w: 3440, h: 1440, hz: 60 }, Mode { w: 3440, h: 1440, hz: 144 }, Mode { w: 1920, h: 1080, hz: 120 }, Mode { w: 2560, h: 1440, hz: 60 }];
        let r = disp.resolutions();
        assert_eq!(r, vec![Mode { w: 3440, h: 1440, hz: 144 }, Mode { w: 2560, h: 1440, hz: 60 }, Mode { w: 1920, h: 1080, hz: 120 }]);
        assert_eq!(disp.refresh_rates(3440, 1440), vec![144, 60]);
        assert_eq!(disp.refresh_rates(800, 600), Vec::<u32>::new());
        assert!((d(3440, 1440, Some((797, 334))).diagonal_inches().unwrap() - 34.0).abs() < 0.5);
    }
}

/// A connected screen placed in the desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    /// Where it is, in logical units.
    pub rect: crate::Rect,
    /// Its own scale (pixels per logical unit).
    pub scale: f32,
    /// Resolution in physical pixels.
    pub phys: (u32, u32),
    pub primary: bool,
}

/// All screens together.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Layout {
    pub screens: Vec<Screen>,
    /// The bounding box (it starts at 0, 0), logical.
    pub size: (u32, u32),
    /// The scale the whole desktop is drawn at (the largest of the screens' scales: sharp everywhere, other screens are
    /// scaled down from it).
    pub scale: f32,
}
impl Layout {
    /// The size of the picture to draw, in pixels.
    pub fn canvas(&self) -> (u32, u32) {
        (((self.size.0 as f32 * self.scale).ceil() as u32).max(1), ((self.size.1 as f32 * self.scale).ceil() as u32).max(1))
    }
    pub fn primary(&self) -> usize {
        self.screens.iter().position(|s| s.primary).unwrap_or(0)
    }
}

/// Place the connected screens: the saved arrangement where there is one, otherwise left to right; at least one is on.
/// Mirrored screens show the primary screen's picture.
pub fn arrange(displays: &[DisplayInfo], s: &Settings) -> Layout {
    if displays.is_empty() {
        return Layout { scale: 1.0, ..Default::default() };
    }
    let saved = |d: &DisplayInfo| s.monitors.iter().find(|m| m.name == d.name);
    let mut on: Vec<usize> = (0..displays.len()).filter(|&i| saved(&displays[i]).is_none_or(|m| m.enabled)).collect();
    if on.is_empty() {
        on.push(0);
    }
    let primary = on.iter().copied().find(|&i| saved(&displays[i]).is_some_and(|m| m.primary)).unwrap_or(on[0]);
    // the primary first, then the others in connection order
    on.sort_by_key(|&i| (i != primary, i));
    let scale_of = |d: &DisplayInfo| match saved(d).and_then(|m| m.scale) {
        Some(v) => ((v.clamp(MIN_SCALE, MAX_SCALE) * 20.0).round()) / 20.0,
        None => d.effective_scale(s),
    };
    let logical = |d: &DisplayInfo| {
        let k = scale_of(d);
        ((d.width as f32 / k).floor().max(1.0), (d.height as f32 / k).floor().max(1.0))
    };
    let mut placed: Vec<(usize, f32, f32)> = vec![];
    let mut next_x = 0.0f32;
    // saved positions only count when every screen that stands on its own has one (a new screen joins on the right)
    let standalone: Vec<usize> = on.iter().copied().filter(|&i| i == primary || !saved(&displays[i]).is_some_and(|m| m.mirror)).collect();
    let use_saved = standalone.iter().all(|&i| saved(&displays[i]).is_some_and(|m| m.placed));
    for &i in &standalone {
        let (w, _) = logical(&displays[i]);
        let at = match saved(&displays[i]).filter(|_| use_saved) {
            Some(m) => (m.x as f32, m.y as f32),
            None => (next_x, 0.0),
        };
        placed.push((i, at.0, at.1));
        next_x = next_x.max(at.0 + w);
    }
    let (mx, my) = placed.iter().fold((f32::MAX, f32::MAX), |a, p| (a.0.min(p.1), a.1.min(p.2)));
    let mut screens: Vec<Screen> = placed.iter().map(|&(i, x, y)| {
        let d = &displays[i];
        let (w, h) = logical(d);
        Screen { name: d.name.clone(), rect: crate::Rect::new(x - mx, y - my, w, h), scale: scale_of(d), phys: (d.width, d.height), primary: i == primary }
    }).collect();
    let main = screens.iter().find(|s| s.primary).map(|s| s.rect).unwrap_or(screens[0].rect);
    for &i in on.iter().filter(|i| !standalone.contains(i)) {
        let d = &displays[i];
        screens.push(Screen { name: d.name.clone(), rect: main, scale: d.width as f32 / main.w.max(1.0), phys: (d.width, d.height), primary: false });
    }
    let size = screens.iter().fold((0.0f32, 0.0f32), |a, s| (a.0.max(s.rect.right()), a.1.max(s.rect.bottom())));
    let scale = standalone.iter().map(|&i| scale_of(&displays[i])).fold(MIN_SCALE, f32::max);
    Layout { screens, size: (size.0.ceil() as u32, size.1.ceil() as u32), scale }
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use crate::settings::MonitorSetting;
    fn d(name: &str, w: u32, h: u32) -> DisplayInfo {
        DisplayInfo { name: name.into(), width: w, height: h, ..Default::default() }
    }
    #[test]
    fn screens_line_up_scale_and_follow_the_saved_arrangement() {
        let mut s = Settings::default();
        let two = [d("DP-1", 1920, 1080), d("HDMI-A-1", 3840, 2160)];
        let l = arrange(&two, &s);
        assert_eq!((l.screens.len(), l.primary()), (2, 0));
        assert_eq!(l.screens[0].rect, crate::Rect::new(0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(l.screens[1].rect, crate::Rect::new(1920.0, 0.0, 1920.0, 1080.0), "the 4K screen is at 200%");
        assert_eq!((l.size, l.scale, l.canvas()), ((3840, 1080), 2.0, (7680, 2160)));
        // chosen: the 4K one primary, the other to its left and lower
        s.monitors = vec![MonitorSetting { name: "HDMI-A-1".into(), primary: true, placed: true, x: 0, y: 0, ..Default::default() }, MonitorSetting { name: "DP-1".into(), placed: true, x: -1920, y: 300, ..Default::default() }];
        let l = arrange(&two, &s);
        assert!(l.screens[0].primary && l.screens[0].name == "HDMI-A-1");
        assert_eq!(l.screens[0].rect.x, 1920.0, "positions are shifted so nothing is negative");
        assert_eq!((l.screens[1].rect.x, l.screens[1].rect.y), (0.0, 300.0));
        assert_eq!(l.size, (3840, 1380));
        // mirrored: shows the primary's area
        s.monitors[1].mirror = true;
        let l = arrange(&two, &s);
        assert_eq!(l.screens[1].rect, l.screens[0].rect);
        assert_eq!(l.size, (1920, 1080));
        // off: gone; all off: one stays on
        s.monitors[1].enabled = false;
        assert_eq!(arrange(&two, &s).screens.len(), 1);
        s.monitors[0].enabled = false;
        assert_eq!(arrange(&two, &s).screens.len(), 1);
        // a screen without a saved place joins on the right
        s.monitors = vec![MonitorSetting { name: "DP-1".into(), placed: true, x: 500, y: 0, ..Default::default() }];
        let l = arrange(&two, &s);
        assert_eq!((l.screens[0].rect.x, l.screens[1].rect.x), (0.0, 1920.0));
    }
    #[test]
    fn a_window_offers_sizes_and_rates_that_fit_the_monitor() {
        let d = DisplayInfo { modes: window_modes((2560, 1440), 144, (1311, 802)), ..Default::default() };
        let sizes: Vec<(u32, u32)> = d.resolutions().iter().map(|m| (m.w, m.h)).collect();
        assert!(sizes.contains(&(2560, 1440)) && sizes.contains(&(1280, 720)) && sizes.contains(&(1311, 802)) && !sizes.contains(&(3840, 2160)) && !sizes.contains(&(2560, 1600)), "{sizes:?}");
        assert_eq!(d.refresh_rates(1920, 1080), [144, 120, 100, 90, 75, 60, 50, 30]);
        assert_eq!(DisplayInfo { modes: window_modes((1920, 1080), 59, (800, 600)), ..Default::default() }.refresh_rates(800, 600), [59, 50, 30]);
    }
}
