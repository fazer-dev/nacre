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
