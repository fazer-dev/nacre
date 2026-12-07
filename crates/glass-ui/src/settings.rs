//! Persistent settings. Missing fields fall back to defaults, UNKNOWN fields written by newer versions are kept
//! across saves, values are clamped to sane ranges, and an unreadable file is backed up (never silently destroyed).
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One screen's setup (Settings > Displays).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MonitorSetting {
    /// The connector, e.g. "DP-1".
    pub name: String,
    pub enabled: bool,
    pub primary: bool,
    /// Show the primary screen's picture.
    pub mirror: bool,
    /// Position in logical units, used when `placed`.
    pub placed: bool,
    pub x: i32,
    pub y: i32,
    /// Resolution and refresh rate; None = what the screen prefers.
    pub mode: Option<(u32, u32, u32)>,
    /// Scale; None = automatic.
    pub scale: Option<f32>,
}
impl Default for MonitorSetting {
    fn default() -> Self {
        MonitorSetting { name: String::new(), enabled: true, primary: false, mirror: false, placed: false, x: 0, y: 0, mode: None, scale: None }
    }
}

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
    /// Variable refresh rate (FreeSync / G-Sync) while a fullscreen app owns a screen that supports it.
    pub vrr: bool,
    /// When an external drive is connected: 0 ask, 1 mount and open, 2 mount, 3 nothing.
    pub drive_action: u8,
    /// Choices remembered for particular drives.
    pub drive_rules: BTreeMap<String, u8>,
    pub drive_alerts: bool,
    /// Night light: warmer colours (less blue), all the time or between two hours.
    pub night_light: bool,
    /// How warm, 0..1.
    pub night_warmth: f32,
    pub night_auto: bool,
    pub night_from: u8,
    pub night_to: u8,
    /// How each screen is set up (position, resolution, scale...), by connector name.
    pub monitors: Vec<MonitorSetting>,
    /// Automatically strengthen the glass tint where the backdrop would make text hard to read (WCAG AA).
    pub legibility: bool,
    /// Applications pinned to the dock, as desktop-file ids. Pins that are not installed are simply not shown.
    pub dock_pins: Vec<String>,
    /// 1 once the built-in applications are listed in `dock_pins` like any other.
    pub dock_version: u8,
    /// The taskbar's own parts: start button, clock, Wi-Fi/sound/battery, app tray icons, show-desktop button.
    pub bar_launcher: bool,
    pub bar_clock: bool,
    pub bar_status: bool,
    pub bar_tray: bool,
    pub bar_show_desktop: bool,
    /// The power button in the status area (lock, log out, sleep, restart, shut down).
    pub bar_power: bool,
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
    /// The chosen wallpaper in the library ("colors/08-blue.jpg"); empty = the built-in picture `wallpaper_pic`.
    pub wallpaper_id: String,
    /// Which release wallpaper has been offered to an older installation (see `LOOK`).
    pub look_version: u8,
    /// Crops the user set, by wallpaper id (no entry = automatic).
    pub wallpaper_crops: std::collections::BTreeMap<String, crate::wallpaper::Crop>,
    /// Frames per second of an animated wallpaper, and whether it pauses on battery.
    pub wallpaper_fps: u32,
    /// Interface font family (empty = the built-in Noto Sans). Any installed family or a downloaded Google font.
    pub font_family: String,
    /// Desktop widgets: their font ("" = the interface's), text size (1 = normal) and heavier letters.
    pub widget_font: String,
    pub widget_text: f32,
    pub widget_bold: bool,
    /// Pointer theme (a folder name; "" = the built-in one) and its size in pixels at 100%.
    pub cursor_theme: String,
    /// The lock screen's own picture (a library id; "" = the desktop's).
    pub lock_wallpaper: String,
    pub cursor_size: u32,
    /// Draw the timings of the desktop's frames at the top right of the screen.
    pub show_frame_times: bool,
    /// How much the glass does: 0 chosen by the desktop from how fast the graphics are, 1 all of it, 2 without the lens's
    /// extra blur, 3 flat tinted panes.
    pub glass_quality: u8,
    /// What the pointer does in each corner of a screen (top left, top right, bottom left, bottom right): 0 nothing,
    /// 1 overview, 2 show the desktop, 3 the launcher.
    pub corner_tl: u8,
    pub corner_tr: u8,
    pub corner_bl: u8,
    pub corner_br: u8,
    pub wallpaper_pause_battery: bool,
    /// Window frame: corner radius px, border strength 0..1, padding between frame and app content px.
    pub win_radius: f32,
    pub win_border: f32,
    pub win_pad: f32,
    /// Space around maximized and split windows: to the screen's edges, to the taskbar, and between split windows.
    pub win_gap_edge: f32,
    pub win_gap_bar: f32,
    pub win_gap_split: f32,
    /// Maximized and split windows have square corners.
    pub win_square_snapped: bool,
    /// Idle times in minutes (0: never), on mains and on battery: until the screen turns off, and until sleep.
    pub screen_off_min: u32,
    pub sleep_min: u32,
    pub battery_screen_off_min: u32,
    pub battery_sleep_min: u32,
    pub dim_before_off: bool,
    pub lock_on_screen_off: bool,
    /// Closing a laptop's lid: 0 sleep, 1 screen off, 2 nothing.
    pub lid_close: u8,
    /// Look for updates once a day (off until asked), and when that last happened (seconds since 1970).
    /// Sliders wave while they are adjusted.
    pub slider_waves: bool,
    /// Applications whose windows have the electric border, and its colour (see the Windows page).
    pub electric_apps: Vec<String>,
    pub electric_color: u8,
    /// Interface sounds: on, how loud (0 to 1), and the two quieter kinds.
    pub sounds: bool,
    pub sound_volume: f32,
    pub sound_hover: bool,
    pub sound_typing: bool,
    pub updates_daily: bool,
    pub updates_checked: u64,
    /// System shortcuts the user changed (see `shortcuts`).
    pub shortcuts: crate::shortcuts::Changes,
    /// Window button size (px), title text size (px) and shadow strength (0 = none, 1 = normal).
    pub win_button_size: f32,
    pub win_title_size: f32,
    pub win_shadow: f32,
    /// Window buttons on the left (macOS-style traffic lights) instead of the right (Windows-style).
    pub win_buttons_left: bool,
    /// Hide the taskbar until the pointer touches its screen edge.
    pub dock_autohide: bool,
    /// Centre the app icons along the taskbar (they never run into the status area).
    pub dock_center: bool,
    /// Keyboard: layouts (xkb names, first is the default), the variant of the first, how to switch, Caps Lock and Compose
    /// behaviour, and key repeat.
    pub kb_layouts: Vec<String>,
    pub kb_variant: String,
    /// 0 Alt+Shift, 1 Ctrl+Shift, 2 Super+Space, 3 Caps Lock.
    pub kb_switch: u8,
    /// 0 normal, 1 acts as Escape, 2 acts as Ctrl, 3 disabled.
    pub kb_caps: u8,
    /// 0 off, 1 Right Alt, 2 Menu key.
    pub kb_compose: u8,
    pub kb_repeat_delay: u32,
    pub kb_repeat_rate: u32,
    /// Mouse: pointer speed (-1..1), no acceleration, reversed scrolling, left-handed.
    pub mouse_speed: f32,
    pub mouse_flat: bool,
    pub mouse_natural: bool,
    pub mouse_left: bool,
    /// Touchpad: tap to click, reversed (natural) scrolling, speed, ignore while typing, two-finger scrolling (else edge),
    /// click with 1/2/3 fingers (else with the pad's corners).
    pub tp_tap: bool,
    pub tp_natural: bool,
    pub tp_speed: f32,
    pub tp_dwt: bool,
    pub tp_two_finger: bool,
    pub tp_finger_click: bool,
    /// Colour tint for glass and solid surfaces.
    pub tint_on: bool,
    pub tint_hue: f32,
    pub tint_sat: f32,
    pub tint_amount: f32,
    /// Also tint app icons.
    pub tint_icons: bool,
    /// Icon style (0 default, 1 tinted, 2 clear, 3 dark), the tinted colour's hue, or follow the accent colour.
    pub icon_style: usize,
    pub icon_hue: f32,
    pub icon_match_accent: bool,
    /// Animations: how windows appear (`anim::effect`), speed, bounciness, the taskbar hover effect (`anim::hover`) and
    /// whether icons dip when pressed.
    pub anim_window: usize,
    /// What a window does while it is dragged (the shell's list).
    pub anim_drag: usize,
    pub anim_speed: f32,
    pub anim_bounce: f32,
    pub anim_hover: usize,
    pub anim_press: bool,
    /// The taskbar's launcher button: the Nacre logo, or the classic grid of dots.
    pub launcher_logo: bool,
    /// Taskbar style: 0 Glass, 1 Windows, 2 macOS, 3 GNOME, 4 Ubuntu (macOS/GNOME/Ubuntu add a top panel).
    pub bar_style: u8,
    /// Floating (margin + rounded) or attached to the screen edge.
    pub bar_floating: bool,
    /// Share of the screen edge the bar covers (0.3..1), unless `bar_fit`.
    pub bar_length: f32,
    /// Shrink the bar to just its icons.
    pub bar_fit: bool,
    /// Where a shorter bar sits along its edge: 0 start, 1 middle, 2 end.
    pub bar_align: u8,
    /// Space between icons, px.
    pub icon_gap: f32,
    /// How much an icon grows under the pointer (0 = not at all).
    pub bar_magnify: f32,
    /// Running-app marker: 0 bar, 1 dot, 2 none.
    pub bar_indicator: u8,
    /// Height of the top panel (macOS / GNOME / Ubuntu styles), px.
    pub panel_height: f32,
    /// Taskbar corner radius in px (0 = square).
    pub bar_radius: f32,
    /// UI scale: automatic from the display (times `scale_adjust`), or the fixed `ui_scale` when off.
    /// Show the desktop widgets.
    pub widgets_show: bool,
    /// Number of virtual desktops (1..8).
    pub desktops: usize,
    /// Lock the screen after this many idle minutes (0 = never).
    pub autolock_min: u32,
    /// Lock screen look: 0 macOS (date and big clock on top, you at the bottom), 1 Centered, 2 Minimal.
    pub lock_style: u8,
    /// Clock size multiplier (0.6..1.5).
    pub lock_clock_scale: f32,
    /// Heavier clock digits.
    pub lock_clock_bold: bool,
    pub lock_show_date: bool,
    /// Blur of the wallpaper behind the lock screen (px) and how much it is darkened (0..0.8).
    pub lock_blur: f32,
    pub lock_dim: f32,
    pub lock_show_user: bool,
    /// Sleep / Restart / Shut Down buttons on the lock screen.
    pub lock_show_power: bool,
    /// Battery and Wi-Fi in the corner.
    pub lock_show_status: bool,
    /// Seconds after locking during which any key or click unlocks without the password (0 = always ask).
    pub lock_grace_s: u32,
    /// Dim the screen this many seconds before the idle lock (0 = no warning).
    pub lock_warn_s: u32,
    /// Lock the screen before suspending.
    pub lock_before_suspend: bool,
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
            drive_action: 0,
            drive_rules: Default::default(),
            drive_alerts: true,
            night_light: false,
            night_warmth: 0.5,
            night_auto: true,
            night_from: 20,
            night_to: 7,
            monitors: vec![],
            vrr: true,
            legibility: true,
            dock_pins: vec!["glass:settings".into(), "glass:notes".into(), "glass-files.desktop".into()],
            dock_version: 1,
            bar_launcher: true,
            bar_clock: true,
            bar_status: true,
            bar_tray: true,
            bar_show_desktop: true,
            bar_power: true,
            specular: 0.18,
            clarity: 0.55,
            vibrancy: 0.25,
            depth: 0.15,
            light_angle: 225.0,
            theme: 1,
            dark_style: 0,
            light_style: 0,
            wallpaper: 3,
            wallpaper_pic: 8,
            wallpaper_id: crate::library::DEFAULT.into(),
            look_version: LOOK,
            wallpaper_crops: Default::default(),
            wallpaper_fps: 24,
            font_family: String::new(),
            widget_font: String::new(),
            widget_text: 1.0,
            widget_bold: false,
            cursor_theme: String::new(),
            lock_wallpaper: String::new(),
            show_frame_times: false,
            glass_quality: 0,
            corner_tl: 0,
            corner_tr: 0,
            corner_bl: 0,
            corner_br: 0,
            cursor_size: 24,
            wallpaper_pause_battery: true,
            win_radius: 14.0,
            win_border: 0.3,
            win_pad: 4.0,
            win_gap_edge: 6.0,
            win_gap_bar: 6.0,
            win_gap_split: 8.0,
            win_square_snapped: false,
            screen_off_min: 10,
            sleep_min: 0,
            battery_screen_off_min: 5,
            battery_sleep_min: 15,
            dim_before_off: true,
            lock_on_screen_off: false,
            lid_close: 0,
            slider_waves: true,
            electric_apps: vec![],
            electric_color: 0,
            sounds: true,
            sound_volume: 0.6,
            sound_hover: false,
            sound_typing: false,
            updates_daily: false,
            updates_checked: 0,
            shortcuts: Default::default(),
            win_button_size: 24.0,
            win_title_size: 15.0,
            win_shadow: 1.0,
            default_browser: String::new(),
            density: 1,
            title_height: 38.0,
            widgets_show: true,
            desktops: 4,
            autolock_min: 0,
            lock_style: 0,
            lock_clock_scale: 1.0,
            lock_clock_bold: false,
            lock_show_date: true,
            lock_blur: 24.0,
            lock_dim: 0.28,
            lock_show_user: true,
            lock_show_power: true,
            lock_show_status: true,
            lock_grace_s: 0,
            lock_warn_s: 10,
            lock_before_suspend: true,
            scale_auto: true,
            ui_scale: 1.0,
            scale_adjust: 1.0,
            bar_radius: 14.0,
            win_buttons_left: false,
            dock_autohide: false,
            dock_center: false,
            kb_layouts: vec!["us".into()],
            kb_variant: String::new(),
            kb_switch: 0,
            kb_caps: 0,
            kb_compose: 0,
            kb_repeat_delay: 400,
            kb_repeat_rate: 30,
            mouse_speed: 0.0,
            mouse_flat: false,
            mouse_natural: false,
            mouse_left: false,
            tp_tap: true,
            tp_natural: true,
            tp_speed: 0.0,
            tp_dwt: true,
            tp_two_finger: true,
            tp_finger_click: true,
            tint_on: false,
            tint_hue: 210.0,
            tint_sat: 0.6,
            tint_amount: 0.5,
            tint_icons: false,
            icon_style: 0,
            icon_hue: 215.0,
            icon_match_accent: true,
            anim_window: 0,
            anim_drag: 0,
            anim_speed: 1.0,
            anim_bounce: 1.0,
            anim_hover: 0,
            anim_press: true,
            launcher_logo: true,
            bar_style: 0,
            bar_floating: true,
            bar_length: 1.0,
            bar_fit: false,
            bar_align: 1,
            icon_gap: 6.0,
            bar_magnify: 0.16,
            bar_indicator: 0,
            panel_height: 30.0,
            extra: BTreeMap::new(),
        }
    }
}

/// How small and how large widget text can be made.
pub const WIDGET_TEXT: (f32, f32) = (0.8, 1.3);

/// Raised when the release wallpaper changes.
pub const LOOK: u8 = 2;

pub const BAR_STYLES: [&str; 5] = ["Glass", "Windows", "macOS", "GNOME", "Ubuntu"];

impl Settings {
    /// Switch to a taskbar style: sets the layout options that make it look and behave like that desktop's bar.
    /// Everything can still be adjusted afterwards.
    pub fn apply_bar_style(&mut self, style: u8) {
        let style = style.min(4);
        self.bar_style = style;
        self.dock_autohide = false;
        match style {
            // the floating glass pill: this desktop's own look
            0 => {
                (self.dock_pos, self.bar_floating, self.bar_length, self.bar_fit, self.bar_align) = (0, true, 1.0, false, 1);
                (self.dock_center, self.dock_icon, self.bar_radius, self.bar_magnify, self.icon_gap, self.bar_indicator) = (false, 36.0, 14.0, 0.16, 6.0, 0);
            }
            // a full-width bar on the bottom edge, icons centred
            1 => {
                (self.dock_pos, self.bar_floating, self.bar_length, self.bar_fit, self.bar_align) = (0, false, 1.0, false, 1);
                (self.dock_center, self.dock_icon, self.bar_radius, self.bar_magnify, self.icon_gap, self.bar_indicator) = (true, 32.0, 0.0, 0.0, 4.0, 0);
            }
            // menu bar on top, a floating dock that hugs its icons, big magnification, dots
            2 => {
                (self.dock_pos, self.bar_floating, self.bar_length, self.bar_fit, self.bar_align) = (0, true, 1.0, true, 1);
                (self.dock_center, self.dock_icon, self.bar_radius, self.bar_magnify, self.icon_gap, self.bar_indicator, self.panel_height) = (false, 52.0, 20.0, 0.5, 6.0, 1, 28.0);
            }
            // top bar with Activities, clock in the middle; a floating dock at the bottom
            3 => {
                (self.dock_pos, self.bar_floating, self.bar_length, self.bar_fit, self.bar_align) = (0, true, 1.0, true, 1);
                (self.dock_center, self.dock_icon, self.bar_radius, self.bar_magnify, self.icon_gap, self.bar_indicator, self.panel_height) = (false, 46.0, 18.0, 0.12, 6.0, 1, 30.0);
            }
            // top bar plus a full-height dock down the left edge
            _ => {
                (self.dock_pos, self.bar_floating, self.bar_length, self.bar_fit, self.bar_align) = (1, false, 1.0, false, 0);
                (self.dock_center, self.dock_icon, self.bar_radius, self.bar_magnify, self.icon_gap, self.bar_indicator, self.panel_height) = (false, 44.0, 0.0, 0.1, 8.0, 1, 30.0);
            }
        }
    }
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
        self.bar_style = self.bar_style.min(4);
        self.kb_layouts.retain(|l| !l.is_empty() && l.len() <= 24 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
        self.kb_layouts.dedup();
        self.kb_layouts.truncate(4);
        if self.kb_layouts.is_empty() {
            self.kb_layouts = d.kb_layouts.clone();
        }
        self.kb_variant.retain(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        self.kb_switch = self.kb_switch.min(3);
        self.kb_caps = self.kb_caps.min(3);
        self.kb_compose = self.kb_compose.min(2);
        self.kb_repeat_delay = self.kb_repeat_delay.clamp(150, 1000);
        self.kb_repeat_rate = self.kb_repeat_rate.clamp(5, 60);
        self.mouse_speed = fix(self.mouse_speed, -1.0, 1.0, 0.0);
        self.tp_speed = fix(self.tp_speed, -1.0, 1.0, 0.0);
        self.tint_hue = if self.tint_hue.is_finite() { self.tint_hue.rem_euclid(360.0) } else { d.tint_hue };
        self.tint_sat = fix(self.tint_sat, 0.0, 1.0, d.tint_sat);
        self.tint_amount = fix(self.tint_amount, 0.0, 1.0, d.tint_amount);
        self.bar_align = self.bar_align.min(2);
        self.bar_indicator = self.bar_indicator.min(2);
        self.bar_length = fix(self.bar_length, 0.3, 1.0, d.bar_length);
        self.icon_gap = fix(self.icon_gap, 0.0, 20.0, d.icon_gap);
        self.bar_magnify = fix(self.bar_magnify, 0.0, 0.6, d.bar_magnify);
        self.panel_height = fix(self.panel_height, 22.0, 44.0, d.panel_height);
        self.drive_action = self.drive_action.min(3);
        self.drive_rules.retain(|k, v| !k.is_empty() && k.len() <= 200 && *v <= 3);
        self.night_warmth = fix(self.night_warmth, 0.05, 1.0, 0.5);
        self.night_from = self.night_from.min(23);
        self.night_to = self.night_to.min(23);
        self.wallpaper = self.wallpaper.min(3);
        self.wallpaper_pic = self.wallpaper_pic.min(15);
        self.wallpaper_fps = self.wallpaper_fps.clamp(5, 60);
        self.wallpaper_id.retain(|c| !c.is_control());
        for c in self.wallpaper_crops.values_mut() {
            *c = c.clamped();
        }
        if self.wallpaper_crops.len() > 500 {
            self.wallpaper_crops.clear();
        }
        self.autolock_min = self.autolock_min.min(240);
        for m in [&mut self.screen_off_min, &mut self.sleep_min, &mut self.battery_screen_off_min, &mut self.battery_sleep_min] {
            *m = (*m).min(600);
        }
        self.lid_close = self.lid_close.min(2);
        self.electric_color = self.electric_color.min(5);
        self.electric_apps.truncate(200);
        self.sound_volume = if self.sound_volume.is_finite() { self.sound_volume.clamp(0.0, 1.0) } else { 0.6 };
        crate::shortcuts::tidy(&mut self.shortcuts);
        for v in self.shortcuts.values_mut() {
            v.retain(|k| crate::shortcuts::Combo::parse(k).is_some_and(|c| c.allowed()));
            v.truncate(6);
        }
        self.lock_style = self.lock_style.min(2);
        self.lock_clock_scale = fix(self.lock_clock_scale, 0.6, 1.5, d.lock_clock_scale);
        self.lock_blur = fix(self.lock_blur, 0.0, 40.0, d.lock_blur);
        self.lock_dim = fix(self.lock_dim, 0.0, 0.8, d.lock_dim);
        self.lock_grace_s = self.lock_grace_s.min(600);
        self.lock_warn_s = self.lock_warn_s.min(60);
        self.blur = fix(self.blur, 0.0, 40.0, d.blur);
        self.dock_icon = fix(self.dock_icon, 28.0, 64.0, d.dock_icon);
        self.refraction = fix(self.refraction, 0.0, 1.0, d.refraction);
        self.chromatic = fix(self.chromatic, 0.0, 1.0, d.chromatic);
        self.glass_opacity = fix(self.glass_opacity, 0.0, 1.0, d.glass_opacity);
        self.bezel = fix(self.bezel, 4.0, 32.0, d.bezel);
        self.accent = self.accent.min(crate::tokens::ACCENTS.len() - 1);
        self.widget_font.retain(|c| !c.is_control());
        self.cursor_theme.retain(|c| !c.is_control() && c != '/');
        self.cursor_size = self.cursor_size.clamp(16, 96);
        self.glass_quality = self.glass_quality.min(3);
        for c in [&mut self.corner_tl, &mut self.corner_tr, &mut self.corner_bl, &mut self.corner_br] {
            *c = (*c).min(3);
        }
        self.lock_wallpaper.retain(|c| !c.is_control());
        self.widget_text = fix(self.widget_text, WIDGET_TEXT.0, WIDGET_TEXT.1, d.widget_text);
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
        self.win_radius = fix(self.win_radius, 0.0, 32.0, d.win_radius);
        self.bar_radius = fix(self.bar_radius, 0.0, 32.0, d.bar_radius);
        self.win_border = fix(self.win_border, 0.0, 1.0, d.win_border);
        self.win_pad = fix(self.win_pad, 0.0, 14.0, d.win_pad);
        self.win_gap_edge = fix(self.win_gap_edge, 0.0, 64.0, d.win_gap_edge);
        self.win_gap_bar = fix(self.win_gap_bar, 0.0, 64.0, d.win_gap_bar);
        self.win_gap_split = fix(self.win_gap_split, 0.0, 64.0, d.win_gap_split);
        self.win_button_size = fix(self.win_button_size, 16.0, 36.0, d.win_button_size);
        self.win_title_size = fix(self.win_title_size, 11.0, 20.0, d.win_title_size);
        self.win_shadow = fix(self.win_shadow, 0.0, 2.0, d.win_shadow);
        self.icon_style = self.icon_style.min(3);
        self.anim_window = self.anim_window.min(5);
        self.anim_drag = self.anim_drag.min(6);
        self.anim_hover = self.anim_hover.min(3);
        self.anim_speed = fix(self.anim_speed, 0.5, 2.0, d.anim_speed);
        self.anim_bounce = fix(self.anim_bounce, 0.0, 2.0, d.anim_bounce);
        self.icon_hue = fix(self.icon_hue, 0.0, 360.0, d.icon_hue);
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
/// Caches (thumbnails, downloaded fonts' indexes). Override with GLASS_CACHE_DIR; defaults to $XDG_CACHE_HOME or ~/.cache.
pub fn cache_dir() -> PathBuf {
    if let Ok(d) = std::env::var("GLASS_CACHE_DIR") {
        return PathBuf::from(d);
    }
    let base = std::env::var("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".cache"));
    base.join("glass-desktop")
}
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
                // older files: Settings and Notes were always on the taskbar; they are ordinary pins now
                if serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|v| v.get("dock_version").is_none()) {
                    s.dock_pins.retain(|p| p != "glass:settings" && p != "glass:notes");
                    s.dock_pins.splice(0..0, ["glass:settings".to_string(), "glass:notes".to_string()]);
                }
                s.dock_version = 1;
                // a new release wallpaper is put up once on an older installation; whatever is chosen afterwards stays
                if serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|v| v.get("look_version").and_then(|n| n.as_u64()).unwrap_or(0) < u64::from(LOOK)) {
                    (s.wallpaper, s.wallpaper_id) = (3, crate::library::DEFAULT.into());
                }
                s.look_version = LOOK;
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

    #[test]
    fn settings_and_notes_become_ordinary_pins_once() {
        let dir = std::env::temp_dir().join(format!("glass-pins-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), r#"{"dock_pins":["glass-files.desktop","firefox.desktop"]}"#).unwrap();
        let s = Settings::load_checked_in(&dir).settings;
        assert_eq!(s.dock_pins, ["glass:settings", "glass:notes", "glass-files.desktop", "firefox.desktop"]);
        // an older installation is shown the release wallpaper once; a choice made afterwards is kept
        assert_eq!((s.wallpaper, s.wallpaper_id.as_str()), (3, crate::library::DEFAULT));
        std::fs::write(dir.join("settings.json"), r#"{"wallpaper":3,"wallpaper_id":"art/contour/sunset","look_version":1}"#).unwrap();
        let moved = Settings::load_checked_in(&dir).settings;
        assert_eq!((moved.wallpaper_id.as_str(), moved.look_version), (crate::library::DEFAULT, LOOK));
        std::fs::write(dir.join("settings.json"), format!(r#"{{"wallpaper":2,"look_version":{LOOK},"dock_pins":["glass-files.desktop","firefox.desktop"]}}"#)).unwrap();
        assert_eq!(Settings::load_checked_in(&dir).settings.wallpaper, 2);
        // after the user unpins them they stay gone
        let mut s = s;
        s.dock_pins.retain(|p| p != "glass:settings" && p != "glass:notes");
        s.save_in(&dir).unwrap();
        assert_eq!(Settings::load_checked_in(&dir).settings.dock_pins, ["glass-files.desktop", "firefox.desktop"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("glass-settings-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn roundtrip_and_partial() {
        let d = tmpdir("rt");
        let s = Settings { opaque: true, accent: 2, blur: 10.0, wallpaper: 3, wallpaper_id: "colors/00-red.jpg".into(), ..Default::default() };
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
        assert_eq!((s.blur, s.dock_icon, s.accent, s.text_scale, s.refraction, s.bezel, s.dock_pos, s.glass_opacity), (40.0, 28.0, crate::tokens::ACCENTS.len() - 1, 2, 1.0, 4.0, 3, 0.0));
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
